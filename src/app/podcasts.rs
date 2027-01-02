// ------------------------------------------------------------
// Module: podcasts
// Purpose: Search, favorites, streaming playback, and downloads
//          for the Podcasts tab.
// ------------------------------------------------------------

use std::path::PathBuf;
use std::time::Duration;

use iced::Task;
use iced::widget::pane_grid;

use crate::library::Track;
use crate::podcast::{
    self, DragGesture, DragItem, DropSlot, DropTarget, Episode, EpisodeKey, FavoriteItem,
    GroupChange, KeyStatus, PodcastPane, Show,
};
use crate::settings::credentials;

use super::Message;
use super::State;

#[derive(Debug, Clone)]
pub enum PodcastMessage {
    QueryChanged(String),
    Search,
    SearchFinished(u64, Result<Vec<Show>, String>),
    FeedFinished {
        feed_url: String,
        result: Result<Show, String>,
    },
    OpenShow(String),
    RefreshShow(String),
    ToggleFavorite(String),
    RemoveShow(String),
    KeyChanged(String),
    SecretChanged(String),
    SaveKeys,
    ForgetKeys,
    CheckKey,
    KeyChecked {
        generation: u64,
        save: bool,
        status: KeyStatus,
    },
    OpenSignup,
    LoadOlder(String),
    OlderLoaded {
        generation: u64,
        feed_url: String,
        result: Result<Vec<Episode>, String>,
    },
    PlayEpisode {
        feed_url: String,
        guid: String,
        from_start: bool,
    },
    QueueEpisodeNext {
        feed_url: String,
        guid: String,
    },
    DownloadEpisode {
        feed_url: String,
        guid: String,
    },
    DownloadProgress {
        key: String,
        fraction: f32,
    },
    DownloadFinished {
        feed_url: String,
        guid: String,
        result: Result<PathBuf, String>,
    },
    RemoveDownload {
        feed_url: String,
        guid: String,
    },
    PaneDragged(pane_grid::DragEvent),
    PaneResized(pane_grid::ResizeEvent),
    SelectPaneTab {
        pane: pane_grid::Pane,
        tab: PodcastPane,
    },
    ResetLayout,
    EpisodeFilterChanged(String),
    SetEpisodesOnly(bool),
    ToggleDescription,
    SelectEpisode {
        feed_url: String,
        guid: String,
    },
    DragPressed {
        item: DragItem,
        x: f32,
        y: f32,
    },
    DragTarget {
        target: DropTarget,
        x: f32,
        y: f32,
    },
    DragReleased,
    ToggleGroup(usize),
    StartGroupRename(usize),
    GroupRenameInput(String),
    ConfirmGroupRename,
    CancelGroupRename,
    Ungroup(usize),
    MoveGroup {
        index: usize,
        delta: isize,
    },
    RemoveFromGroup(String),
    MarkPlayed {
        feed_url: String,
        guid: String,
        played: bool,
    },
    ArtworkReady {
        url: String,
        image: Option<(u32, u32, Vec<u8>)>,
    },
}

impl State {
    pub(crate) fn podcast(&mut self, message: PodcastMessage) -> Task<Message> {
        let task = self.handle_podcast(message);
        self.capture_open_show();
        task
    }

