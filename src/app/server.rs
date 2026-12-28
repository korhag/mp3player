mod music;
mod sync;
mod upload;

use super::{Message, State};
use crate::{
    config, podcast,
    theme::{self, AppPalette},
};
use iced::widget::{button, column, image, row, text, text_input};
use iced::{Element, Task};
use music::Music;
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
use sync::{Rows, Snapshot};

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
    pub(crate) fn playlists(&self) -> impl Iterator<Item = (&str, &str)> {
        self.saved.rows.iter().filter_map(|(key, v)| {
            key.starts_with("playlist:")
                .then_some((key.as_str(), v.get("name")?.as_str()?))
        })
    }
    pub(crate) fn enabled(&self) -> bool {
        valid(&self.saved.url)
    }
    pub(crate) fn load() -> Self {
        let saved: Snapshot = fs::read(path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            input: saved.url.clone(),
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
    Synced(Result<Arc<SyncResponse>, String>),
    Shared(Result<String, String>),
    Upload,
    Cancel,
    Uploaded(Result<String, String>),
}

#[derive(Debug)]
pub struct SyncResponse {
    sent: Rows,
    music: Music,
    reply: Value,
    qr: Option<Vec<u8>>,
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
                let input = s.input.trim().trim_end_matches('/').to_owned();
                if !valid(&input) {
                    s.status = "Enter the HTTPS Tailscale address including the port.".into();
                    return Task::none();
                }
                if input != url {
                    s.saved = Snapshot {
                        url: input,
                        ..Default::default()
                    };
                    if let Err(err) = write(&s.saved) {
                        s.status = err.to_string();
                        return Task::none();
                    }
                    s.qr = None;
                    s.code.clear();
                }
                return self.server_message(Poll);
            }
            Disconnect => {
                if s.busy || s.uploading.is_some() || s.pairing {
                    return Task::none();
                }
                match write(&Snapshot::default()) {
                    Ok(()) => *s = Connection::default(),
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
            Poll => {
                if !s.enabled() || s.busy || self.podcasts.collection_error.is_some() {
                    return Task::none();
                }
                let mut now = sync::portable(&self.podcasts.collection, &self.podcasts.listening);
                let mut saved = s.saved.clone();
                let needs_qr = s.qr.is_none();
                s.busy = true;
                return run(
                    move || {
                        saved.music.prepare(&url, &saved.rows, &mut now)?;
                        let body = sync::payload(&saved, &now);
                        let c = client()?;
                        let result = send(c.post(format!("{url}/api/v1/sync")).json(&body))?;
                        let qr = if needs_qr {
                            c.get(format!("{url}/api/v1/install.png"))
                                .send()
                                .ok()
                                .filter(|r| r.status().is_success())
                                .and_then(|r| r.bytes().ok())
                                .map(|b| b.to_vec())
                        } else {
                            None
                        };
                        Ok(Arc::new(SyncResponse {
                            sent: now,
                            reply: result,
                            qr,
                            music: saved.music,
                        }))
                    },
                    Synced,
                );
            }
            Synced(result) => {
                s.busy = false;
                s.status = match result.and_then(|result| {
                    let SyncResponse {
                        sent,
                        reply: value,
                        qr,
                        music,
                    } = result.as_ref();
                    if let Some(bytes) = qr {
                        s.qr = Some(image::Handle::from_bytes(bytes.clone()));
                    }
                    if value["rev"].as_u64() != Some(s.saved.rev)
                        || sent != &s.saved.rows
                        || !path().exists()
                        || music != &s.saved.music
                    {
                        let (collection, listening, rows, rev) = sync::merged(
                            &self.podcasts.collection,
                            &self.podcasts.listening,
                            sent,
                            value,
                        )?;
                        let next = Snapshot {
                            url,
                            rev,
                            rows,
                            music: music.clone(),
                        };
                        collection
                            .save()
                            .and_then(|_| podcast::save_listening(&listening))
                            .map_err(|e| e.to_string())?;
                        self.podcasts.collection = collection;
                        self.podcasts.listening = listening;
                        if self.podcasts.selected.is_none() {
                            self.podcasts.selected = self
                                .podcasts
                                .collection
                                .favorites
                                .first()
                                .map(|f| f.feed_url.clone());
                        }
                        write(&next).map_err(|e| e.to_string())?;
                        s.saved = next;
                    }
                    Ok(())
                }) {
                    Ok(()) => format!("Connected · Synced · Revision {}", s.saved.rev),
                    Err(e) => e,
                };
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
    pub(crate) fn server_view(&self, p: AppPalette) -> Element<'_, Message> {
        use ServerMessage::*;
        let s = &self.server;
        let mut view=column![text("Private server").size(20),
            text("Connect with Tailscale to share podcasts, progress and music playlists. Your music stays on this computer until you choose an upload.").size(13),
            text_input("https://server.tailnet.ts.net:8443",&s.input).padding(8).on_input(|v|Message::Server(Url(v))),
            row![button(text(if s.busy{"Syncing…"}else if s.enabled(){"Connect & sync"}else{"Connect"}).size(13))
                .on_press_maybe((!s.busy&&s.uploading.is_none()&&!s.pairing).then_some(Message::Server(Connect))).style(theme::primary_button(p)),
                button(text("Disconnect").size(13)).on_press_maybe((s.enabled()&&!s.busy&&!s.pairing&&s.uploading.is_none()).then_some(Message::Server(Disconnect))).style(theme::quiet_button(p))].spacing(8),
            text(&s.status).size(13)].spacing(10);
        if s.enabled() {
            view = view.push(
                row![
                    text(&s.saved.url).size(14),
                    button("Copy link")
                        .on_press(Message::Server(CopyLink))
                        .style(theme::quiet_button(p))
                ]
                .spacing(8),
            );
            if let Some(qr) = &s.qr {
                view = view.push(image(qr.clone()).width(150).height(150));
            }
            view=view.push(text("Open in Safari → Share → Add to Home Screen. Launch the installed app before pairing.").size(13))
                .push(button(text("Share Podcast Index credentials").size(13)).on_press_maybe((!s.pairing).then_some(Message::Server(Share))).style(theme::secondary_button(p)))
                .push(text(&s.code).size(13)).push(self.upload_button(p));
        }
        view.into()
    }
}
