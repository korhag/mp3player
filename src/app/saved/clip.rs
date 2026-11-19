use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use iced::Task;
use iced::widget::text_editor;
use tempfile::TempPath;
use uuid::Uuid;

use crate::audio::{self, Snapshot};
use crate::library::{self, Track};
use crate::podcast::{Clip, ClipRange, EpisodeKey, Note, NoteTarget, modified_after};
use crate::util::{format_clip_time, parse_clip_time};

use super::{Dialog, SavedMessage};
use crate::app::{Message, State};

#[derive(Debug, Clone, Copy)]
pub enum ClipField {
    Title,
    Start,
    End,
}

pub(crate) struct ClipDraft {
    pub id: Option<Uuid>,
    pub episode: EpisodeKey,
    pub title: String,
    pub start: String,
    pub end: String,
    pub note: text_editor::Content,
}

pub(crate) struct Mark {
    pub episode: EpisodeKey,
    pub start_ms: u64,
}

pub(crate) struct ClipPlayback {
    ticket: Uuid,
    pub track: Track,
    file: Option<Arc<TempPath>>,
    awaiting_generation: Option<u64>,
    finished: bool,
}

impl ClipPlayback {
    pub fn loading(&self) -> bool {
        self.file.is_none() || self.awaiting_generation.is_some()
    }

    pub fn playing(&self, snapshot: &Snapshot) -> bool {
        !self.loading() && !self.finished && snapshot.active && !snapshot.empty && !snapshot.paused
    }
}

impl State {
    pub(crate) fn markable_episode(&self, snapshot: &Snapshot) -> Option<&EpisodeKey> {
        if self.saved.playback.is_some()
            || !snapshot.active
            || snapshot.empty
            || snapshot.loading
            || snapshot.generation == self.duration_generation
        {
            return None;
        }
        self.queue.current()?.podcast_episode.as_ref()
    }

    pub(super) fn mark_clip_start(&mut self) {
        let snapshot = self.audio.snapshot();
        if let Some(key) = self.markable_episode(&snapshot) {
            self.saved.mark = Some(Mark {
                episode: key.clone(),
                start_ms: millis(snapshot.position),
            });
        }
    }

    pub(super) fn mark_clip_end(&mut self) {
        let snapshot = self.audio.snapshot();
        let Some(key) = self.markable_episode(&snapshot).cloned() else {
            return;
        };
        let Some(mark) = self.saved.mark.as_ref().filter(|mark| mark.episode == key) else {
            return;
        };
        let start = mark.start_ms;
        self.open_clip_draft(key, None);
        if let Some(Dialog::Clip(draft)) = &mut self.saved.dialog {
            draft.start = format_clip_time(start);
            draft.end = format_clip_time(millis(snapshot.position));
            self.saved.mark = None;
        }
    }

    pub(super) fn open_clip_draft(&mut self, episode: EpisodeKey, clip: Option<Clip>) {
        let Some((_, source)) = self.podcasts.find_episode(&episode) else {
            self.status = "The clip's episode is no longer available.".to_string();
            return;
        };
        let (id, title, start, end) = match clip {
            Some(clip) => (
                Some(clip.id),
                clip.title,
                format_clip_time(clip.range.start_ms),
                format_clip_time(clip.range.end_ms),
            ),
            None => (
                None,
                source.title.clone(),
                format_clip_time(0),
                String::new(),
            ),
        };
        self.open_saved_dialog(Dialog::Clip(ClipDraft {
            id,
            episode,
            title,
            start,
            end,
            note: text_editor::Content::new(),
        }));
    }

