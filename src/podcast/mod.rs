// ------------------------------------------------------------
// Module: podcast
// Purpose: Favorite shows, episode lists, and Podcast Index search.
// ------------------------------------------------------------

mod collection;
mod download;
mod feed;
mod filter;
mod groups;
pub(crate) mod layout;
mod positions;
mod search;
mod signup;
mod store;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use iced::widget::pane_grid;
use serde::{Deserialize, Serialize};

pub use collection::{
    Clip, ClipRange, Collection, EpisodeKey, EpisodeSource, FavoritesImportCounts,
    FavoritesTransfer, Item, MergeCounts, Note, NoteTarget, SavedList, Transfer, modified_after,
};
pub use download::{download_task, episode_path, remove_download};
pub use feed::{fetch_artwork, fetch_show};
pub use filter::{match_score, query_words};
pub use groups::{
    DragGesture, DragItem, DropBand, DropSlot, DropTarget, FavoriteItem, GroupChange,
    container_index, drop_is_noop, drop_zone, forget_show, group_index_of, group_with, load_groups,
    move_group, move_group_by, move_show, reconcile, remove_from_group, rename_group,
    toggle_collapsed, ungroup,
};
pub use layout::{PaneTabs, PodcastPane, default_panes, load_panes, save_panes};
pub use positions::{
    ListenState, Listening, listen_state, load_listening, mark_played, note_listen, resume_point,
    save_listening,
};
pub use search::{check_key, credentials, older_episodes, search, using_environment};
pub use signup::{SignupPlace, open_signup};
use store::load_favorites;

// ------------------------------------------------------------
// Struct: Episode
// Purpose: One episode cached with its show. `local_path` is set
//          after a finished download.
// ------------------------------------------------------------
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Episode {
    pub guid: String,
    pub title: String,
    pub audio_url: String,
    pub duration_secs: u64,
    /// Unix seconds from the feed's pubDate. Missing on older caches.
    #[serde(default)]
    pub published_secs: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<PathBuf>,
}

// ------------------------------------------------------------
// Enum: KeyStatus
// Purpose: Whether the Podcast Index key is saved and accepted.
// ------------------------------------------------------------
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyStatus {
    Missing,
    Unchecked,
    Checking,
    Valid,
    Rejected,
    Unreachable(String),
}

impl Episode {
    pub fn duration(&self) -> Duration {
        Duration::from_secs(self.duration_secs)
    }

    pub fn is_downloaded(&self) -> bool {
        self.local_path.as_ref().is_some_and(|path| path.is_file())
    }
}

// ------------------------------------------------------------
// Struct: Show
// Purpose: A favorite or a search hit. Search hits have no episodes
//          until the RSS feed is read.
// ------------------------------------------------------------
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Show {
    pub feed_url: String,
    pub title: String,
    pub author: String,
    pub image_url: Option<String>,
    /// Plain-text summary from the feed or the directory. Empty on old caches.
    #[serde(default)]
    pub description: String,
    pub episodes: Vec<Episode>,
}

