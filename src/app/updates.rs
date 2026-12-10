use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use iced::Task;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Message, State};
use crate::audio::Phase;
use crate::library::Track;
use crate::update::Offer;

#[derive(Default)]
pub(crate) struct Updater {
    pub offer: Option<Offer>,
    pub dialog_open: bool,
    pub checking: bool,
    pub preparing: bool,
    pub checked: bool,
    pub error: Option<String>,
    pub check_error: Option<String>,
    pub(super) resume: Option<RestartSession>,
}

impl Updater {
    pub(super) fn finish_check(&mut self, result: Result<Option<Offer>, String>) {
        self.checking = false;
        self.checked = true;
        match result {
            Ok(offer) => {
                self.offer = offer;
                self.check_error = None;
            }
            Err(error) => {
                self.offer = None;
                self.check_error = Some(error);
            }
        }
    }
}

// Normal launches restore local queue paths. Only an update restart also restores
// stream-only rows, the exact playhead, and whether playback was paused.
#[derive(Serialize, Deserialize)]
pub(super) struct RestartSession {
    streams: Vec<(usize, Track)>,
    current: Option<usize>,
    playback: Option<ResumePlayback>,
}

#[derive(Serialize, Deserialize)]
struct ResumePlayback {
    clip: Option<Uuid>,
    position: Duration,
    paused: bool,
}

fn restart_path() -> PathBuf {
    crate::config::data_dir().join("update-session.json")
}

impl State {
    pub(super) fn check_for_updates(&mut self, manual: bool) -> Task<Message> {
        if self.updater.checking || self.updater.preparing {
            return Task::none();
        }
        if manual {
            self.updater.error = None;
        }
        self.updater.checking = true;
        Task::perform(
            async {
                tokio::task::spawn_blocking(crate::update::check_workspace)
                    .await
                    .map_err(|e| format!("The update check stopped: {e}"))?
            },
            Message::UpdateChecked,
        )
    }

    pub(super) fn install_update(&mut self) -> Task<Message> {
        let Some(offer) = &self.updater.offer else {
            return Task::none();
        };
        if self.updater.checking || self.updater.preparing {
            return Task::none();
        }
        self.updater.error = None;
        self.updater.preparing = true;
        #[cfg(windows)]
        return Task::perform(
            crate::update_windows::prepare(offer.source_fingerprint.clone()),
            Message::UpdatePrepared,
        );
        #[cfg(not(windows))]
        {
            let expected = offer.source_fingerprint.clone();
            self.restart_with(move || {
                if !crate::update::check_workspace()?
                    .is_some_and(|o| o.source_fingerprint == expected)
                {
                    return Err("The project changed during the update. Check again.".into());
                }
                crate::update::launch_installer().map_err(|e| e.to_string())
            })
        }
    }

    #[cfg(windows)]
    pub(super) fn finish_update_build(
        &mut self,
        result: Result<crate::update_windows::PreparedUpdate, String>,
    ) -> Task<Message> {
        match result {
            Ok(prepared) => self.restart_with(|| crate::update_windows::launch(prepared)),
            Err(error) => self.update_failed(error),
        }
    }

    fn update_failed(&mut self, error: String) -> Task<Message> {
        self.updater.preparing = false;
        self.updater.error = Some(error);
        self.updater.dialog_open = true;
        Task::none()
    }

    fn restart_with(&mut self, launch: impl FnOnce() -> Result<(), String>) -> Task<Message> {
        if self.file_dialog_busy()
            || self.folders.editing_queue()
            || !self.podcasts.progress.is_empty()
        {
            return self.update_failed(
                "A file operation is in progress. Let it finish, then choose Update and restart."
                    .into(),
            );
        }
        self.sync_listening_memory();
        if let Err(error) = self
            .write_session()
            .and_then(|_| self.save_update_session())
        {
            return self.update_failed(format!("Could not save the listening session: {error}"));
        }
        match launch() {
            Ok(()) => iced::exit(),
            Err(error) => {
                let _ = fs::remove_file(restart_path());
                self.update_failed(error)
            }
        }
    }