    pub(super) fn save_clip(&mut self, export: bool) -> Task<Message> {
        let Some(Dialog::Clip(draft)) = &self.saved.dialog else {
            return Task::none();
        };
        let Some(range) = parse_clip_time(&draft.start)
            .zip(parse_clip_time(&draft.end))
            .map(|(start_ms, end_ms)| ClipRange { start_ms, end_ms })
            .filter(|range| range.is_valid())
        else {
            self.saved.dialog_error =
                "Enter a start and end time, with the end after the start.".to_string();
            return Task::none();
        };
        let title = draft.title.trim().to_string();
        if title.is_empty() {
            self.saved.dialog_error = "Enter a clip name.".to_string();
            return Task::none();
        }
        let Some((show, episode)) = self.podcasts.episode_for_playback(&draft.episode) else {
            self.saved.dialog_error = "The clip's episode is no longer available.".to_string();
            return Task::none();
        };
        // RSS durations are whole seconds and may be rounded down.
        let max_ms = episode
            .duration_secs
            .saturating_mul(1000)
            .saturating_add(999);
        if episode.duration_secs > 0 && range.end_ms > max_ms {
            self.saved.dialog_error = "The end time is past the episode's duration.".to_string();
            return Task::none();
        }
        let mut collection = self.podcasts.collection.clone();
        let episode = collection.remember_episode(show, episode);
        let id = draft.id.unwrap_or_else(Uuid::new_v4);
        if let Some(clip) = collection.items.clips.iter_mut().find(|clip| clip.id == id) {
            clip.title = title;
            clip.range = range;
            clip.modified_ms = modified_after(clip.modified_ms);
        } else {
            collection.items.clips.insert(
                0,
                Clip {
                    id,
                    episode,
                    title,
                    range,
                    modified_ms: modified_after(0),
                },
            );
        }
        let note = draft.note.text().trim_end().to_string();
        if !note.trim().is_empty() {
            collection.items.notes.insert(
                0,
                Note {
                    id: Uuid::new_v4(),
                    target: NoteTarget::Clip(id),
                    text: note,
                    modified_ms: modified_after(0),
                },
            );
        }
        if self.commit_saved_dialog(collection, "Saved the clip.".to_string()) && export {
            return self.export_clip(id);
        }
        Task::none()
    }