impl Show {
    fn summary(&self) -> Self {
        Self {
            feed_url: self.feed_url.clone(),
            title: self.title.clone(),
            author: self.author.clone(),
            image_url: self.image_url.clone(),
            description: self.description.clone(),
            episodes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum FeedRefresh {
    Pending,
    Failed(String),
}

// ------------------------------------------------------------
// Struct: PodcastState
// Purpose: Everything the Podcasts tab draws and edits.
// ------------------------------------------------------------
#[derive(Debug, Clone)]
pub struct PodcastState {
    pub collection: Collection,
    pub collection_error: Option<String>,
    pub query: String,
    pub results: Vec<Show>,
    pub selected: Option<String>,
    pub previews: HashMap<String, Show>,
    pub refreshes: HashMap<String, FeedRefresh>,
    pub key_input: String,
    pub secret_input: String,
    pub saved_key: String,
    pub saved_secret: String,
    pub key_status: KeyStatus,
    pub key_generation: u64,
    pub credential_warning: Option<crate::settings::credentials::Warning>,
    pub older_loaded: HashSet<String>,
    /// Download fraction, keyed by feed URL and episode guid.
    pub progress: HashMap<String, f32>,
    pub listening: Listening,
    pub panes: pane_grid::State<PaneTabs>,
    pub artwork_pending: HashSet<String>,
    pub drag: Option<DragGesture>,
    pub drop_target: Option<DropTarget>,
    pub episode_filter: String,
    pub rename_group: Option<usize>,
    pub group_rename_text: String,
    pub selected_episode: Option<(String, String)>,
    /// The detail pane can hide the show summary and keep the episode list.
    pub episodes_only: bool,
    pub description_expanded: bool,
    /// Skip writing the playhead until the track changes. Set when the
    /// listener marks the current episode played or unplayed by hand.
    pub resume_skip_sync: bool,
    /// This launch has already started the favorite refresh.
    pub startup_refresh_started: bool,
}

impl PodcastState {
    pub fn load(key: &str, secret: &str) -> Self {
        let (collection, collection_error) = Collection::load();
        let selected = collection
            .favorites
            .first()
            .map(|show| show.feed_url.clone());
        let stored_key = key.trim().to_string();
        let stored_secret = secret.trim().to_string();
        let key_status = if credentials(&stored_key, &stored_secret).is_some() {
            KeyStatus::Unchecked
        } else {
            KeyStatus::Missing
        };
        Self {
            collection,
            collection_error,
            query: String::new(),
            results: Vec::new(),
            selected,
            previews: HashMap::new(),
            refreshes: HashMap::new(),
            key_input: stored_key.clone(),
            secret_input: stored_secret.clone(),
            saved_key: stored_key,
            saved_secret: stored_secret,
            key_status,
            key_generation: 0,
            credential_warning: None,
            older_loaded: HashSet::new(),
            progress: HashMap::new(),
            listening: load_listening(),
            panes: load_panes(),
            artwork_pending: HashSet::new(),
            drag: None,
            drop_target: None,
            episode_filter: String::new(),
            rename_group: None,
            group_rename_text: String::new(),
            selected_episode: None,
            episodes_only: false,
            description_expanded: false,
            resume_skip_sync: false,
            startup_refresh_started: false,
        }
    }

    pub fn selected_show(&self) -> Option<&Show> {
        let feed = self.selected.as_deref()?;
        self.find_show(feed)
    }

    // --------------------------------------------------------
    // Method: find_show
    // Purpose: A favorite wins over the search preview when both
    //          exist for the same feed.
    // --------------------------------------------------------
    pub fn find_show(&self, feed_url: &str) -> Option<&Show> {
        self.collection
            .favorites
            .iter()
            .find(|show| show.feed_url == feed_url)
            .or_else(|| self.previews.get(feed_url))
            .or_else(|| self.collection.items.show(feed_url))
            .or_else(|| self.results.iter().find(|show| show.feed_url == feed_url))
    }

    pub fn is_favorite(&self, feed_url: &str) -> bool {
        self.collection
            .favorites
            .iter()
            .any(|show| show.feed_url == feed_url)
    }

    pub fn favorite_mut(&mut self, feed_url: &str) -> Option<&mut Show> {
        self.collection
            .favorites
            .iter_mut()
            .find(|show| show.feed_url == feed_url)
    }

    pub fn find_episode(&self, key: &EpisodeKey) -> Option<(&Show, &Episode)> {
        let show = self.find_show(&key.feed_url)?;
        let saved = self
            .collection
            .items
            .episode(key)
            .map(|source| &source.episode);
        let found = show
            .episodes
            .iter()
            .find(|episode| episode.guid == key.guid)
            .or_else(|| {
                saved.and_then(|saved| {
                    show.episodes
                        .iter()
                        .find(|episode| same_episode(episode, saved))
                })
            })
            .or(saved)?;
        Some((show, found))
    }

    pub fn episode_for_playback(&self, key: &EpisodeKey) -> Option<(&Show, Episode)> {
        let (show, episode) = self.find_episode(key)?;
        let mut episode = episode.clone();
        if !episode.is_downloaded()
            && let Some(saved) = self
                .collection
                .items
                .matching_episode(&key.feed_url, &episode)
            && saved.episode.is_downloaded()
        {
            episode.local_path = saved.episode.local_path.clone();
        }
        Some((show, episode))
    }

    pub fn identify_download(&self, path: &std::path::Path) -> Option<(EpisodeKey, &Episode)> {
        self.collection
            .favorites
            .iter()
            .chain(self.previews.values())
            .find_map(|show| {
                show.episodes
                    .iter()
                    .find(|episode| episode.local_path.as_deref() == Some(path))
                    .map(|episode| (EpisodeKey::new(&show.feed_url, &episode.guid), episode))
            })
            .or_else(|| {
                self.collection
                    .items
                    .episodes
                    .iter()
                    .find(|source| source.episode.local_path.as_deref() == Some(path))
                    .map(|source| (source.key(), &source.episode))
            })
    }

    pub fn begin_refresh(&mut self, feed_url: &str) -> bool {
        if matches!(self.refreshes.get(feed_url), Some(FeedRefresh::Pending)) {
            return false;
        }
        self.refreshes
            .insert(feed_url.to_string(), FeedRefresh::Pending);
        true
    }

    /// Returns whether the refresh changed the persistent collection.
    pub fn finish_refresh(&mut self, feed_url: String, result: Result<Show, String>) -> bool {
        if !matches!(self.refreshes.remove(&feed_url), Some(FeedRefresh::Pending)) {
            return false;
        }
        let mut fresh = match result {
            Ok(show) => show,
            Err(error) => {
                self.refreshes.insert(feed_url, FeedRefresh::Failed(error));
                return false;
            }
        };
        if let Some(previous) = self.find_show(&feed_url) {
            // Keep the identity used by open menus, pending downloads, and
            // episode bookmarks when a publisher changes a GUID.
            let by_audio: HashMap<_, _> = previous
                .episodes
                .iter()
                .map(|episode| (episode.audio_url.as_str(), episode.guid.as_str()))
                .collect();
            let prior_guids: HashSet<_> = previous
                .episodes
                .iter()
                .map(|episode| episode.guid.as_str())
                .collect();
            for episode in &mut fresh.episodes {
                if !prior_guids.contains(episode.guid.as_str())
                    && let Some(&guid) = by_audio.get(episode.audio_url.as_str())
                {
                    episode.guid = guid.to_string();
                }
            }
            fresh.episodes = merge_episodes(&fresh.episodes, &previous.episodes);
            if fresh.description.is_empty() {
                fresh.description = previous.description.clone();
            }
            if fresh.image_url.is_none() {
                fresh.image_url = previous.image_url.clone();
            }
        }
        let saved = self.collection.update_saved_sources(&fresh);
        if let Some(slot) = self.favorite_mut(&feed_url) {
            if *slot == fresh {
                return saved;
            }
            *slot = fresh;
            true
        } else {
            self.previews.insert(feed_url, fresh);
            saved
        }
    }

    pub fn progress_key(feed_url: &str, guid: &str) -> String {
        format!("{feed_url}\n{guid}")
    }
}

// ------------------------------------------------------------
// Function: feed_url
// Purpose: The search box treats an http(s) URL as a feed to
//          preview and anything else as a directory search.
// ------------------------------------------------------------
pub fn feed_url(text: &str) -> Option<String> {
    let text = text.trim();
    let url = reqwest::Url::parse(text).ok()?;
    if matches!(url.scheme(), "http" | "https") {
        Some(text.to_string())
    } else {
        None
    }
}

// ------------------------------------------------------------
// Function: plain_text
// Purpose: Collapses a feed summary to a single readable line.
// ------------------------------------------------------------
pub fn plain_text(value: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for character in value.chars() {
        match character {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(character),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ------------------------------------------------------------
// Function: merge_episodes
// Purpose: Combines a fresh list with episodes already cached.
//          `primary` wins the title. Download paths and dates are
//          kept from whichever side has them. Episodes that only
//          exist in `extra` stay, so a feed refresh does not drop
//          older history. The result is newest first.
// ------------------------------------------------------------
pub fn merge_episodes(primary: &[Episode], extra: &[Episode]) -> Vec<Episode> {
    let mut merged = Vec::<Episode>::with_capacity(primary.len().max(extra.len()));
    let mut by_guid = HashMap::new();
    let mut by_audio = HashMap::new();
    for episode in primary.iter().chain(extra) {
        let found = by_guid
            .get(episode.guid.as_str())
            .or_else(|| by_audio.get(episode.audio_url.as_str()))
            .copied();
        let index = found.unwrap_or(merged.len());
        if let Some(existing) = merged.get_mut(index) {
            if existing.local_path.is_none() {
                existing.local_path = episode.local_path.clone();
            }
            if existing.published_secs.is_none() {
                existing.published_secs = episode.published_secs;
            }
            if existing.duration_secs == 0 {
                existing.duration_secs = episode.duration_secs;
            }
        } else {
            merged.push(episode.clone());
        }
        if !episode.guid.is_empty() {
            by_guid.entry(episode.guid.as_str()).or_insert(index);
        }
        if !episode.audio_url.is_empty() {
            by_audio.entry(episode.audio_url.as_str()).or_insert(index);
        }
    }
    merged.sort_by(|left, right| {
        right
            .published_secs
            .unwrap_or(i64::MIN)
            .cmp(&left.published_secs.unwrap_or(i64::MIN))
    });
    merged
}

// ------------------------------------------------------------
// Function: apply_learned_duration
// Purpose: Fills a missing episode length from the decoder.
//          A length the feed already gave us is left alone.
// ------------------------------------------------------------
pub fn apply_learned_duration(current_secs: u64, learned: Option<Duration>) -> Option<u64> {
    if current_secs > 0 {
        return None;
    }
    let learned = learned?;
    let secs = learned.as_secs();
    (secs > 0).then_some(secs)
}

// ------------------------------------------------------------
// Function: store_learned_duration
// Purpose: Writes a decoder length onto cached episodes that
//          share this audio URL and still have no length.
//          Returns whether a favorite needs saving.
// ------------------------------------------------------------
pub fn store_learned_duration(
    shows: &mut [Show],
    audio_url: &str,
    learned: Option<Duration>,
) -> bool {
    if audio_url.is_empty() {
        return false;
    }
    let mut changed = false;
    for show in shows {
        for episode in &mut show.episodes {
            if episode.audio_url != audio_url {
                continue;
            }
            let Some(secs) = apply_learned_duration(episode.duration_secs, learned) else {
                continue;
            };
            episode.duration_secs = secs;
            changed = true;
        }
    }
    changed
}

fn same_episode(left: &Episode, right: &Episode) -> bool {
    if !left.guid.is_empty() && left.guid == right.guid {
        return true;
    }
    !left.audio_url.is_empty() && left.audio_url == right.audio_url
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;

    fn episode(guid: &str, audio_url: &str, published: Option<i64>) -> Episode {
        Episode {
            guid: guid.to_string(),
            title: guid.to_string(),
            audio_url: audio_url.to_string(),
            duration_secs: 10,
            published_secs: published,
            local_path: None,
        }
    }

    #[test]
    fn merge_keeps_downloads_history_and_sorts_newest_first() {
        let mut current = episode("new", "https://example.com/new.mp3", Some(200));
        current.local_path = Some(PathBuf::from("C:/podcasts/new.mp3"));
        current.published_secs = None;
        let dated = episode("new", "https://example.com/new.mp3", Some(200));
        let older = episode("old", "https://example.com/old.mp3", Some(100));
        let duplicate = episode("old", "https://example.com/old.mp3", Some(100));

        let merged = merge_episodes(&[current], &[dated, older, duplicate]);

        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].guid, "new");
        assert_eq!(merged[0].published_secs, Some(200));
        assert_eq!(
            merged[0].local_path.as_deref(),
            Some(std::path::Path::new("C:/podcasts/new.mp3"))
        );
        assert_eq!(merged[1].guid, "old");
        assert_eq!(merged[1].published_secs, Some(100));
    }

    #[test]
    fn feed_url_accepts_http_and_rejects_a_search_term() {
        assert_eq!(
            feed_url("  https://example.com/feed.xml "),
            Some("https://example.com/feed.xml".to_string())
        );
        assert_eq!(
            feed_url("http://example.com/rss"),
            Some("http://example.com/rss".to_string())
        );
        assert_eq!(feed_url("part of the problem"), None);
        assert_eq!(feed_url("ftp://example.com/feed.xml"), None);
    }

    #[test]
    fn learned_duration_fills_only_a_missing_length() {
        let learned = Some(Duration::from_secs(3723));
        assert_eq!(apply_learned_duration(0, learned), Some(3723));
        assert_eq!(apply_learned_duration(90, learned), None);
        assert_eq!(apply_learned_duration(0, None), None);
        assert_eq!(apply_learned_duration(0, Some(Duration::ZERO)), None);
        assert_eq!(
            apply_learned_duration(0, Some(Duration::from_millis(400))),
            None
        );

        let known = episode("kept", "https://example.com/kept.mp3", None);
        let mut missing = episode("missing", "https://example.com/missing.mp3", None);
        missing.duration_secs = 0;
        let mut shows = vec![Show {
            feed_url: "https://example.com/feed.xml".to_string(),
            title: "Sample".to_string(),
            author: String::new(),
            image_url: None,
            description: String::new(),
            episodes: vec![known.clone(), missing],
        }];
        assert!(store_learned_duration(
            &mut shows,
            "https://example.com/missing.mp3",
            learned
        ));
        assert_eq!(shows[0].episodes[0], known);
        assert_eq!(shows[0].episodes[1].duration_secs, 3723);
        assert!(!store_learned_duration(
            &mut shows,
            "https://example.com/missing.mp3",
            learned
        ));
    }

    #[test]
    fn overlapping_refreshes_keep_the_open_show_and_cached_downloads() {
        config::with_test_data(|directory| {
            let feed_a = "https://example.com/a.xml";
            let feed_b = "https://example.com/b.xml";
            let mut podcasts = PodcastState::load("", "");
            let show = |feed: &str, episodes: Vec<Episode>| Show {
                feed_url: feed.to_string(),
                title: feed.to_string(),
                author: String::new(),
                image_url: None,
                description: String::new(),
                episodes,
            };
            let mut cached = episode("old", "https://example.com/a.mp3", Some(10));
            cached.local_path = Some(directory.join("download.mp3"));
            let newest = episode("new", "https://example.com/new.mp3", Some(20));
            podcasts
                .collection
                .favorites
                .push(show(feed_a, vec![cached.clone()]));
            podcasts.selected = Some(feed_a.to_string());
            assert!(podcasts.begin_refresh(feed_a));
            assert!(!podcasts.begin_refresh(feed_a));
            assert_eq!(podcasts.selected_show().unwrap().episodes, [cached.clone()]);

            podcasts.selected = Some(feed_b.to_string());
            podcasts.episode_filter = "keep this filter".to_string();
            assert!(podcasts.begin_refresh(feed_b));
            assert!(!podcasts.finish_refresh(feed_b.to_string(), Ok(show(feed_b, vec![]))));
            let mut renamed_guid = cached.clone();
            renamed_guid.guid = "publisher-changed-guid".to_string();
            renamed_guid.local_path = None;
            assert!(podcasts.finish_refresh(
                feed_a.to_string(),
                Ok(show(feed_a, vec![renamed_guid, newest.clone()])),
            ));
            assert_eq!(podcasts.selected_show().unwrap().feed_url, feed_b);
            assert_eq!(podcasts.episode_filter, "keep this filter");
            assert_eq!(
                podcasts.find_show(feed_a).unwrap().episodes,
                [newest, cached]
            );
        });
    }

    #[test]
    fn failed_refresh_can_retry_and_does_not_restore_a_removed_favorite() {
        config::with_test_data(|_| {
            let mut podcasts = PodcastState::load("", "");
            let feed = "https://example.com/show.xml";
            let cached = Show {
                feed_url: feed.to_string(),
                title: "Old cache".to_string(),
                author: String::new(),
                image_url: None,
                description: String::new(),
                episodes: vec![episode("old", "https://example.com/old.mp3", Some(10))],
            };
            podcasts.collection.favorites.push(cached.clone());
            podcasts.selected = Some(feed.to_string());
            assert!(podcasts.begin_refresh(feed));
            assert!(!podcasts.finish_refresh(feed.to_string(), Err("Offline".to_string())));
            assert!(
                matches!(podcasts.refreshes.get(feed), Some(FeedRefresh::Failed(error)) if error == "Offline")
            );
            assert_eq!(podcasts.selected_show(), Some(&cached));

            assert!(podcasts.begin_refresh(feed));
            let removed = podcasts.collection.favorites.pop().unwrap();
            podcasts.previews.insert(feed.to_string(), removed);
            let fresh = Show {
                title: "Refreshed preview".to_string(),
                episodes: vec![],
                ..cached.clone()
            };
            assert!(!podcasts.finish_refresh(feed.to_string(), Ok(fresh)));
            assert!(!podcasts.refreshes.contains_key(feed));
            assert!(!podcasts.is_favorite(feed));
            let preview = podcasts.selected_show().unwrap();
            assert_eq!(preview.title, "Refreshed preview");
            assert_eq!(preview.episodes, cached.episodes);
        });
    }
}