    fn handle_podcast(&mut self, message: PodcastMessage) -> Task<Message> {
        match message {
            PodcastMessage::QueryChanged(query) => {
                self.podcasts.query = query;
                Task::none()
            }
            PodcastMessage::Search => self.search_or_preview(),
            PodcastMessage::SearchFinished(generation, result) => {
                match result {
                    Ok(shows) => {
                        self.status = if shows.is_empty() {
                            "No shows matched that search.".to_string()
                        } else {
                            format!("Found {} shows.", shows.len())
                        };
                        self.podcasts.results = shows;
                    }
                    Err(error) => {
                        if self.podcasts.key_generation == generation && error.contains("rejected")
                        {
                            self.podcasts.key_status = KeyStatus::Rejected;
                        }
                        self.status = error;
                    }
                }
                Task::none()
            }
            PodcastMessage::FeedFinished { feed_url, result } => {
                if self.podcasts.finish_refresh(feed_url.clone(), result) {
                    self.remember_collection();
                }
                if self.podcasts.selected.as_deref() == Some(feed_url.as_str()) {
                    self.artwork_for(&feed_url)
                } else {
                    Task::none()
                }
            }
            PodcastMessage::OpenShow(feed_url) => {
                self.podcasts.drag = None;
                self.podcasts.drop_target = None;
                self.open_show(feed_url)
            }
            PodcastMessage::RefreshShow(feed_url) => {
                self.menu = None;
                self.refresh_feed(feed_url)
            }
            PodcastMessage::ToggleFavorite(feed_url) => self.toggle_favorite(feed_url),
            PodcastMessage::RemoveShow(feed_url) => self.remove_show(feed_url),
            PodcastMessage::KeyChanged(key) => {
                self.podcasts.key_input = key;
                self.podcasts.key_generation += 1;
                self.podcasts.key_status = KeyStatus::Missing;
                Task::none()
            }
            PodcastMessage::SecretChanged(secret) => {
                self.podcasts.secret_input = secret;
                self.podcasts.key_generation += 1;
                self.podcasts.key_status = KeyStatus::Missing;
                Task::none()
            }
            PodcastMessage::SaveKeys => self.start_key_check(!podcast::using_environment()),
            PodcastMessage::ForgetKeys => self.forget_keys(),
            PodcastMessage::CheckKey => {
                self.podcasts.key_input = self.podcasts.saved_key.clone();
                self.podcasts.secret_input = self.podcasts.saved_secret.clone();
                self.start_key_check(false)
            }
            PodcastMessage::KeyChecked {
                generation,
                save,
                status,
            } => {
                if generation != self.podcasts.key_generation {
                    return Task::none();
                }
                if save && status == KeyStatus::Valid {
                    let p = &mut self.podcasts;
                    if let Err(error) = credentials::save(&p.key_input, &p.secret_input) {
                        p.key_status = KeyStatus::Unreachable(error.into());
                        return Task::none();
                    }
                    p.saved_key = p.key_input.clone();
                    p.saved_secret = p.secret_input.clone();
                    if !self.finish_key_change() {
                        return Task::none();
                    }
                }
                if let KeyStatus::Unreachable(message) = &status {
                    self.status = message.clone();
                } else if matches!(status, KeyStatus::Rejected) {
                    self.status = "Podcast Index rejected that API key.".to_string();
                }
                let connected = matches!(status, KeyStatus::Valid);
                self.podcasts.key_status = status;
                if connected {
                    self.status = "Podcast Index connected.".into();
                    self.start_favorite_refresh()
                } else {
                    Task::none()
                }
            }
            PodcastMessage::OpenSignup => {
                self.status = match podcast::open_signup() {
                    Ok(podcast::SignupPlace::Window) => {
                        "Sign up in the window that opened. Podcast Index emails the key and secret. Paste them here. Use an address that is not a free inbox such as Gmail.".to_string()
                    }
                    Ok(podcast::SignupPlace::Browser) => {
                        "Opened the Podcast Index signup page in your browser. They email the key and secret. Paste them here.".to_string()
                    }
                    Err(error) => error,
                };
                Task::none()
            }
            PodcastMessage::PlayEpisode {
                feed_url,
                guid,
                from_start,
            } => {
                self.menu = None;
                self.play_episode(&feed_url, &guid, false, from_start)
            }
            PodcastMessage::QueueEpisodeNext { feed_url, guid } => {
                self.menu = None;
                self.play_episode(&feed_url, &guid, true, false)
            }
            PodcastMessage::DownloadEpisode { feed_url, guid } => {
                self.menu = None;
                self.start_download(&feed_url, &guid)
            }
            PodcastMessage::DownloadProgress { key, fraction } => {
                self.podcasts.progress.insert(key, fraction);
                Task::none()
            }
            PodcastMessage::DownloadFinished {
                feed_url,
                guid,
                result,
            } => self.finish_download(feed_url, guid, result),
            PodcastMessage::RemoveDownload { feed_url, guid } => {
                self.menu = None;
                self.remove_download(&feed_url, &guid);
                Task::none()
            }
            PodcastMessage::LoadOlder(feed_url) => self.load_older(feed_url),
            PodcastMessage::OlderLoaded {
                generation,
                feed_url,
                result,
            } => self.store_older(generation, feed_url, result),
            PodcastMessage::PaneDragged(pane_grid::DragEvent::Dropped { pane, target }) => {
                podcast::layout::drop_pane(&mut self.podcasts.panes, pane, target);
                let _ = podcast::save_panes(&self.podcasts.panes);
                Task::none()
            }
            PodcastMessage::SelectPaneTab { pane, tab } => {
                if let Some(tabs) = self.podcasts.panes.get_mut(pane) {
                    tabs.select(tab);
                    let _ = podcast::save_panes(&self.podcasts.panes);
                }
                Task::none()
            }
            PodcastMessage::PaneDragged(_) => Task::none(),
            PodcastMessage::PaneResized(event) => {
                self.podcasts.panes.resize(event.split, event.ratio);
                let _ = podcast::save_panes(&self.podcasts.panes);
                Task::none()
            }
            PodcastMessage::ResetLayout => {
                self.podcasts.panes = podcast::default_panes();
                let _ = podcast::save_panes(&self.podcasts.panes);
                self.status = "Restored the podcast layout.".to_string();
                Task::none()
            }
            PodcastMessage::EpisodeFilterChanged(filter) => {
                self.podcasts.episode_filter = filter;
                Task::none()
            }
            PodcastMessage::ToggleDescription => {
                self.podcasts.description_expanded = !self.podcasts.description_expanded;
                Task::none()
            }
            PodcastMessage::SetEpisodesOnly(episodes_only) => {
                self.podcasts.episodes_only = episodes_only;
                if episodes_only {
                    self.refresh_open_show()
                } else {
                    Task::none()
                }
            }
            PodcastMessage::SelectEpisode { feed_url, guid } => {
                self.podcasts.selected_episode = Some((feed_url, guid));
                Task::none()
            }
            PodcastMessage::DragPressed { item, x, y } => {
                // The row widget saw this press. The subscription cursor
                // can still be the point from the previous move.
                self.podcasts.drag = Some(DragGesture::press(item, x, y));
                self.podcasts.drop_target = None;
                Task::none()
            }
            PodcastMessage::DragTarget { target, x, y } => {
                // The same row coordinates arm the drag and choose the
                // slot. A gap does not clear the last slot.
                if let Some(gesture) = &mut self.podcasts.drag {
                    gesture.follow(x, y);
                    self.podcasts.drop_target = Some(target);
                }
                Task::none()
            }
            PodcastMessage::DragReleased => self.release_drag(),
            PodcastMessage::ToggleGroup(index) => {
                podcast::toggle_collapsed(&mut self.podcasts.collection.groups, index);
                self.remember_collection();
                Task::none()
            }
            PodcastMessage::StartGroupRename(index) => {
                self.menu = None;
                if let Some(FavoriteItem::Group { name, .. }) =
                    self.podcasts.collection.groups.get(index)
                {
                    self.podcasts.group_rename_text = name.clone();
                    self.podcasts.rename_group = Some(index);
                }
                Task::none()
            }
            PodcastMessage::GroupRenameInput(text) => {
                self.podcasts.group_rename_text = text;
                Task::none()
            }
            PodcastMessage::ConfirmGroupRename => {
                if let Some(index) = self.podcasts.rename_group.take() {
                    let name = self.podcasts.group_rename_text.clone();
                    if podcast::rename_group(&mut self.podcasts.collection.groups, index, &name) {
                        self.remember_collection();
                    }
                }
                Task::none()
            }
            PodcastMessage::CancelGroupRename => {
                self.podcasts.rename_group = None;
                Task::none()
            }
            PodcastMessage::Ungroup(index) => {
                self.menu = None;
                if podcast::ungroup(&mut self.podcasts.collection.groups, index) {
                    self.remember_collection();
                }
                Task::none()
            }
            PodcastMessage::MoveGroup { index, delta } => {
                self.menu = None;
                if podcast::move_group_by(&mut self.podcasts.collection.groups, index, delta) {
                    self.remember_collection();
                }
                Task::none()
            }
            PodcastMessage::RemoveFromGroup(feed_url) => {
                self.menu = None;
                if podcast::remove_from_group(&mut self.podcasts.collection.groups, &feed_url) {
                    self.remember_collection();
                }
                Task::none()
            }
            PodcastMessage::MarkPlayed {
                feed_url,
                guid,
                played,
            } => self.mark_played(&feed_url, &guid, played),
            PodcastMessage::ArtworkReady { url, image } => {
                self.podcasts.artwork_pending.remove(&url);
                if let Some((width, height, pixels)) = image {
                    self.artwork.insert(
                        url,
                        iced::widget::image::Handle::from_rgba(width, height, pixels),
                    );
                }
                Task::none()
            }
        }
    }

