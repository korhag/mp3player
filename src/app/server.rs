mod flow;
mod music;
mod recovery;
mod sync;
mod upload;
mod view;

use super::{Message, State};
use crate::{
    config, podcast,
    theme::{self, AppPalette},
};
use flow::{Outcome, Prepared, Review};
use iced::widget::{button, image, text};
use iced::{Element, Task};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use sync::{Mode, Snapshot};

#[derive(Default)]
pub(crate) struct Connection {
    saved: Snapshot,
    input: String,
    busy: bool,
    pairing: bool,
    code: String,
    uploading: Option<Arc<Progress>>,
    status: String,
    qr: Option<image::Handle>,
    review: Option<Review>,
    backups: Vec<(u8, u64)>,
    restoring: Option<u8>,
    connected: bool,
    pending_local: usize,
    summary: String,
}

#[derive(Default)]
struct Progress {
    cancel: AtomicBool,
    files: AtomicUsize,
    total: AtomicUsize,
    percent: AtomicUsize,
}

fn path() -> PathBuf {
    config::data_dir().join("server.json")
}
fn write(snapshot: &Snapshot) -> std::io::Result<()> {
    let root = config::data_dir();
    fs::create_dir_all(&root)?;
    let f = tempfile::NamedTempFile::new_in(&root)?;
    serde_json::to_writer(&f, snapshot)?;
    f.as_file().sync_all()?;
    f.persist(path())?;
    Ok(())
}
impl Connection {
    pub(crate) fn removed_playlist(&self, library: &mut podcast::Collection, name: &str) -> bool {
        if let Some(key) = self.saved.music.playlist_key(name) {
            self.removed(library, key);
            return true;
        }
        false
    }

    pub(super) fn dialog_open(&self) -> bool {
        self.restoring.is_some() || self.review.as_ref().is_some_and(|r| !r.prepared.automatic)
    }
    pub(crate) fn playlists(&self) -> impl Iterator<Item = (&str, &str)> {
        self.saved.rows.iter().filter_map(|(key, v)| {
            key.starts_with("playlist:")
                .then_some((key.as_str(), v.get("name")?.as_str()?))
        })
    }
    pub(crate) fn enabled(&self) -> bool {
        valid(&self.saved.url)
    }
    pub(super) fn removed(&self, c: &mut podcast::Collection, key: String) {
        if self.enabled() {
            c.sync_removals
                .entry(self.saved.url.clone())
                .or_default()
                .insert(key);
        }
    }
    pub(crate) fn load() -> Self {
        let saved: Snapshot = fs::read(path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            input: saved.url.clone(),
            backups: recovery::recent(),
            saved,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone)]
pub enum ServerMessage {
    Url(String),
    CopyLink,
    Connect,
    Disconnect,
    Poll,
    Share,
    Play(String),
    Start(Mode),
    Prepared(Result<Arc<Prepared>, String>),
    Commit(String),
    Applied(Result<Arc<Outcome>, String>),
    Choose(String, String),
    All(bool),
    Confirm(bool),
    Later,
    Pause(bool),
    Restore(u8),
    ConfirmRestore,
    Shared(Result<String, String>),
    Upload,
    Cancel,
    Uploaded(Result<String, String>),
}

fn valid(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str().is_some_and(|h| h.ends_with(".ts.net"))
            && u.origin().ascii_serialization() == url
    })
}
fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(6))
        .build()
        .map_err(|e| e.to_string())
}
fn send(req: reqwest::blocking::RequestBuilder) -> Result<Value, String> {
    let response = req
        .header("x-soundkeep", "1")
        .send()
        .map_err(|_| "Server unreachable. Check Tailscale.")?;
    let status = response.status();
    let value: Value = response.json().map_err(|_| "Invalid Soundkeep response")?;
    if !status.is_success() {
        return Err(value["error"]
            .as_str()
            .unwrap_or("Server request failed")
            .to_owned());
    }
    Ok(value)
}