    fn save_update_session(&self) -> io::Result<()> {
        let snapshot = self.audio.snapshot();
        let phase = snapshot.transport_phase();
        let clip = self.saved.playback.as_ref();
        let active = phase != Phase::Stopped || clip.is_some_and(|c| c.loading());
        let session = RestartSession {
            current: self.queue.current_display_index(),
            streams: self
                .queue
                .tracks()
                .iter()
                .enumerate()
                .filter(|(_, track)| !track.is_persistable() && track.stream_url.is_some())
                .map(|(index, track)| (index, track.clone()))
                .collect(),
            playback: active.then(|| ResumePlayback {
                clip: clip.map(|c| c.id),
                position: self.position,
                paused: clip.map_or(phase == Phase::Paused, |c| c.paused_for_restart(&snapshot)),
            }),
        };
        let file = tempfile::NamedTempFile::new_in(crate::config::data_dir())?;
        serde_json::to_writer(file.as_file(), &session)?;
        file.persist(restart_path())?;
        Ok(())
    }

    pub(super) fn load_update_session(&mut self, restore: bool) {
        #[cfg(windows)]
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let error_path = dir.join("update-error.txt");
            if let Ok(error) = fs::read_to_string(&error_path) {
                self.updater.error = Some(error);
                self.updater.dialog_open = true;
                let _ = fs::remove_file(error_path);
            }
        }
        let path = restart_path();
        match fs::read(&path) {
            Ok(bytes) if restore => match serde_json::from_slice(&bytes) {
                Ok(session) => self.updater.resume = Some(session),
                Err(_) => {
                    self.status =
                        "Could not restore the update playhead. Restoring the saved queue.".into();
                    let _ = fs::remove_file(path);
                }
            },
            Ok(_) => {
                let _ = fs::remove_file(path);
            }
            Err(_) => {}
        }
    }

    pub(super) fn restore_after_update(
        &mut self,
        session: RestartSession,
        tracks: Vec<Track>,
    ) -> Task<Message> {
        // Merge the stream rows back between the freshly loaded local tracks.
        let mut files = tracks.into_iter();
        let mut queue = Vec::with_capacity(session.streams.len() + files.len());
        for (index, stream) in session.streams {
            let preceding = index.saturating_sub(queue.len());
            queue.extend(files.by_ref().take(preceding));
            queue.push(stream);
        }
        queue.extend(files);
        self.queue.clear();
        self.queue.push_many(queue);
        if let Some(index) = session.current {
            self.queue.select_display(index);
        }
        self.refresh_cover();
        let _ = fs::remove_file(restart_path());
        match session.playback {
            Some(ResumePlayback {
                clip: Some(id),
                position,
                paused,
            }) => self.play_clip_at(id, position, paused),
            Some(playback) => self.resume_queue_at(playback.position, playback.paused),
            None => Task::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn update_restart_restores_streams_between_local_rows_and_the_paused_playhead() {
        crate::config::with_test_data(|directory| {
            let local = Track::from_path(&directory.join("music.mp3"));
            let episode = Track::from_stream(
                "Episode",
                "Show",
                "https://example.org/episode.mp3",
                Duration::from_secs(200),
            );
            let position = Duration::from_millis(73_250);
            let mut before = State::from_settings(&Settings::default());
            before
                .queue
                .push_many(vec![local.clone(), episode, local.clone()]);
            before.queue.select_display(1);
            crate::audio::AudioHandle::with_stalled_worker(Default::default(), |audio| {
                before.audio = audio;
                let _ = before.resume_queue_at(position, true);
                before.save_update_session().unwrap();
            });
            drop(before);

            let settings = Settings::load();
            assert_eq!(settings.queue, vec![local.path.clone(), local.path.clone()]);
            let mut after = State::from_settings(&settings);
            after.load_update_session(true);
            crate::audio::AudioHandle::with_stalled_worker(Default::default(), |audio| {
                after.audio = audio;
                let tracks = settings
                    .queue
                    .iter()
                    .map(|path| Track::from_path(path))
                    .collect();
                let _ = after.finish_load(
                    tracks,
                    crate::app::LoadMode::Restore {
                        index: settings.queue_index,
                    },
                );
                assert_eq!(after.queue.len(), 3);
                assert_eq!(after.queue.current_display_index(), Some(1));
                assert_eq!(after.queue.current().unwrap().title, "Episode");
                assert_eq!(after.position, position);
                assert_eq!(after.audio.snapshot().transport_phase(), Phase::Paused);
                assert!(!restart_path().exists());
            });
        });
    }

    #[test]
    fn footer_and_update_dialog_work_at_minimum_size() {
        crate::config::with_test_data(|_| {
            let mut state = State::from_settings(&Settings::default());
            crate::ui::updates_view_qa(&mut state);
        });
    }
}