    // --------------------------------------------------------
    // Method: capture_open_show
    // Purpose: Remembers the favorite on screen so the next launch
    //          can reopen it. Search previews are left unsaved.
    // --------------------------------------------------------
    fn capture_open_show(&mut self) {
        let Some(feed) = self.podcasts.selected.clone() else {
            return;
        };
        if self.podcasts.is_favorite(&feed) && self.saved_show != feed {
            self.saved_show = feed;
            self.persist();
        }
    }

    // --------------------------------------------------------
    // Method: request_artwork
    // Purpose: Fetches a show image once. Empty URLs and images
    //          already on screen are ignored.
    // --------------------------------------------------------
    pub(crate) fn request_artwork(&mut self, url: String) -> Task<Message> {
        let url = url.trim().to_string();
        if url.is_empty()
            || self.artwork.contains_key(&url)
            || self.podcasts.artwork_pending.contains(&url)
        {
            return Task::none();
        }
        self.podcasts.artwork_pending.insert(url.clone());
        Task::perform(podcast::fetch_artwork(url.clone()), |image| {
            Message::Podcast(PodcastMessage::ArtworkReady {
                url,
                image: image.ok(),
            })
        })
    }

    fn search_or_preview(&mut self) -> Task<Message> {
        let query = self.podcasts.query.trim().to_string();
        if let Some(url) = podcast::feed_url(&query) {
            return self.open_show(url);
        }
        self.search_shows()
    }

