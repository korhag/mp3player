// ------------------------------------------------------------
// Module: playback
// Purpose: Play, skip, seek, load, and point a missing file at
//          its new location.
// ------------------------------------------------------------

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use iced::Task;
use iced::widget::image;

use crate::audio::Phase;
use crate::config;
use crate::library::{self, Track};
use crate::queue::{Removed, Step};

use super::{LoadMode, Message, State};

pub(crate) const MISSING_HINT: &str = "File not found - right-click > Locate file...";

impl State {
    pub(crate) fn on_tick(&mut self) -> Task<Message> {
        let snapshot = self.audio.snapshot();
        if snapshot.awaiting_transport() {
            // Position, duration, errors, and end events still describe an older command.
            return Task::none();
        }
        if self.saved.playback.is_some() {
            self.update_clip_playback(&snapshot);
            return Task::none();
        }
        if self.seek_drag.is_none() {
            self.position = self.reported_position(snapshot.position);
        }
        if snapshot.generation != self.duration_generation {
            self.learn_playback_duration(snapshot.duration);
        }
        self.sync_listening_memory();
        let playing = snapshot.active && !snapshot.paused && !snapshot.loading;
        if playing && self.listening_saved_at.elapsed() >= config::RESUME_SAVE_EVERY {
            self.flush_listening();
        }
        if snapshot.generation != self.seen_generation {
            self.seen_generation = snapshot.generation;
            self.end_armed = snapshot.active;
            if let Some(error) = snapshot.error {
                self.note_open_error(error);
            } else if !snapshot.loading
                && (self.status == "Opening stream..." || self.status.starts_with("Resuming at "))
            {
                self.status.clear();
            }
            return Task::none();
        }
        if self.end_armed && snapshot.active && snapshot.empty && !snapshot.paused {
            self.end_armed = false;
            return self.skip_next(true);
        }
        Task::none()
    }

    pub(crate) fn toggle_play(&mut self) -> Task<Message> {
        let snapshot = self.audio.snapshot();
        if self.saved.playback.is_some() {
            self.toggle_clip_playback(&snapshot);
            return Task::none();
        }
        let phase = snapshot.transport_phase();
        if phase == Phase::Stopped
            || (snapshot.empty && !snapshot.loading && !snapshot.awaiting_transport())
        {
            return self.start_current();
        }
        if phase == Phase::Paused {
            self.audio.resume();
        } else {
            self.sync_listening_memory();
            self.flush_listening();
            self.audio.pause();
        }
        Task::none()
    }

    pub(crate) fn skip_next(&mut self, automatic: bool) -> Task<Message> {
        match self.queue.go_next(automatic) {
            Step::Play => self.start_current(),
            Step::Restart => self.start_from_beginning(),
            Step::End => {
                self.stop_playback();
                self.persist();
                Task::none()
            }
        }
    }

    pub(crate) fn skip_previous(&mut self) -> Task<Message> {
        if self.saved.playback.is_some() {
            self.start_clip_file(Duration::ZERO, false);
            return Task::none();
        }
        match self.queue.go_previous(self.position) {
            Step::Play => self.start_current(),
            Step::Restart => {
                let snapshot = self.audio.snapshot();
                if snapshot.active && !snapshot.empty {
                    self.audio.seek(Duration::ZERO);
                    self.position = Duration::ZERO;
                    self.resume_hold = Some(Duration::ZERO);
                    self.resume_hold_since = std::time::Instant::now();
                    if let Some(url) = self.resume_url.clone() {
                        self.podcasts.listening.positions.remove(&url);
                    }
                    self.flush_listening();
                    Task::none()
                } else {
                    self.start_from_beginning()
                }
            }
            Step::End => Task::none(),
        }
    }

    pub(crate) fn start_current(&mut self) -> Task<Message> {
        self.begin_playback(None, false)
    }

    // --------------------------------------------------------
    // Method: start_from_beginning
    // Purpose: Restarts the current track. Repeat-one and the
    //          previous button use this so a saved position is
    //          not applied on top of an intentional restart.
    // --------------------------------------------------------
    pub(crate) fn start_from_beginning(&mut self) -> Task<Message> {
        self.begin_playback(Some(Duration::ZERO), false)
    }

    pub(crate) fn resume_queue_at(&mut self, position: Duration, paused: bool) -> Task<Message> {
        self.begin_playback(Some(position), paused)
    }