    pub(super) fn play_clip(&mut self, id: Uuid) -> Task<Message> {
        let Some(clip) = self.podcasts.collection.items.clip(id) else {
            return Task::none();
        };
        let Some((show, episode)) = self.podcasts.episode_for_playback(&clip.episode) else {
            self.status = "The clip's episode is no longer available.".to_string();
            return Task::none();
        };
        let range = clip.range;
        let duration = Duration::from_millis(range.end_ms - range.start_ms);
        let mut track = Track::from_stream(&clip.title, &show.title, &episode.audio_url, duration);
        track.stream_url = None;
        let ticket = Uuid::new_v4();
        self.stop_playback();
        self.saved.playback = Some(ClipPlayback {
            ticket,
            track,
            file: None,
            awaiting_generation: None,
            finished: false,
        });
        self.status = "Preparing clip…".to_string();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    audio::prepare_clip(&episode, range).map(Arc::new)
                })
                .await
                .map_err(|error| error.to_string())?
            },
            move |result| Message::Saved(SavedMessage::ClipPrepared { ticket, result }),
        )
    }

    pub(super) fn finish_clip_preparation(
        &mut self,
        ticket: Uuid,
        result: Result<Arc<TempPath>, String>,
    ) {
        let Some(playback) = self
            .saved
            .playback
            .as_mut()
            .filter(|playback| playback.ticket == ticket)
        else {
            return;
        };
        match result {
            Ok(file) => {
                playback.file = Some(file);
                self.start_clip_file();
            }
            Err(error) => {
                self.saved.playback = None;
                self.status = format!("Could not play the clip: {error}");
            }
        }
    }

    pub(crate) fn start_clip_file(&mut self) {
        let Some(playback) = &mut self.saved.playback else {
            return;
        };
        let Some(file) = &playback.file else { return };
        let generation = self.audio.snapshot().generation;
        let path: &std::path::Path = file.as_ref().as_ref();
        if self.audio.play(PathBuf::from(path), Duration::ZERO) {
            playback.awaiting_generation = Some(generation);
            playback.finished = false;
            self.position = Duration::ZERO;
            self.seek_drag = None;
            self.status = "Opening clip…".to_string();
        } else {
            playback.finished = true;
            self.status = "Could not start clip playback.".to_string();
        }
    }

    pub(crate) fn update_clip_playback(&mut self, snapshot: &Snapshot) {
        let Some(playback) = &mut self.saved.playback else {
            return;
        };
        if let Some(generation) = playback.awaiting_generation {
            if generation == snapshot.generation {
                return;
            }
            playback.awaiting_generation = None;
            if let Some(error) = &snapshot.error {
                playback.finished = true;
                self.status = format!("Could not play the clip: {error}");
                return;
            }
            if self.status == "Opening clip…" {
                self.status.clear();
            }
        }
        if playback.loading() || playback.finished {
            return;
        }
        if snapshot.active && snapshot.empty {
            playback.finished = true;
            self.position = playback.track.duration;
            self.seek_drag = None;
            self.audio.stop();
            return;
        }
        if self.seek_drag.is_none() {
            self.position = snapshot.position.min(playback.track.duration);
        }
    }

    pub(crate) fn toggle_clip_playback(&mut self, snapshot: &Snapshot) {
        let Some(playback) = &self.saved.playback else {
            return;
        };
        if playback.loading() {
            return;
        }
        if playback.finished {
            self.start_clip_file();
        } else if snapshot.paused {
            self.audio.resume();
        } else {
            self.audio.pause();
        }
    }

    pub(super) fn export_clip(&mut self, id: Uuid) -> Task<Message> {
        if self.saved.mp3_busy || self.saved.transfer_busy {
            return Task::none();
        }
        let Some(clip) = self.podcasts.collection.items.clip(id) else {
            return Task::none();
        };
        let Some((_, episode)) = self.podcasts.episode_for_playback(&clip.episode) else {
            self.status = "The clip's episode is no longer available.".to_string();
            return Task::none();
        };
        self.saved.mp3_busy = true;
        let range = clip.range;
        let title: String = clip.title.chars().take(90).collect();
        let name = format!("{}.mp3", library::sanitize_name(&format!("Clip - {title}")));
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let path = rfd::FileDialog::new()
                        .add_filter("MP3 audio", &["mp3"])
                        .set_file_name(&name)
                        .save_file();
                    let Some(mut path) = path else {
                        return Ok(None);
                    };
                    if path.extension().is_none() {
                        path.set_extension("mp3");
                    }
                    audio::export_mp3(&episode, range, &path)
                        .map_err(|error| format!("Could not export the MP3: {error}"))?;
                    Ok(Some(format!("Exported {}.", path.display())))
                })
                .await
                .map_err(|error| error.to_string())?
            },
            |result| Message::Saved(SavedMessage::Mp3Finished(result)),
        )
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_a_clip_does_not_advance_the_queue_or_record_a_resume_point() {
        crate::config::with_test_data(|_| {
            let mut state = State::from_settings(&crate::settings::Settings::default());
            let url = "https://example.com/episode.mp3";
            let duration = Duration::from_secs(5);
            state.queue.push_many(vec![
                Track::from_stream("Episode", "Show", url, Duration::from_secs(100)),
                Track::from_path(std::path::Path::new("next.mp3")),
            ]);
            state.queue.select_display(0);
            state
                .podcasts
                .listening
                .positions
                .insert(url.to_string(), 42.0);
            state.saved.playback = Some(ClipPlayback {
                ticket: Uuid::new_v4(),
                track: Track::from_stream("Clip", "Show", url, duration),
                file: Some(Arc::new(
                    tempfile::NamedTempFile::new().unwrap().into_temp_path(),
                )),
                awaiting_generation: Some(1),
                finished: false,
            });
            state.update_clip_playback(&Snapshot {
                generation: 1,
                active: true,
                empty: true,
                ..Snapshot::default()
            });
            assert!(!state.saved.playback.as_ref().unwrap().finished);
            state.update_clip_playback(&Snapshot {
                generation: 2,
                active: true,
                empty: true,
                ..Snapshot::default()
            });
            assert!(state.saved.playback.as_ref().unwrap().finished);
            assert_eq!(state.position, duration);
            assert_eq!(state.queue.current_display_index(), Some(0));
            assert_eq!(state.podcasts.listening.positions[url], 42.0);
        });
    }
}