    fn open_show(&mut self, feed_url: String) -> Task<Message> {
        self.menu = None;
        if self.podcasts.selected.as_deref() != Some(feed_url.as_str()) {
            self.podcasts.selected = Some(feed_url.clone());
            self.podcasts.description_expanded = false;
            self.podcasts.episode_filter.clear();
            self.podcasts.selected_episode = None;
        }
        let artwork = self.artwork_for(&feed_url);
        Task::batch([artwork, self.refresh_feed(feed_url)])
    }

    pub(crate) fn refresh_open_show(&mut self) -> Task<Message> {
        match self.podcasts.selected.clone() {
            Some(feed_url) => self.refresh_feed(feed_url),
            None => Task::none(),
        }
    }

    fn refresh_feed(&mut self, feed_url: String) -> Task<Message> {
        if !self.podcasts.begin_refresh(&feed_url) {
            return Task::none();
        }
        Task::perform(podcast::fetch_show(feed_url.clone()), move |result| {
            Message::Podcast(PodcastMessage::FeedFinished { feed_url, result })
        })
    }

    fn artwork_for(&mut self, feed_url: &str) -> Task<Message> {
        let url = self
            .podcasts
            .find_show(feed_url)
            .and_then(|show| show.image_url.clone())
            .unwrap_or_default();
        self.request_artwork(url)
    }

    fn toggle_favorite(&mut self, feed_url: String) -> Task<Message> {
        self.menu = None;
        if self.podcasts.is_favorite(&feed_url) {
            return self.remove_show(feed_url);
        }
        let Some(show) = self.podcasts.find_show(&feed_url).cloned() else {
            return Task::none();
        };
        let mut collection = self.podcasts.collection.clone();
        collection.favorites.insert(0, show);
        collection
            .groups
            .insert(0, FavoriteItem::Show(feed_url.clone()));
        if !self.commit_collection(collection) {
            return Task::none();
        }
        self.podcasts.previews.remove(&feed_url);
        self.status = "Added to favorites.".to_string();
        if self.tab == super::Tab::Podcasts {
            self.open_show(feed_url)
        } else {
            self.refresh_feed(feed_url)
        }
    }

    fn remove_show(&mut self, feed_url: String) -> Task<Message> {
        self.menu = None;
        let mut collection = self.podcasts.collection.clone();
        let Some(index) = collection
            .favorites
            .iter()
            .position(|show| show.feed_url == feed_url)
        else {
            return Task::none();
        };
        let show = collection.favorites.remove(index);
        self.server
            .removed(&mut collection, format!("fav:{feed_url}"));
        collection.update_saved_sources(&show);
        podcast::forget_show(&mut collection.groups, &feed_url);
        if self.commit_collection(collection) {
            self.podcasts.previews.insert(feed_url, show);
            self.status = "Removed the show from favorites.".to_string();
        }
        Task::none()
    }

    fn drop_opens_show(&self, feed_url: &str, target: &DropTarget) -> bool {
        match target {
            DropTarget::OnShow(other) => other == feed_url,
            DropTarget::Slot(slot) => {
                podcast::drop_is_noop(&self.podcasts.collection.groups, feed_url, *slot)
            }
            DropTarget::OnGroup(_) => false,
        }
    }