    fn begin_playback(&mut self, position: Option<Duration>, paused: bool) -> Task<Message> {
        self.saved.playback = None;
        self.status.clear();
        if let Some(track) = self.queue.current_mut()
            && track.podcast_episode.is_none()
            && !track.path.as_os_str().is_empty()
            && let Some((key, episode)) = self.podcasts.identify_download(&track.path)
        {
            track.podcast_episode = Some(key);
            track.stream_url = Some(episode.audio_url.clone());
            if track.duration.is_zero() {
                track.duration = episode.duration();
            }
        }
        let next_url = self
            .queue
            .current()
            .and_then(|track| track.stream_url.clone());
        let same_episode = self.resume_url == next_url && next_url.is_some();
        if !same_episode {
            self.sync_listening_memory();
            self.flush_listening();
        }
        if position == Some(Duration::ZERO)
            && let Some(url) = &next_url
        {
            self.podcasts.listening.positions.remove(url);
        }
        let Some(track) = self.queue.current() else {
            self.stop_playback();
            self.cover = None;
            return Task::none();
        };
        let cover = track.cover.clone();
        let path = track.path.clone();
        let stream_url = track.stream_url.clone();
        let duration = track.duration;
        let local = track.plays_from_file();
        let start_at = position.unwrap_or_else(|| {
            stream_url
                .as_ref()
                .and_then(|url| self.podcasts.listening.positions.get(url).copied())
                .and_then(|secs| crate::podcast::resume_point(secs, duration))
                .unwrap_or(Duration::ZERO)
        });
        self.cover = cover.map(image::Handle::from_bytes);
        self.position = start_at;
        self.seek_drag = None;
        self.resume_url = stream_url.clone();
        self.resume_duration = duration;
        self.resume_hold = (start_at > Duration::ZERO).then_some(start_at);
        self.resume_hold_since = std::time::Instant::now();
        self.podcasts.resume_skip_sync = false;
        // Ignore a decoder length until this request replaces the snapshot.
        // The length still published belongs to the previous track.
        self.duration_generation = self.audio.snapshot().generation;
        if start_at > Duration::ZERO {
            self.status = format!("Resuming at {}", crate::util::format_time(start_at));
        }
        if local {
            if let Some(track) = self.queue.current_mut() {
                track.missing = false;
            }
            self.audio.open_file(path, start_at, paused);
            self.persist();
            return Task::none();
        }
        if let Some(url) = stream_url {
            if start_at == Duration::ZERO {
                self.status = "Opening stream...".to_string();
            }
            self.audio.open_stream(url, start_at, paused);
            self.persist();
            return Task::none();
        }
        if let Some(track) = self.queue.current_mut() {
            track.missing = true;
        }
        self.status = MISSING_HINT.to_string();
        self.stop_playback();
        self.persist();
        Task::none()
    }

    pub(crate) fn stop_playback(&mut self) {
        self.sync_listening_memory();
        self.flush_listening();
        self.resume_url = None;
        self.resume_hold = None;
        self.audio.stop();
        self.saved.playback = None;
        self.end_armed = false;
        self.position = Duration::ZERO;
        self.seek_drag = None;
    }

    pub(crate) fn release_seek(&mut self) -> Task<Message> {
        if let Some(value) = self.seek_drag.take() {
            let position = Duration::from_secs_f32(value.max(0.0));
            self.position = position;
            self.resume_hold = None;
            self.audio.seek(position);
            self.sync_listening_memory();
            self.flush_listening();
        }
        Task::none()
    }

    // --------------------------------------------------------
    // Method: reported_position
    // Purpose: Keeps the resumed playhead on screen until the
    //          audio thread reports a matching position.
    // --------------------------------------------------------
    fn reported_position(&mut self, reported: Duration) -> Duration {
        let Some(hold) = self.resume_hold else {
            return reported;
        };
        let caught_up = if hold == Duration::ZERO {
            reported < Duration::from_secs(2)
        } else {
            reported > Duration::from_secs(1) && reported + Duration::from_secs(2) >= hold
        };
        if caught_up || self.resume_hold_since.elapsed() >= Duration::from_secs(3) {
            self.resume_hold = None;
            reported
        } else {
            hold
        }
    }

    // --------------------------------------------------------
    // Method: sync_listening_memory
    // Purpose: Copies the playhead into the episode map. Disk
    //          writes happen on a timer and when playback changes.
    // --------------------------------------------------------
    pub(crate) fn sync_listening_memory(&mut self) {
        if self.resume_hold.is_some() || self.podcasts.resume_skip_sync {
            return;
        }
        let Some(url) = self.resume_url.clone() else {
            return;
        };
        crate::podcast::note_listen(
            &mut self.podcasts.listening,
            &url,
            self.position,
            self.resume_duration,
        );
    }