fn run<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
    finish: impl Fn(Result<T, String>) -> ServerMessage + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(f)
                .await
                .unwrap_or_else(|_| Err("Server task failed".into()))
        },
        move |result| Message::Server(finish(result)),
    )
}
impl State {
    pub(super) fn server_message(&mut self, message: ServerMessage) -> Task<Message> {
        use ServerMessage::*;
        let s = &mut self.server;
        let url = s.saved.url.clone();
        match message {
            Url(value) => s.input = value,
            CopyLink => return iced::clipboard::write(format!("{url}/")),
            Connect => {
                if s.busy || s.review.is_some() || s.restoring.is_some() {
                    return Task::none();
                }
                let input = s.input.trim().trim_end_matches('/').to_owned();
                if !valid(&input) {
                    s.status = "Enter the HTTPS Tailscale address including the port.".into();
                    return Task::none();
                }
                if input != url {
                    if s.saved.flight.is_some() {
                        s.status =
                            "Finish retrying the previous sync before changing servers.".into();
                        return Task::none();
                    }
                    let saved = Snapshot {
                        url: input,
                        first_review: true,
                        ..Default::default()
                    };
                    if let Err(err) = write(&saved) {
                        s.status = err.to_string();
                        return Task::none();
                    }
                    s.saved = saved;
                    s.connected = false;
                    s.qr = None;
                    s.code.clear();
                }
                return self.prepare_sync(Mode::Sync, false);
            }
            Disconnect => {
                if s.busy
                    || s.uploading.is_some()
                    || s.pairing
                    || s.review.is_some()
                    || s.saved.flight.is_some()
                {
                    return Task::none();
                }
                match write(&Snapshot::default()) {
                    Ok(()) => *s = Connection::load(),
                    Err(e) => s.status = e.to_string(),
                }
            }
            Play(key) => {
                if let Some(list) = s.saved.rows.get(&key) {
                    let tracks = s.saved.music.playback(&url, list);
                    if tracks.is_empty() {
                        self.status = "Reconnect to refresh this playlist.".into();
                    } else {
                        return self.finish_load(tracks, super::LoadMode::ReplaceAndPlay);
                    }
                }
            }
            Poll => return self.prepare_sync(Mode::Sync, true),
            Start(mode) => return self.prepare_sync(mode, false),
            Prepared(result) => return self.show_preview(result),
            Commit(batch) => return self.commit_sync(&batch),
            Applied(result) => return self.finish_sync(result),
            All(value) => {
                if let Some(r) = &mut s.review {
                    r.all = value;
                }
            }
            Confirm(value) => {
                if let Some(r) = &mut s.review {
                    r.confirm = value;
                }
            }
            Choose(id, choice) => {
                if let Some(r) = &mut s.review {
                    r.choose(&id, &choice);
                }
            }
            Later => {
                s.review = None;
                s.restoring = None;
                s.status = "Review closed. No changes applied.".into();
            }
            Pause(paused) if !s.busy && s.review.is_none() => {
                let mut next = s.saved.clone();
                next.paused = paused;
                if let Err(error) = write(&next) {
                    s.status = error.to_string();
                } else {
                    s.saved = next;
                    if !paused {
                        return self.prepare_sync(Mode::Sync, true);
                    }
                }
            }
            Restore(slot)
                if !s.busy && s.review.is_none() && s.backups.iter().any(|(id, _)| *id == slot) =>
            {
                s.restoring = Some(slot);
            }
            ConfirmRestore => {
                if let Some(slot) = s.restoring.take()
                    && let Err(error) = self.restore_metadata(slot)
                {
                    self.server.status = error;
                }
            }
            Share if s.enabled() && !s.pairing => {
                if let Some((api_key, secret)) =
                    podcast::credentials(&self.podcasts.saved_key, &self.podcasts.saved_secret)
                {
                    s.pairing = true;
                    return run(
                        move || {
                            let value = send(
                                client()?
                                    .post(format!("{url}/api/v1/pair"))
                                    .json(&json!({"apiKey":api_key,"secret":secret})),
                            )?;
                            Ok(format!(
                                "Enter {} on your phone within 5 minutes.",
                                value["code"].as_str().ok_or("Missing code")?
                            ))
                        },
                        Shared,
                    );
                }
                s.code = "Save Podcast Index credentials first.".into()
            }
            Shared(result) => {
                s.pairing = false;
                s.code = result.unwrap_or_else(|e| e);
            }
            Upload if s.enabled() && s.uploading.is_none() => {
                let progress = Arc::new(Progress::default());
                s.uploading = Some(progress.clone());
                return run(
                    move || {
                        let Some(folder) = rfd::FileDialog::new()
                            .set_title("Upload music folder to Soundkeep")
                            .pick_folder()
                        else {
                            return Ok("Upload canceled".into());
                        };
                        upload::folder(&url, &folder, &progress)
                    },
                    Uploaded,
                );
            }
            Cancel => {
                if let Some(p) = &s.uploading {
                    p.cancel.store(true, Ordering::Relaxed)
                }
            }
            Uploaded(result) => {
                s.uploading = None;
                self.status = result.unwrap_or_else(|e| e);
                s.code = self.status.clone();
            }
            _ => {}
        }
        Task::none()
    }

    pub(crate) fn upload_button(&self, p: AppPalette) -> Element<'_, Message> {
        let (caption, action) = if let Some(job) = &self.server.uploading {
            let n = |v: &AtomicUsize| v.load(Ordering::Relaxed);
            (
                format!(
                    "Cancel · {}/{} · {}%",
                    n(&job.files),
                    n(&job.total),
                    n(&job.percent)
                ),
                ServerMessage::Cancel,
            )
        } else {
            ("Upload to server…".to_owned(), ServerMessage::Upload)
        };
        button(text(caption).size(13))
            .on_press(Message::Server(action))
            .style(theme::quiet_button(p))
            .into()
    }
}