    fn release_drag(&mut self) -> Task<Message> {
        let Some(gesture) = self.podcasts.drag.take() else {
            return Task::none();
        };
        let target = self.podcasts.drop_target.take();
        if !gesture.armed {
            if let DragItem::Show(feed_url) = gesture.item {
                return self.open_show(feed_url);
            }
            return Task::none();
        }
        let Some(target) = target else {
            if let DragItem::Show(feed_url) = gesture.item {
                return self.open_show(feed_url);
            }
            return Task::none();
        };
        if let DragItem::Show(feed_url) = &gesture.item
            && self.drop_opens_show(feed_url, &target)
        {
            return self.open_show(feed_url.clone());
        }
        let changed = match (gesture.item, target) {
            (DragItem::Show(feed), DropTarget::OnShow(other)) => {
                match podcast::group_with(&mut self.podcasts.collection.groups, &feed, &other) {
                    Some(GroupChange::Created(index)) => {
                        self.podcasts.group_rename_text = "New group".to_string();
                        self.podcasts.rename_group = Some(index);
                        true
                    }
                    Some(GroupChange::Joined(_)) => true,
                    None => false,
                }
            }
            (DragItem::Show(feed), DropTarget::OnGroup(index)) => {
                let Some(before) =
                    self.podcasts
                        .collection
                        .groups
                        .get(index)
                        .and_then(|item| match item {
                            FavoriteItem::Group { shows, .. } => Some(shows.len()),
                            FavoriteItem::Show(_) => None,
                        })
                else {
                    return Task::none();
                };
                podcast::move_show(
                    &mut self.podcasts.collection.groups,
                    &feed,
                    DropSlot::InGroup {
                        group: index,
                        before,
                    },
                )
            }
            (DragItem::Show(feed), DropTarget::Slot(slot)) => {
                podcast::move_show(&mut self.podcasts.collection.groups, &feed, slot)
            }
            (DragItem::Group(index), DropTarget::Slot(slot)) => {
                podcast::move_group(&mut self.podcasts.collection.groups, index, slot)
            }
            (DragItem::Group(index), DropTarget::OnGroup(other)) if index != other => {
                podcast::move_group(
                    &mut self.podcasts.collection.groups,
                    index,
                    DropSlot::Before(other),
                )
            }
            (DragItem::Group(index), DropTarget::OnShow(feed)) => {
                let Some(at) = podcast::container_index(&self.podcasts.collection.groups, &feed)
                else {
                    return Task::none();
                };
                podcast::move_group(
                    &mut self.podcasts.collection.groups,
                    index,
                    DropSlot::Before(at),
                )
            }
            _ => false,
        };
        if changed {
            self.remember_collection();
        }
        Task::none()
    }

    fn mark_played(&mut self, feed_url: &str, guid: &str, played: bool) -> Task<Message> {
        self.menu = None;
        let Some(url) = self
            .podcasts
            .find_show(feed_url)
            .and_then(|show| show.episodes.iter().find(|episode| episode.guid == guid))
            .map(|episode| episode.audio_url.clone())
        else {
            return Task::none();
        };
        podcast::mark_played(&mut self.podcasts.listening, &url, played);
        if self.resume_url.as_deref() == Some(url.as_str()) {
            self.podcasts.resume_skip_sync = true;
        }
        self.flush_listening();
        self.status = if played {
            "Marked as finished.".to_string()
        } else {
            "Marked as not finished.".to_string()
        };
        Task::none()
    }

    fn finish_key_change(&mut self) -> bool {
        if self.podcasts.credential_warning == Some(credentials::Warning::MigrationPending)
            && crate::settings::Settings::load().save().is_err()
        {
            self.podcasts.key_status = KeyStatus::Unreachable(
                "Could not clear the old settings file. Check file permissions and retry.".into(),
            );
            return false;
        }
        self.podcasts.credential_warning = None;
        true
    }

    fn forget_keys(&mut self) -> Task<Message> {
        let p = &mut self.podcasts;
        p.key_generation += 1;
        if let Err(error) = credentials::forget() {
            p.key_status = KeyStatus::Unreachable(error.into());
            return Task::none();
        }
        if !self.finish_key_change() {
            return Task::none();
        }
        let p = &mut self.podcasts;
        p.key_input.clear();
        p.secret_input.clear();
        p.saved_key.clear();
        p.saved_secret.clear();
        self.status = "Removed the saved Podcast Index credentials.".into();
        self.start_key_check(false)
    }

    // --------------------------------------------------------
    // Method: start_favorite_refresh
    // Purpose: Reads every favorite feed once after Podcast Index
    //          connects. A later key check does not start another pass.
    // --------------------------------------------------------
    fn start_favorite_refresh(&mut self) -> Task<Message> {
        if self.podcasts.startup_refresh_started {
            return Task::none();
        }
        self.podcasts.startup_refresh_started = true;
        let feeds: Vec<String> = self
            .podcasts
            .collection
            .favorites
            .iter()
            .map(|show| show.feed_url.clone())
            .collect();
        Task::batch(
            feeds
                .into_iter()
                .map(|feed_url| self.refresh_feed(feed_url)),
        )
    }

    fn start_key_check(&mut self, save: bool) -> Task<Message> {
        let p = &mut self.podcasts;
        p.key_generation += 1;
        let generation = p.key_generation;
        p.key_input = p.key_input.trim().to_owned();
        p.secret_input = p.secret_input.trim().to_owned();
        let Some((key, secret)) = podcast::credentials(&p.key_input, &p.secret_input) else {
            p.key_status = KeyStatus::Missing;
            if save {
                self.status = "Enter both the API key and secret.".into();
            }
            return Task::none();
        };
        p.key_status = KeyStatus::Checking;
        Task::perform(podcast::check_key(key, secret), move |status| {
            Message::Podcast(PodcastMessage::KeyChecked {
                generation,
                save,
                status,
            })
        })
    }