    pub(crate) fn flush_listening(&mut self) {
        self.listening_saved_at = std::time::Instant::now();
        let _ = crate::podcast::save_listening(&self.podcasts.listening);
    }

    pub(crate) fn seek_by(&mut self, delta: f32) -> Task<Message> {
        let total = self
            .saved
            .playback
            .as_ref()
            .map(|playback| &playback.track)
            .or_else(|| self.queue.current())
            .map(|track| track.duration.as_secs_f32())
            .unwrap_or(0.0);
        let next = crate::util::skip_target(self.position.as_secs_f32(), delta, total);
        let position = Duration::from_secs_f32(next);
        self.position = position;
        self.seek_drag = None;
        self.resume_hold = None;
        self.audio.seek(position);
        self.sync_listening_memory();
        self.flush_listening();
        Task::none()
    }

    pub(crate) fn remove_index(&mut self, index: usize) -> Task<Message> {
        let removed = self.queue.remove_display(index);
        self.finish_removal(removed)
    }

    pub(crate) fn remove_queued_paths(
        &mut self,
        paths: &[PathBuf],
        is_folder: bool,
    ) -> Task<Message> {
        let removed = self.queue.remove_paths(paths, is_folder);
        self.finish_removal(removed)
    }

    fn finish_removal(&mut self, removed: Removed) -> Task<Message> {
        self.menu = None;
        if removed.count == 0 {
            self.status = "No matching tracks in the queue.".to_string();
            return Task::none();
        }
        let count = track_count(removed.count);
        let message = format!("Removed {count} from the queue.");
        if removed.current {
            self.refresh_cover();
            if self.saved.playback.is_none() {
                let phase = self.queue_phase();
                if self.queue.is_empty() || phase == Phase::Stopped {
                    self.stop_playback();
                } else {
                    let task = self.begin_playback(None, phase == Phase::Paused);
                    if self.queue.current().is_some_and(|track| !track.missing) {
                        self.status = message;
                    }
                    return task;
                }
            }
        }
        self.status = message;
        self.persist();
        Task::none()
    }

    fn queue_phase(&self) -> Phase {
        self.audio.snapshot().transport_phase()
    }

    pub(crate) fn append_folder_tracks(
        &mut self,
        tracks: Vec<Track>,
        interrupt: bool,
        first_path: Option<&Path>,
        already_queued: usize,
        unavailable: usize,
        explicit_files: &HashSet<PathBuf>,
    ) -> Task<Message> {
        self.menu = None;
        if tracks.is_empty() && already_queued == 0 && unavailable == 0 {
            self.status = "No supported audio files found.".to_string();
            return Task::none();
        }
        let total = tracks.len();
        let start = self.queue.len();
        let added = self.queue.append_folder_tracks(tracks, explicit_files);
        let skipped = already_queued + total - added;
        let mut counts = Vec::new();
        if added > 0 {
            counts.push(format!("Added {} to the queue.", track_count(added)));
        }
        if skipped > 0 {
            counts.push(format!("{} already queued.", track_count(skipped)));
        }
        if unavailable > 0 {
            counts.push(format!(
                "{} unavailable. Refresh folders to rescan.",
                track_count(unavailable)
            ));
        }
        let message = counts.join(" ");
        let idle = self.saved.playback.is_none() && self.queue_phase() == Phase::Stopped;
        if interrupt || (idle && added > 0) {
            let preferred = first_path.and_then(|path| {
                let from = if explicit_files.contains(&library::path_key(path)) {
                    start
                } else {
                    0
                };
                self.queue.local_index_from(path, from)
            });
            let index = preferred.unwrap_or_else(|| {
                let new_tracks = &self.queue.tracks()[start..];
                start
                    + new_tracks
                        .iter()
                        .position(|track| !track.missing)
                        .unwrap_or(0)
            });
            if self.queue.select_display(index) {
                let task = self.start_current();
                if self.queue.current().is_some_and(|track| !track.missing) {
                    self.status = message;
                }
                return task;
            }
        }
        self.status = message;
        if added > 0 {
            self.persist();
        }
        Task::none()
    }

