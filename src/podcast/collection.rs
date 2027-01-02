mod favorites_transfer;
mod transfer;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config;

use super::{Episode, FavoriteItem, Show, load_favorites, load_groups, reconcile, same_episode};

pub use favorites_transfer::{FavoritesImportCounts, FavoritesTransfer};
pub use transfer::{MergeCounts, Transfer};

const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EpisodeKey {
    pub feed_url: String,
    pub guid: String,
}

impl EpisodeKey {
    pub fn new(feed_url: &str, guid: &str) -> Self {
        Self {
            feed_url: feed_url.to_string(),
            guid: guid.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Item {
    Show(String),
    Episode(EpisodeKey),
    Clip(Uuid),
    Note(Uuid),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeSource {
    pub feed_url: String,
    #[serde(flatten)]
    pub episode: Episode,
}

impl EpisodeSource {
    pub fn key(&self) -> EpisodeKey {
        EpisodeKey::new(&self.feed_url, &self.episode.guid)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipRange {
    pub start_ms: u64,
    pub end_ms: u64,
}

impl ClipRange {
    pub fn is_valid(self) -> bool {
        self.end_ms > self.start_ms
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clip {
    pub id: Uuid,
    pub episode: EpisodeKey,
    pub title: String,
    pub range: ClipRange,
    pub modified_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum NoteTarget {
    Episode(EpisodeKey),
    Clip(Uuid),
}

impl NoteTarget {
    pub fn item(&self) -> Item {
        match self {
            Self::Episode(key) => Item::Episode(key.clone()),
            Self::Clip(id) => Item::Clip(*id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: Uuid,
    pub target: NoteTarget,
    pub text: String,
    pub modified_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedList {
    pub id: Uuid,
    pub name: String,
    pub members: Vec<Item>,
    pub modified_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Resources {
    pub shows: Vec<Show>,
    pub episodes: Vec<EpisodeSource>,
    pub clips: Vec<Clip>,
    pub notes: Vec<Note>,
    pub lists: Vec<SavedList>,
}

impl Resources {
    pub fn show(&self, feed_url: &str) -> Option<&Show> {
        self.shows.iter().find(|show| show.feed_url == feed_url)
    }

    pub fn episode(&self, key: &EpisodeKey) -> Option<&EpisodeSource> {
        self.episodes
            .iter()
            .find(|source| source.feed_url == key.feed_url && source.episode.guid == key.guid)
    }

    pub fn matching_episode(&self, feed_url: &str, episode: &Episode) -> Option<&EpisodeSource> {
        self.matching_episode_index(feed_url, episode)
            .map(|index| &self.episodes[index])
    }

    fn matching_episode_index(&self, feed_url: &str, episode: &Episode) -> Option<usize> {
        let mut candidates = self
            .episodes
            .iter()
            .enumerate()
            .filter(|(_, source)| source.feed_url == feed_url);
        candidates
            .clone()
            .find(|(_, source)| source.episode.guid == episode.guid)
            .or_else(|| candidates.find(|(_, source)| same_episode(&source.episode, episode)))
            .map(|(index, _)| index)
    }

    pub fn clip(&self, id: Uuid) -> Option<&Clip> {
        self.clips.iter().find(|clip| clip.id == id)
    }

    pub fn note(&self, id: Uuid) -> Option<&Note> {
        self.notes.iter().find(|note| note.id == id)
    }

    pub fn list(&self, id: Uuid) -> Option<&SavedList> {
        self.lists.iter().find(|list| list.id == id)
    }

    pub fn contains(&self, item: &Item) -> bool {
        match item {
            Item::Show(feed) => self.show(feed).is_some(),
            Item::Episode(key) => self.episode(key).is_some(),
            Item::Clip(id) => self.clip(*id).is_some(),
            Item::Note(id) => self.note(*id).is_some(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    version: u32,
    pub favorites: Vec<Show>,
    pub groups: Vec<FavoriteItem>,
    pub episode_favorites: Vec<EpisodeKey>,
    pub items: Resources,
    #[serde(default)]
    pub(crate) imported_items: Vec<Item>,
    // Saved with the edit that removed the item. Never infer deletion from
    // a pruned cache, an incomplete import, or a missing row on the server.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) sync_removals: BTreeMap<String, BTreeSet<String>>,
}

impl Default for Collection {
    fn default() -> Self {
        Self {
            version: VERSION,
            favorites: Vec::new(),
            groups: Vec::new(),
            episode_favorites: Vec::new(),
            items: Resources::default(),
            imported_items: Vec::new(),
            sync_removals: BTreeMap::new(),
        }
    }
}

impl Collection {
    pub fn load() -> (Self, Option<String>) {
        let path = config::collection_path();
        match Self::read(&path) {
            Ok(collection) => (collection, None),
            Err(error) => {
                let favorites = load_favorites();
                let groups = reconcile(load_groups(), &favorites);
                let collection = Self {
                    favorites,
                    groups,
                    ..Self::default()
                };
                let error = (error.kind() != io::ErrorKind::NotFound)
                    .then(|| format!("Could not open the saved podcast collection: {error}"));
                (collection, error)
            }
        }
    }

    fn read(path: &Path) -> io::Result<Self> {
        let mut collection: Self = read_json(path)?;
        if collection.version != VERSION {
            return Err(invalid("Unsupported podcast collection version."));
        }
        collection.groups = reconcile(collection.groups, &collection.favorites);
        let episodes = collection
            .favorites
            .iter_mut()
            .flat_map(|show| &mut show.episodes)
            .chain(
                collection
                    .items
                    .episodes
                    .iter_mut()
                    .map(|source| &mut source.episode),
            );
        for episode in episodes {
            if !episode.is_downloaded() {
                episode.local_path = None;
            }
        }
        Ok(collection)
    }

    pub fn save(&self) -> io::Result<()> {
        write_json(&config::collection_path(), self)
    }

    pub fn show(&self, feed_url: &str) -> Option<&Show> {
        self.favorites
            .iter()
            .find(|show| show.feed_url == feed_url)
            .or_else(|| self.items.show(feed_url))
    }

    pub fn remember_show(&mut self, show: &Show) {
        let summary = show.summary();
        if let Some(existing) = self
            .items
            .shows
            .iter_mut()
            .find(|item| item.feed_url == show.feed_url)
        {
            *existing = summary;
        } else {
            self.items.shows.push(summary);
        }
    }

    pub fn remember_episode(&mut self, show: &Show, episode: Episode) -> EpisodeKey {
        self.remember_show(show);
        if let Some(index) = self.items.matching_episode_index(&show.feed_url, &episode) {
            let existing = &mut self.items.episodes[index];
            existing.episode = updated_source(episode, &existing.episode);
            return existing.key();
        }

        let source = EpisodeSource {
            feed_url: show.feed_url.clone(),
            episode,
        };
        let key = source.key();
        self.items.episodes.push(source);
        key
    }

    pub fn update_saved_sources(&mut self, show: &Show) -> bool {
        let mut changed = false;
        if let Some(existing) = self
            .items
            .shows
            .iter_mut()
            .find(|saved| saved.feed_url == show.feed_url)
        {
            let summary = show.summary();
            if *existing != summary {
                *existing = summary;
                changed = true;
            }
        }
        for saved in self
            .items
            .episodes
            .iter_mut()
            .filter(|saved| saved.feed_url == show.feed_url)
        {
            if let Some(episode) = show
                .episodes
                .iter()
                .find(|episode| episode.guid == saved.episode.guid)
                .or_else(|| {
                    show.episodes
                        .iter()
                        .find(|episode| same_episode(episode, &saved.episode))
                })
            {
                let episode = updated_source(episode.clone(), &saved.episode);
                if saved.episode != episode {
                    saved.episode = episode;
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn favorite_episode(&self, feed_url: &str, episode: &Episode) -> bool {
        self.items
            .matching_episode(feed_url, episode)
            .is_some_and(|source| self.episode_favorites.contains(&source.key()))
    }

    pub fn all_items(&self) -> Vec<Item> {
        let mut items = self.favorite_show_items();
        items.extend(self.episode_favorites.iter().cloned().map(Item::Episode));
        items.extend(self.items.clips.iter().map(|clip| Item::Clip(clip.id)));
        items.extend(self.items.notes.iter().map(|note| Item::Note(note.id)));
        for member in self
            .items
            .lists
            .iter()
            .flat_map(|list| &list.members)
            .chain(&self.imported_items)
        {
            push_unique(&mut items, member.clone());
        }
        items
    }

    pub fn favorite_show_items(&self) -> Vec<Item> {
        let mut items = Vec::new();
        for entry in &self.groups {
            match entry {
                FavoriteItem::Show(feed) => items.push(Item::Show(feed.clone())),
                FavoriteItem::Group { shows, .. } => {
                    items.extend(shows.iter().cloned().map(Item::Show))
                }
            }
        }
        items
    }

    pub fn prune_sources(&mut self) {
        let members = self
            .items
            .lists
            .iter()
            .flat_map(|list| &list.members)
            .chain(&self.imported_items);
        let episode_keys: std::collections::HashSet<_> = self
            .episode_favorites
            .iter()
            .chain(self.items.clips.iter().map(|clip| &clip.episode))
            .chain(
                self.items
                    .notes
                    .iter()
                    .filter_map(|note| match &note.target {
                        NoteTarget::Episode(key) => Some(key),
                        NoteTarget::Clip(_) => None,
                    }),
            )
            .chain(members.clone().filter_map(|item| match item {
                Item::Episode(key) => Some(key),
                _ => None,
            }))
            .cloned()
            .collect();
        self.items
            .episodes
            .retain(|source| episode_keys.contains(&source.key()));
        self.items.shows.retain(|show| {
            episode_keys.iter().any(|key| key.feed_url == show.feed_url)
                || members
                    .clone()
                    .any(|item| matches!(item, Item::Show(feed) if feed == &show.feed_url))
        });
    }
}

fn updated_source(mut fresh: Episode, saved: &Episode) -> Episode {
    fresh.guid = saved.guid.clone();
    if fresh.local_path.is_none() && saved.is_downloaded() {
        fresh.local_path = saved.local_path.clone();
    }
    fresh.published_secs = fresh.published_secs.or(saved.published_secs);
    if fresh.duration_secs == 0 {
        fresh.duration_secs = saved.duration_secs;
    }
    fresh
}

pub fn modified_after(previous: u64) -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (now.as_millis() as u64).max(previous.saturating_add(1))
}

pub(super) fn push_unique<T: PartialEq>(items: &mut Vec<T>, item: T) -> bool {
    if items.contains(&item) {
        return false;
    }
    items.push(item);
    true
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
    let reader = BufReader::new(File::open(path)?);
    serde_json::from_reader(reader).map_err(io::Error::other)
}

fn write_json(path: &Path, data: &impl Serialize) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let mut writer = io::BufWriter::new(temp.as_file_mut());
    serde_json::to_writer_pretty(&mut writer, data).map_err(io::Error::other)?;
    use io::Write;
    writeln!(writer)?;
    writer.flush()?;
    drop(writer);
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_legacy_favorites_and_group_order_into_the_collection() {
        config::with_test_data(|directory| {
            let feed = "https://example.com/feed.xml";
            let path = directory.join("download.mp3");
            fs::write(&path, b"downloaded audio").unwrap();
            let old = serde_json::json!([{
                "feed_url": feed, "title": "My old favorite", "author": "Host",
                "image_url": null,
                "episodes": [{
                    "guid": "old-episode", "title": "Old episode", "audio_url": "https://example.com/old.mp3",
                    "duration_secs": 88, "local_path": path
                }]
            }]);
            let legacy_path = config::favorites_path();
            write_json(&legacy_path, &old).unwrap();
            let groups = vec![FavoriteItem::Group {
                id: None,
                name: "News".to_string(),
                collapsed: true,
                shows: vec![feed.to_string()],
            }];
            write_json(&config::favorite_groups_path(), &groups).unwrap();

            let (collection, error) = Collection::load();
            assert!(error.is_none());
            assert_eq!(collection.groups, groups);
            assert!(collection.favorites[0].episodes[0].is_downloaded());
            collection.save().unwrap();
            assert_eq!(read_json::<serde_json::Value>(&legacy_path).unwrap(), old);
            let reloaded = Collection::read(&config::collection_path()).unwrap();
            assert_eq!(reloaded.groups, collection.groups);
            assert_eq!(reloaded.favorites, collection.favorites);
        });
    }
}