    fn load_older(&mut self, feed_url: String) -> Task<Message> {
        if !self.podcasts.is_favorite(&feed_url) {
            self.status = "Favorite the show to load older episodes.".to_string();
            return Task::none();
        }
        let Some((key, secret)) =
            podcast::credentials(&self.podcasts.saved_key, &self.podcasts.saved_secret)
        else {
            self.open_settings(super::SettingsTab::PodcastIndex);
            self.status = "Add a Podcast Index API key to load older episodes.".to_string();
            return Task::none();
        };
        self.status = "Loading older episodes...".to_string();
        let generation = self.podcasts.key_generation;
        Task::perform(
            podcast::older_episodes(feed_url.clone(), key, secret),
            move |result| {
                Message::Podcast(PodcastMessage::OlderLoaded {
                    generation,
                    feed_url,
                    result,
                })
            },
        )
    }

    fn store_older(
        &mut self,
        generation: u64,
        feed_url: String,
        result: Result<Vec<Episode>, String>,
    ) -> Task<Message> {
        let episodes = match result {
            Ok(episodes) => episodes,
            Err(error) => {
                if self.podcasts.key_generation == generation && error.contains("rejected") {
                    self.podcasts.key_status = KeyStatus::Rejected;
                }
                self.status = error;
                return Task::none();
            }
        };
        let Some(show) = self.podcasts.favorite_mut(&feed_url) else {
            self.status = "That show is no longer a favorite.".to_string();
            return Task::none();
        };
        let before = show.episodes.len();
        show.episodes = podcast::merge_episodes(&show.episodes, &episodes);
        let added = show.episodes.len().saturating_sub(before);
        self.podcasts.older_loaded.insert(feed_url);
        if self.remember_collection() {
            self.status = if added == 0 {
                "Podcast Index has no older episodes for this show.".to_string()
            } else {
                format!("Added {added} older episodes")
            };
        }
        Task::none()
    }

    fn search_shows(&mut self) -> Task<Message> {
        let Some((key, secret)) =
            podcast::credentials(&self.podcasts.saved_key, &self.podcasts.saved_secret)
        else {
            self.open_settings(super::SettingsTab::PodcastIndex);
            self.status = "Add a Podcast Index API key to search.".to_string();
            return Task::none();
        };
        let query = self.podcasts.query.clone();
        self.status = format!("Searching for \"{query}\"...").to_string();
        let generation = self.podcasts.key_generation;
        Task::perform(podcast::search(query, key, secret), move |result| {
            Message::Podcast(PodcastMessage::SearchFinished(generation, result))
        })
    }

    pub(super) fn play_episode(
        &mut self,
        feed_url: &str,
        guid: &str,
        play_next: bool,
        from_start: bool,
    ) -> Task<Message> {
        let Some(track) = episode_track(&self.podcasts, feed_url, guid) else {
            self.status = "That episode is no longer in the list.".to_string();
            return Task::none();
        };
        if from_start {
            if let Some(url) = &track.stream_url {
                self.podcasts.listening.positions.remove(url);
                self.podcasts.listening.played.remove(url);
            }
            self.flush_listening();
        }
        let streamed = !track.is_persistable();
        if play_next {
            if let Some(index) = queue_index(&self.queue, &track) {
                self.play_next_row(index);
                return Task::none();
            }
            let was_empty = self.queue.is_empty();
            self.queue.insert_next(track);
            if was_empty {
                return self.start_current();
            }
            self.status = if streamed {
                "Will play next. Streamed episodes are skipped when the queue is saved.".to_string()
            } else {
                "Will play next.".to_string()
            };
            self.persist();
            return Task::none();
        }
        if self.same_as_current(&track) && self.saved.playback.is_none() {
            if track.plays_from_file()
                && !self.audio.snapshot().active
                && let Some(current) = self.queue.current_mut()
            {
                *current = track;
            }
            return self.replay_current(from_start);
        }
        if let Some(index) = queue_index(&self.queue, &track) {
            let _ = self.queue.select_display(index);
            if track.plays_from_file()
                && let Some(current) = self.queue.current_mut()
            {
                *current = track;
            }
            return if from_start {
                self.start_from_beginning()
            } else {
                self.start_current()
            };
        }
        let index = self.queue.len();
        self.queue.push_many(vec![track]);
        let _ = self.queue.select_display(index);
        if streamed {
            self.status = "Streaming. Download the episode to keep it in a playlist.".to_string();
        }
        if from_start {
            self.start_from_beginning()
        } else {
            self.start_current()
        }
    }

    fn replay_current(&mut self, from_start: bool) -> Task<Message> {
        let snapshot = self.audio.snapshot();
        if from_start {
            self.position = Duration::ZERO;
            self.resume_hold = Some(Duration::ZERO);
            self.resume_hold_since = std::time::Instant::now();
            self.audio.seek(Duration::ZERO);
            if snapshot.paused && snapshot.active {
                self.audio.resume();
            } else if !snapshot.active || snapshot.empty {
                return self.start_from_beginning();
            }
            self.status = "Playing from the start.".to_string();
            return Task::none();
        }
        if snapshot.active && !snapshot.empty {
            if snapshot.paused || snapshot.loading {
                if snapshot.paused {
                    self.audio.resume();
                }
                return Task::none();
            }
            return Task::none();
        }
        self.start_current()
    }