    pub(crate) fn play_folder_file(&mut self, track: Track) -> Task<Message> {
        self.menu = None;
        let index = self
            .queue
            .local_index_from(&track.path, 0)
            .unwrap_or_else(|| {
                let index = self.queue.len();
                self.queue.push_many(vec![track]);
                index
            });
        self.queue.select_display(index);
        self.start_current()
    }

    pub(crate) fn finish_load(&mut self, tracks: Vec<Track>, mode: LoadMode) -> Task<Message> {
        if matches!(mode, LoadMode::Restore { .. })
            && let Some(session) = self.updater.resume.take()
        {
            return self.restore_after_update(session, tracks);
        }
        if tracks.is_empty() {
            self.status = "No supported audio files found.".to_string();
            return Task::none();
        }
        match mode {
            LoadMode::ReplaceAndPlay => {
                self.queue.clear();
                self.queue.push_many(tracks);
                let _ = self.queue.select_display(0);
                self.start_current()
            }
            LoadMode::Append { interrupt } => {
                let start = self.queue.len();
                let idle = self.saved.playback.is_none() && self.queue_phase() == Phase::Stopped;
                self.queue.push_many(tracks);
                if interrupt || idle {
                    let _ = self.queue.select_display(start);
                    self.start_current()
                } else {
                    self.status = "Added tracks to the queue.".to_string();
                    self.persist();
                    Task::none()
                }
            }
            LoadMode::Restore { index } => {
                self.queue.clear();
                self.queue.push_many(tracks);
                if let Some(index) = index {
                    let last = self.queue.len().saturating_sub(1);
                    let _ = self.queue.select_display(index.min(last));
                }
                self.refresh_cover();
                self.persist();
                Task::none()
            }
        }
    }

    pub(crate) fn refresh_cover(&mut self) {
        self.cover = self.queue.current().and_then(|track| {
            track
                .cover
                .as_ref()
                .map(|bytes| image::Handle::from_bytes(bytes.clone()))
        });
    }

    // --------------------------------------------------------
    // Method: relocate
    // Purpose: Swaps a moved file for the path the user picked,
    //          including every saved playlist that used the old path.
    // --------------------------------------------------------
    pub(crate) fn relocate(&mut self, index: usize, path: PathBuf) -> Task<Message> {
        let Some(old) = self
            .queue
            .tracks()
            .get(index)
            .map(|track| track.path.clone())
        else {
            return Task::none();
        };
        if old.as_os_str().is_empty() {
            self.status = "Download the episode instead of locating a file.".to_string();
            return Task::none();
        }
        let loaded = Track::load(&path);
        let current_path = self.queue.current().map(|track| track.path.clone());
        let rows = self.queue.retarget(&old, &loaded);
        let playlists = library::replace_path(&config::playlist_dir(), &old, &path).unwrap_or(0);
        self.status = format!("Updated {rows} queued track(s) and {playlists} playlist(s).");
        self.persist();
        if current_path.as_deref() == Some(old.as_path()) {
            self.start_current()
        } else {
            Task::none()
        }
    }

    fn note_open_error(&mut self, error: String) {
        let stream = self
            .queue
            .current()
            .is_some_and(|track| track.stream_url.is_some() && !track.plays_from_file());
        let missing_file = self
            .queue
            .current()
            .is_some_and(|track| track.stream_url.is_none() && !track.plays_from_file());
        if !stream && (missing_file || error.starts_with("Could not open")) {
            if let Some(track) = self.queue.current_mut() {
                if !track.plays_from_file() {
                    track.missing = true;
                    self.status = MISSING_HINT.to_string();
                    return;
                }
            }
        }
        self.status = error;
    }
}

fn track_count(count: usize) -> String {
    let noun = if count == 1 { "track" } else { "tracks" };
    format!("{count} {noun}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_uses_the_checkpoint_even_near_the_end_of_an_episode() {
        config::with_test_data(|_| {
            let mut state = State::from_settings(&crate::settings::Settings::default());
            crate::audio::AudioHandle::with_stalled_worker(Default::default(), |audio| {
                state.audio = audio;
                let duration = Duration::from_secs(100);
                let url = "https://example.org/episode.mp3";
                state
                    .queue
                    .push_many(vec![Track::from_stream("Episode", "Show", url, duration)]);
                state.podcasts.listening.positions.insert(url.into(), 30.0);
                let _ = state.start_current();
                assert_eq!(state.position, Duration::from_secs(30));
                let position = Duration::from_millis(99_250);
                let _ = state.resume_queue_at(position, true);
                assert_eq!(state.position, position);
                assert_eq!(state.queue_phase(), Phase::Paused);
                let _ = state.start_from_beginning();
                assert_eq!(state.position, Duration::ZERO);
                assert_eq!(state.queue_phase(), Phase::Playing);
            });
        });
    }

    #[test]
    fn mixed_import_keeps_explicit_rows_and_plays_the_requested_occurrence() {
        config::with_test_data(|directory| {
            let mut state = State::from_settings(&crate::settings::Settings::default());
            let song = directory.join("song.mp3");
            let album = directory.join("album.flac");
            let missing = directory.join("missing.mp3");
            state
                .queue
                .push_many(vec![Track::from_path(&song), Track::from_path(&album)]);
            let files = HashSet::from([library::path_key(&missing), library::path_key(&song)]);
            let tracks = vec![
                Track::load(&missing),
                Track::from_path(&song),
                Track::from_path(&album),
                Track::from_path(&directory.join("new.flac")),
            ];
            let _ = state.append_folder_tracks(tracks, true, Some(&song), 0, 0, &files);
            assert_eq!(state.queue.len(), 5);
            assert_eq!(state.queue.current_display_index(), Some(3));
            assert_eq!(state.queue.tracks()[4].title, "new");
            let _ = state.append_folder_tracks(
                vec![Track::from_path(&song)],
                true,
                Some(&album),
                1,
                0,
                &files,
            );
            assert_eq!(state.queue.len(), 6);
            assert_eq!(state.queue.current_display_index(), Some(1));
        });
    }

    #[test]
    fn rapid_folder_removals_follow_the_latest_transport_click() {
        config::with_test_data(|directory| {
            let mut state = State::from_settings(&crate::settings::Settings::default());
            let playing = crate::audio::Snapshot {
                active: true,
                paused: false,
                empty: false,
                ..Default::default()
            };
            crate::audio::AudioHandle::with_stalled_worker(playing, |audio| {
                state.audio = audio;
                let mut tracks = Vec::new();
                for name in ["first", "second", "third", "fourth"] {
                    let mut track = Track::from_stream(name, "Show", "stream", Duration::ZERO);
                    track.path = directory.join(name).join("audio.mp3");
                    tracks.push(track);
                }
                state.queue.push_many(tracks);
                let _ = state.toggle_play();
                let _ = state.remove_queued_paths(&[directory.join("first")], true);
                assert_eq!(state.queue.current().unwrap().title, "second");
                assert_eq!(state.queue_phase(), Phase::Paused);
                let _ = state.remove_queued_paths(&[directory.join("second")], true);
                assert_eq!(state.queue_phase(), Phase::Paused);
                let _ = state.toggle_play();
                let _ = state.remove_queued_paths(&[directory.join("third")], true);
                assert_eq!(state.queue.current().unwrap().title, "fourth");
                assert_eq!(state.queue_phase(), Phase::Playing);
            });
        });
    }

    #[test]
    fn editing_a_stopped_queue_keeps_it_idle_and_play_file_reuses_its_row() {
        config::with_test_data(|directory| {
            let mut state = State::from_settings(&crate::settings::Settings::default());
            let jazz = directory.join("jazz");
            let first = jazz.join("opening.flac");
            let second = directory.join("encore.mp3");
            state
                .queue
                .push_many(vec![Track::from_path(&first), Track::from_path(&second)]);
            let _ = state.remove_queued_paths(&[jazz], true);
            assert_eq!(state.queue.current().unwrap().path, second);
            assert!(
                !state.queue.current().unwrap().missing,
                "stopped removal must not open the next file"
            );
            assert_eq!(state.status, "Removed 1 track from the queue.");

            let _ = state.append_folder_tracks(vec![], false, Some(&second), 1, 0, &HashSet::new());
            assert_eq!(state.queue.len(), 1);
            assert!(!state.queue.current().unwrap().missing);
            assert_eq!(state.status, "1 track already queued.");
            let _ = state.append_folder_tracks(vec![], false, None, 0, 2, &HashSet::new());
            assert_eq!(
                state.status,
                "2 tracks unavailable. Refresh folders to rescan."
            );
            let _ = state.append_folder_tracks(vec![], true, Some(&second), 1, 0, &HashSet::new());
            assert!(
                state.queue.current().unwrap().missing,
                "interrupt should open the requested existing track"
            );
            let _ = state.play_folder_file(Track::from_path(&second));
            assert_eq!(state.queue.len(), 1);
            assert!(
                state.queue.current().unwrap().missing,
                "Play should try the file"
            );
        });
    }
}