    fn start_download(&mut self, feed_url: &str, guid: &str) -> Task<Message> {
        if !self.podcasts.is_favorite(feed_url) {
            self.status = "Favorite the show before downloading.".to_string();
            return Task::none();
        }
        let Some(show) = self
            .podcasts
            .collection
            .favorites
            .iter()
            .find(|show| show.feed_url == feed_url)
        else {
            return Task::none();
        };
        let Some(episode) = show.episodes.iter().find(|episode| episode.guid == guid) else {
            return Task::none();
        };
        if episode.is_downloaded() {
            self.status = "That episode is already downloaded.".to_string();
            return Task::none();
        }
        let key = crate::podcast::PodcastState::progress_key(feed_url, guid);
        if self.podcasts.progress.contains_key(&key) {
            return Task::none();
        }
        let destination = podcast::episode_path(&show.title, episode);
        let episode = episode.clone();
        self.podcasts.progress.insert(key, 0.0);
        self.status = format!("Downloading \"{}\"...", episode.title);
        podcast::download_task(feed_url.to_string(), episode, destination)
    }

    fn finish_download(
        &mut self,
        feed_url: String,
        guid: String,
        result: Result<PathBuf, String>,
    ) -> Task<Message> {
        let key = crate::podcast::PodcastState::progress_key(&feed_url, &guid);
        self.podcasts.progress.remove(&key);
        match result {
            Ok(path) => {
                let episode_key = EpisodeKey::new(&feed_url, &guid);
                let saved_key =
                    self.podcasts
                        .find_episode(&episode_key)
                        .and_then(|(_, episode)| {
                            self.podcasts
                                .collection
                                .items
                                .matching_episode(&feed_url, episode)
                                .map(podcast::EpisodeSource::key)
                        });
                let show = if self.podcasts.is_favorite(&feed_url) {
                    self.podcasts.favorite_mut(&feed_url)
                } else {
                    self.podcasts.previews.get_mut(&feed_url)
                };
                if let Some(show) = show
                    && let Some(episode) = show
                        .episodes
                        .iter_mut()
                        .find(|episode| episode.guid == guid)
                {
                    episode.local_path = Some(path.clone());
                }
                if let Some(source) = self
                    .podcasts
                    .collection
                    .items
                    .episodes
                    .iter_mut()
                    .find(|source| saved_key.as_ref() == Some(&source.key()))
                {
                    source.episode.local_path = Some(path);
                }
                if self.remember_collection() {
                    self.status = "Download finished.".to_string();
                }
            }
            Err(error) => self.status = error,
        }
        Task::none()
    }

    fn remove_download(&mut self, feed_url: &str, guid: &str) {
        let key = EpisodeKey::new(feed_url, guid);
        let Some((_, source)) = self.podcasts.episode_for_playback(&key) else {
            return;
        };
        if let Some(path) = source.local_path.as_ref()
            && let Err(error) = podcast::remove_download(path)
        {
            self.status = format!("Could not remove the download: {error}");
            return;
        }
        if let Some(show) = self.podcasts.favorite_mut(feed_url)
            && let Some(episode) = show
                .episodes
                .iter_mut()
                .find(|episode| episode.guid == guid)
        {
            episode.local_path = None;
        }
        for saved in self
            .podcasts
            .collection
            .items
            .episodes
            .iter_mut()
            .filter(|saved| {
                saved.feed_url == feed_url
                    && (saved.episode.audio_url == source.audio_url || saved.episode.guid == guid)
            })
        {
            saved.episode.local_path = None;
        }
        if self.remember_collection() {
            self.status = "Removed the download.".to_string();
        }
    }

    // --------------------------------------------------------
    // Method: learn_playback_duration
    // Purpose: Some feeds omit itunes:duration. Once the decoder
    //          reports a length, the seek bar and the episode list
    //          can use it. A length we already have is not replaced.
    // --------------------------------------------------------
    pub(crate) fn learn_playback_duration(&mut self, learned: Option<Duration>) {
        let Some(track) = self.queue.current() else {
            return;
        };
        let Some(secs) = podcast::apply_learned_duration(track.duration.as_secs(), learned) else {
            return;
        };
        let url = track.stream_url.clone();
        if let Some(track) = self.queue.current_mut() {
            track.duration = Duration::from_secs(secs);
        }
        self.resume_duration = Duration::from_secs(secs);
        let Some(url) = url else {
            return;
        };
        let mut saved =
            podcast::store_learned_duration(&mut self.podcasts.collection.favorites, &url, learned);
        for source in self
            .podcasts
            .collection
            .items
            .episodes
            .iter_mut()
            .filter(|source| source.episode.audio_url == url && source.episode.duration_secs == 0)
        {
            source.episode.duration_secs = secs;
            saved = true;
        }
        for preview in self.podcasts.previews.values_mut() {
            let _ = podcast::store_learned_duration(std::slice::from_mut(preview), &url, learned);
        }
        if saved {
            self.remember_collection();
        }
    }

    pub(crate) fn commit_collection(&mut self, collection: podcast::Collection) -> bool {
        if let Some(error) = &self.podcasts.collection_error {
            self.status = error.clone();
            return false;
        }
        if let Err(error) = collection.save() {
            self.status = format!("Could not save the podcast collection: {error}");
            return false;
        }
        self.podcasts.collection = collection;
        true
    }

    fn remember_collection(&mut self) -> bool {
        if let Some(error) = &self.podcasts.collection_error {
            self.status = error.clone();
            return false;
        }
        match self.podcasts.collection.save() {
            Ok(()) => true,
            Err(error) => {
                self.status = format!("Could not save the podcast collection: {error}");
                false
            }
        }
    }

    fn same_as_current(&self, track: &Track) -> bool {
        self.queue
            .current()
            .is_some_and(|current| same_track(current, track))
    }
}

fn episode_track(
    podcasts: &crate::podcast::PodcastState,
    feed_url: &str,
    guid: &str,
) -> Option<Track> {
    let key = EpisodeKey::new(feed_url, guid);
    let (show, episode) = podcasts.episode_for_playback(&key)?;
    let mut track = track_for(show, &episode);
    track.podcast_episode = Some(key);
    Some(track)
}

fn queue_index(queue: &crate::queue::Queue, track: &Track) -> Option<usize> {
    queue
        .tracks()
        .iter()
        .position(|queued| same_track(queued, track))
}

fn same_track(queued: &Track, track: &Track) -> bool {
    match (&queued.stream_url, &track.stream_url) {
        (Some(left), Some(right)) if left == right => {
            match (&queued.podcast_episode, &track.podcast_episode) {
                (Some(left), Some(right)) => left.feed_url == right.feed_url,
                _ => true,
            }
        }
        _ => !track.path.as_os_str().is_empty() && queued.path == track.path,
    }
}

fn track_for(show: &Show, episode: &Episode) -> Track {
    if let Some(path) = &episode.local_path
        && path.is_file()
    {
        let mut track = Track::load(path);
        track.title = episode.title.clone();
        if track.artist.is_empty() {
            track.artist = show.title.clone();
        }
        track.stream_url = Some(episode.audio_url.clone());
        if track.duration == Duration::ZERO {
            track.duration = episode.duration();
        }
        return track;
    }
    Track::from_stream(
        &episode.title,
        &show.title,
        &episode.audio_url,
        episode.duration(),
    )
}

#[cfg(test)]
#[test]
fn failed_or_stale_verification_cannot_replace_saved_credentials() {
    crate::config::with_test_data(|_| {
        let mut state = State::from_settings(&crate::settings::Settings::default());
        state.podcasts.saved_key = "old".into();
        state.podcasts.saved_secret = "old-secret".into();
        let _ = state.podcast(PodcastMessage::KeyChanged("new".into()));
        let _ = state.podcast(PodcastMessage::SecretChanged("new-secret".into()));
        let generation = state.podcasts.key_generation;
        let _ = state.podcast(PodcastMessage::KeyChecked {
            generation,
            save: true,
            status: KeyStatus::Rejected,
        });
        assert_eq!(state.podcasts.key_status, KeyStatus::Rejected);
        assert_eq!(state.podcasts.saved_key, "old");
        assert_eq!(state.podcasts.saved_secret, "old-secret");
        let _ = state.podcast(PodcastMessage::KeyChanged("edited".into()));
        let _ = state.podcast(PodcastMessage::KeyChecked {
            generation,
            save: true,
            status: KeyStatus::Valid,
        });
        assert_eq!(state.podcasts.key_status, KeyStatus::Missing);
        assert_eq!(state.podcasts.saved_key, "old");
        let _ = state.podcast(PodcastMessage::ForgetKeys);
        let _ = state.podcast(PodcastMessage::KeyChecked {
            generation,
            save: true,
            status: KeyStatus::Valid,
        });
        assert!(state.podcasts.saved_key.is_empty() && state.podcasts.saved_secret.is_empty());
    });
}

#[cfg(test)]
#[test]
fn show_description_responds_to_pane_width_and_toggle_clicks() {
    crate::config::with_test_data(|_| {
        let mut state = State::from_settings(&crate::settings::Settings::default());
        crate::ui::podcast_detail_qa(&mut state, super::update);
    });
}
