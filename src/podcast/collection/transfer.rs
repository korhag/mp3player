use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    Collection, EpisodeKey, EpisodeSource, Item, NoteTarget, Resources, SavedList, VERSION,
    invalid, push_unique, read_json, write_json,
};
use crate::podcast::{feed_url, merge_episodes, reconcile};

const FORMAT: &str = "soundkeep-podcasts";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transfer {
    format: String,
    version: u32,
    selection: Vec<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    primary_list: Option<Uuid>,
    favorite_shows: Vec<String>,
    favorite_episodes: Vec<EpisodeKey>,
    resources: Resources,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MergeCounts {
    pub added: usize,
    pub updated: usize,
    pub existing: usize,
}

#[derive(Clone, Copy)]
enum Change {
    Added,
    Updated,
    Existing,
}

#[derive(Default)]
struct Merge {
    aliases: HashMap<EpisodeKey, EpisodeKey>,
    items: HashMap<Item, Change>,
    lists: HashMap<Uuid, Change>,
}

impl Merge {
    fn promote(&mut self, item: Item) {
        if let Some(change @ Change::Existing) = self.items.get_mut(&item) {
            *change = Change::Updated;
        }
    }

    fn counts(self) -> MergeCounts {
        let mut counts = MergeCounts::default();
        for change in self.items.into_values().chain(self.lists.into_values()) {
            match change {
                Change::Added => counts.added += 1,
                Change::Updated => counts.updated += 1,
                Change::Existing => counts.existing += 1,
            }
        }
        counts
    }
}

impl Collection {
    /// JSON files have no common sync revision. Show both edits before adding
    /// a separate, linked copy, even when one device has a newer clock.
    pub fn conflicts(&self, incoming: &Transfer) -> Vec<String> {
        let mut differences = Vec::new();
        for clip in &incoming.resources.clips {
            if let Some(saved) = self.items.clip(clip.id)
                && (saved.title != clip.title
                    || saved.range != clip.range
                    || saved.episode != clip.episode)
            {
                differences.push(format!(
                    "Local: {} ({}–{} ms)\nFile: {} ({}–{} ms)",
                    saved.title,
                    saved.range.start_ms,
                    saved.range.end_ms,
                    clip.title,
                    clip.range.start_ms,
                    clip.range.end_ms,
                ));
            }
        }
        for note in &incoming.resources.notes {
            if let Some(saved) = self.items.note(note.id)
                && (saved.text != note.text || saved.target != note.target)
            {
                differences.push(format!("Local: {}\nFile: {}", saved.text, note.text));
            }
        }
        differences
    }

    pub fn export(
        &self,
        selection: Vec<Item>,
        lists: &[Uuid],
        primary_list: Option<Uuid>,
    ) -> Transfer {
        let mut resources = Resources::default();
        let mut selection = selection;
        for &id in lists {
            if let Some(list) = self.items.list(id) {
                for member in &list.members {
                    push_unique(&mut selection, member.clone());
                }
                resources.lists.push(list.clone());
            }
        }

        let favorite_shows = selection
            .iter()
            .filter_map(|item| match item {
                Item::Show(feed) if self.favorites.iter().any(|show| show.feed_url == *feed) => {
                    Some(feed.clone())
                }
                _ => None,
            })
            .collect();
        let favorite_episodes = selection
            .iter()
            .filter_map(|item| match item {
                Item::Episode(key) if self.episode_favorites.contains(key) => Some(key.clone()),
                _ => None,
            })
            .collect();

        let explicit: HashSet<_> = selection.iter().cloned().collect();
        let mut pending = selection.clone();
        pending.extend(
            self.items
                .notes
                .iter()
                .filter(|note| explicit.contains(&note.target.item()))
                .map(|note| Item::Note(note.id)),
        );
        let mut visited = HashSet::new();
        while let Some(item) = pending.pop() {
            if !visited.insert(item.clone()) {
                continue;
            }
            match item {
                Item::Show(feed) => {
                    if let Some(show) = self.show(&feed) {
                        resources.shows.push(show.summary());
                    }
                }
                Item::Episode(key) => {
                    if let Some(source) = self.items.episode(&key) {
                        let mut source = source.clone();
                        if let Some(current) = self
                            .favorites
                            .iter()
                            .find(|show| show.feed_url == key.feed_url)
                            .and_then(|show| {
                                show.episodes.iter().find(|episode| {
                                    crate::podcast::same_episode(episode, &source.episode)
                                })
                            })
                        {
                            source.episode = current.clone();
                            source.episode.guid = key.guid;
                        }
                        source.episode.local_path = None;
                        pending.push(Item::Show(source.feed_url.clone()));
                        resources.episodes.push(source);
                    }
                }
                Item::Clip(id) => {
                    if let Some(clip) = self.items.clip(id) {
                        resources.clips.push(clip.clone());
                        pending.push(Item::Episode(clip.episode.clone()));
                    }
                }
                Item::Note(id) => {
                    if let Some(note) = self.items.note(id) {
                        resources.notes.push(note.clone());
                        pending.push(note.target.item());
                    }
                }
            }
        }
        Transfer {
            format: FORMAT.to_string(),
            version: VERSION,
            selection,
            primary_list,
            favorite_shows,
            favorite_episodes,
            resources,
        }
    }

    pub fn import(&mut self, incoming: Transfer) -> MergeCounts {
        let (incoming, mut merge) = merge_transfer(&mut self.items, incoming);
        for feed in &incoming.favorite_shows {
            if self.favorites.iter().any(|show| show.feed_url == *feed) {
                continue;
            }
            if let Some(show) = self.items.show(feed) {
                self.favorites.push(show.clone());
                merge.promote(Item::Show(feed.clone()));
            }
        }
        for show in &mut self.favorites {
            let episodes = self
                .items
                .episodes
                .iter()
                .filter(|source| source.feed_url == show.feed_url)
                .map(|source| source.episode.clone())
                .collect::<Vec<_>>();
            if !episodes.is_empty() {
                show.episodes = merge_episodes(&show.episodes, &episodes);
            }
        }
        for key in &incoming.favorite_episodes {
            if push_unique(&mut self.episode_favorites, key.clone()) {
                merge.promote(Item::Episode(key.clone()));
            }
        }
        for item in incoming.selection {
            let loose = match &item {
                Item::Show(feed) => !self.favorites.iter().any(|show| show.feed_url == *feed),
                Item::Episode(key) => !self.episode_favorites.contains(key),
                _ => false,
            };
            if loose
                && !self
                    .items
                    .lists
                    .iter()
                    .any(|list| list.members.contains(&item))
                && push_unique(&mut self.imported_items, item.clone())
            {
                merge.promote(item);
            }
        }
        self.groups = reconcile(std::mem::take(&mut self.groups), &self.favorites);
        merge.counts()
    }
}

impl Transfer {
    pub fn read(path: &Path) -> io::Result<Self> {
        let transfer: Self = read_json(path)?;
        transfer.validate()?;
        Ok(transfer)
    }

    pub fn write(&self, path: &Path) -> io::Result<()> {
        self.validate()?;
        write_json(path, self)
    }

    pub fn append(self, path: &Path) -> io::Result<MergeCounts> {
        self.validate()?;
        let mut destination = Self::read(path)?;
        let counts = destination.merge(self);
        if counts.added > 0 || counts.updated > 0 {
            destination.write(path)?;
        }
        Ok(counts)
    }

    fn merge(&mut self, incoming: Self) -> MergeCounts {
        let (incoming, mut merge) = merge_transfer(&mut self.resources, incoming);
        for item in incoming.selection {
            if push_unique(&mut self.selection, item.clone()) {
                merge.promote(item.clone());
            }
            if let Some(list) = self
                .resources
                .lists
                .iter_mut()
                .find(|list| Some(list.id) == self.primary_list)
                && push_unique(&mut list.members, item)
            {
                merge
                    .lists
                    .entry(list.id)
                    .and_modify(|change| {
                        if matches!(change, Change::Existing) {
                            *change = Change::Updated;
                        }
                    })
                    .or_insert(Change::Updated);
            }
        }
        for feed in incoming.favorite_shows {
            if push_unique(&mut self.favorite_shows, feed.clone()) {
                merge.promote(Item::Show(feed));
            }
        }
        for key in incoming.favorite_episodes {
            if push_unique(&mut self.favorite_episodes, key.clone()) {
                merge.promote(Item::Episode(key));
            }
        }
        merge.counts()
    }

    fn validate(&self) -> io::Result<()> {
        if self.format != FORMAT || self.version != VERSION {
            return Err(invalid(
                "Choose a Soundkeep podcast JSON file with a supported version.",
            ));
        }
        let resources = &self.resources;
        let mut identities = HashSet::new();
        for show in &resources.shows {
            if feed_url(&show.feed_url).is_none()
                || !show.episodes.is_empty()
                || !identities.insert(Item::Show(show.feed_url.clone()))
            {
                return Err(invalid("The file contains an invalid or duplicate show."));
            }
        }
        for source in &resources.episodes {
            let episode = &source.episode;
            if resources.show(&source.feed_url).is_none()
                || episode.guid.trim().is_empty()
                || feed_url(&episode.audio_url).is_none()
                || episode.local_path.is_some()
                || !identities.insert(Item::Episode(source.key()))
            {
                return Err(invalid(
                    "The file contains an invalid or duplicate episode.",
                ));
            }
        }
        for clip in &resources.clips {
            if clip.id.is_nil()
                || clip.title.trim().is_empty()
                || !clip.range.is_valid()
                || resources.episode(&clip.episode).is_none()
                || !identities.insert(Item::Clip(clip.id))
            {
                return Err(invalid("The file contains an invalid or duplicate clip."));
            }
        }
        for note in &resources.notes {
            if note.id.is_nil()
                || note.text.trim().is_empty()
                || !resources.contains(&note.target.item())
                || !identities.insert(Item::Note(note.id))
            {
                return Err(invalid("The file contains an invalid or duplicate note."));
            }
        }
        let mut lists = HashSet::new();
        for list in &resources.lists {
            let mut members = HashSet::new();
            if list.id.is_nil()
                || list.name.trim().is_empty()
                || !lists.insert(list.id)
                || list
                    .members
                    .iter()
                    .any(|item| !identities.contains(item) || !members.insert(item))
            {
                return Err(invalid(
                    "The file contains an invalid list or list membership.",
                ));
            }
        }
        if self.primary_list.is_some_and(|id| !lists.contains(&id))
            || self.selection.iter().any(|item| !identities.contains(item))
            || self
                .favorite_shows
                .iter()
                .any(|feed| !self.selection.contains(&Item::Show(feed.clone())))
            || self
                .favorite_episodes
                .iter()
                .any(|key| !self.selection.contains(&Item::Episode(key.clone())))
        {
            return Err(invalid("The file refers to saved items that are missing."));
        }
        Ok(())
    }
}

fn merge_transfer(resources: &mut Resources, mut incoming: Transfer) -> (Transfer, Merge) {
    let mut merge = Merge::default();
    let Resources {
        shows,
        episodes,
        clips,
        notes,
        lists,
    } = std::mem::take(&mut incoming.resources);
    for show in shows {
        let item = Item::Show(show.feed_url.clone());
        let change = if resources.show(&show.feed_url).is_some() {
            Change::Existing
        } else {
            resources.shows.push(show);
            Change::Added
        };
        merge.items.insert(item, change);
    }
    for source in episodes {
        let original = source.key();
        let (key, change) = merge_episode(resources, source);
        merge.aliases.insert(original, key.clone());
        merge.items.entry(Item::Episode(key)).or_insert(change);
    }
    let mut copies = HashMap::new();
    for mut clip in clips {
        remap_key(&mut clip.episode, &merge.aliases);
        let original = clip.id;
        if let Some(saved) = resources.clip(original)
            && (saved.title != clip.title
                || saved.range != clip.range
                || saved.episode != clip.episode)
        {
            let mut attempt = 0;
            loop {
                clip.id = version_id(&(original, &clip.title, &clip.range, &clip.episode, attempt));
                if resources.clip(clip.id).is_none_or(|old| {
                    old.title == clip.title
                        && old.range == clip.range
                        && old.episode == clip.episode
                }) {
                    break;
                }
                attempt += 1;
            }
            copies.insert(Item::Clip(original), Item::Clip(clip.id));
        }
        let item = Item::Clip(clip.id);
        let change = if resources.clip(clip.id).is_some() {
            Change::Existing
        } else {
            resources.clips.push(clip);
            Change::Added
        };
        merge.items.insert(item, change);
    }
    for mut note in notes {
        if let NoteTarget::Episode(key) = &mut note.target {
            remap_key(key, &merge.aliases);
        } else if let NoteTarget::Clip(id) = &mut note.target
            && let Some(Item::Clip(copy)) = copies.get(&Item::Clip(*id))
        {
            *id = *copy;
        }
        let original = note.id;
        if let Some(saved) = resources.note(original)
            && (saved.text != note.text || saved.target != note.target)
        {
            let mut attempt = 0;
            loop {
                note.id = version_id(&(original, &note.text, &note.target, attempt));
                if resources
                    .note(note.id)
                    .is_none_or(|old| old.text == note.text && old.target == note.target)
                {
                    break;
                }
                attempt += 1;
            }
            copies.insert(Item::Note(original), Item::Note(note.id));
        }
        let item = Item::Note(note.id);
        let change = if resources.note(note.id).is_some() {
            Change::Existing
        } else {
            resources.notes.push(note);
            Change::Added
        };
        merge.items.insert(item, change);
    }
    for mut list in lists {
        list.members = remap_items(list.members, &merge.aliases, &copies);
        let id = list.id;
        merge
            .lists
            .insert(id, merge_list(&mut resources.lists, list));
    }
    incoming.selection = remap_items(incoming.selection, &merge.aliases, &copies);
    for key in &mut incoming.favorite_episodes {
        remap_key(key, &merge.aliases);
    }
    (incoming, merge)
}

fn merge_episode(resources: &mut Resources, source: EpisodeSource) -> (EpisodeKey, Change) {
    if let Some(existing) = resources.matching_episode(&source.feed_url, &source.episode) {
        return (existing.key(), Change::Existing);
    }
    let key = source.key();
    resources.episodes.push(source);
    (key, Change::Added)
}

fn version_id(fields: &impl Serialize) -> Uuid {
    let digest = Sha256::digest(serde_json::to_vec(fields).expect("serializable podcast fields"));
    Uuid::from_bytes(digest[..16].try_into().unwrap())
}

fn merge_list(lists: &mut Vec<SavedList>, list: SavedList) -> Change {
    let Some(existing) = lists.iter_mut().find(|existing| existing.id == list.id) else {
        lists.push(list);
        return Change::Added;
    };
    let mut changed = false;
    if list.modified_ms > existing.modified_ms {
        existing.name = list.name;
        existing.modified_ms = list.modified_ms;
        changed = true;
    }
    for member in list.members {
        changed |= push_unique(&mut existing.members, member);
    }
    if changed {
        Change::Updated
    } else {
        Change::Existing
    }
}

fn remap_key(key: &mut EpisodeKey, aliases: &HashMap<EpisodeKey, EpisodeKey>) {
    if let Some(canonical) = aliases.get(key) {
        *key = canonical.clone();
    }
}

fn remap_items(
    items: Vec<Item>,
    aliases: &HashMap<EpisodeKey, EpisodeKey>,
    copies: &HashMap<Item, Item>,
) -> Vec<Item> {
    let mut result = Vec::new();
    for mut item in items {
        if let Item::Episode(key) = &mut item {
            remap_key(key, aliases);
        } else if let Some(copy) = copies.get(&item) {
            item = copy.clone();
        }
        push_unique(&mut result, item);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::podcast::{Clip, ClipRange, Episode, FavoriteItem, Note, Show};

    fn sample_collection() -> (Collection, EpisodeKey, Uuid, Uuid, Uuid) {
        let mut collection = Collection::default();
        let mut show = Show {
            feed_url: "https://example.com/show.xml".to_string(),
            title: "Sample podcast".to_string(),
            author: String::new(),
            image_url: None,
            description: String::new(),
            episodes: Vec::new(),
        };
        let episode = Episode {
            guid: "episode-1".to_string(),
            title: "Sample episode".to_string(),
            audio_url: "https://example.com/ep.mp3".to_string(),
            duration_secs: 100,
            published_secs: Some(100),
            local_path: Some("private-download.mp3".into()),
        };
        let key = collection.remember_episode(&show, episode.clone());
        collection.episode_favorites.push(key.clone());
        show.episodes.push(episode);
        collection
            .groups
            .push(FavoriteItem::Show(show.feed_url.clone()));
        collection.favorites.push(show);
        let clip = Uuid::new_v4();
        let note = Uuid::new_v4();
        let list = Uuid::new_v4();
        collection.items.clips.push(Clip {
            id: clip,
            episode: key.clone(),
            title: "Sound bite".to_string(),
            range: ClipRange {
                start_ms: 1000,
                end_ms: 2300,
            },
            modified_ms: 1,
        });
        collection.items.notes.push(Note {
            id: note,
            target: NoteTarget::Clip(clip),
            text: "Original text".to_string(),
            modified_ms: 1,
        });
        collection.items.lists.push(SavedList {
            id: list,
            name: "Interviews".to_string(),
            modified_ms: 1,
            members: vec![
                Item::Show(key.feed_url.clone()),
                Item::Episode(key.clone()),
                Item::Clip(clip),
                Item::Note(note),
            ],
        });
        (collection, key, clip, note, list)
    }

    #[test]
    fn round_trip_and_append_to_a_named_list_is_idempotent() {
        let (mut collection, key, clip, note, list) = sample_collection();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.json");
        collection
            .export(vec![], &[list], Some(list))
            .write(&path)
            .unwrap();
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("private-download")
        );

        let mut restored = Collection::default();
        restored.import(Transfer::read(&path).unwrap());
        assert_eq!(restored.favorites.len(), 1);
        assert_eq!(restored.episode_favorites, std::slice::from_ref(&key));
        assert_eq!(restored.items.clip(clip).unwrap().range.end_ms, 2300);
        assert_eq!(restored.items.list(list).unwrap().members.len(), 4);

        let added_note = Uuid::new_v4();
        collection.items.notes.push(Note {
            id: added_note,
            target: NoteTarget::Episode(key),
            text: "Whole episode".to_string(),
            modified_ms: 1,
        });
        let update = collection.export(vec![Item::Note(added_note)], &[], None);
        let first = update.clone().append(&path).unwrap();
        assert!(first.added > 0);
        let second = update.append(&path).unwrap();
        assert_eq!((second.added, second.updated), (0, 0));
        restored.import(Transfer::read(&path).unwrap());
        assert_eq!(restored.items.list(list).unwrap().members.len(), 5);

        let edited = collection
            .items
            .notes
            .iter_mut()
            .find(|saved| saved.id == note)
            .unwrap();
        edited.text = "Edited text".to_string();
        edited.modified_ms = 2;
        let bundle = collection.export(vec![Item::Note(note)], &[], None);
        bundle.write(&path).unwrap();
        assert_eq!(restored.conflicts(&bundle).len(), 1);
        assert_eq!(restored.import(Transfer::read(&path).unwrap()).added, 1);
        assert_eq!(restored.items.note(note).unwrap().text, "Original text");
        assert_eq!(restored.items.notes.len(), 3);
        assert!(restored.items.notes.iter().any(|n| n.text == "Edited text"));
        assert_eq!(restored.import(bundle).added, 0);
    }

    #[test]
    fn divergent_clip_keeps_the_imported_note_and_list_with_its_range() {
        let (mut old, _, clip, note, list) = sample_collection();
        let mut edited = old.clone();
        edited.items.clips[0].range.end_ms = 4500;
        let file = edited.export(vec![], &[list], Some(list));
        old.import(file.clone());
        let fork = old.items.clips.iter().find(|c| c.id != clip).unwrap();
        let linked = old.items.notes.iter().find(|n| n.id != note).unwrap();
        assert_eq!(linked.target, NoteTarget::Clip(fork.id));
        let members = &old.items.list(list).unwrap().members;
        assert!(members.contains(&Item::Clip(fork.id)) && members.contains(&Item::Note(linked.id)));
        assert_eq!(old.import(file).added, 0);
        assert_eq!((old.items.clips.len(), old.items.notes.len()), (2, 2));
    }

    #[test]
    fn import_references_without_starring_and_match_changed_guids_by_enclosure() {
        let (mut collection, key, clip, note, _) = sample_collection();
        let note_only = collection.export(vec![Item::Note(note)], &[], None);
        note_only.validate().unwrap();
        let mut restored = Collection::default();
        restored.import(note_only);
        assert!(restored.favorites.is_empty());
        assert!(restored.episode_favorites.is_empty());
        assert_eq!(restored.items.clip(clip).unwrap().episode, key);

        let alias = EpisodeKey::new(&key.feed_url, "renamed");
        collection.favorites[0].episodes[0].guid = alias.guid.clone();
        collection.items.episodes[0].episode.guid = alias.guid.clone();
        collection.episode_favorites = vec![alias.clone()];
        let changed_guid = collection.export(vec![Item::Episode(alias)], &[], None);
        changed_guid.validate().unwrap();
        restored.import(changed_guid);
        assert_eq!(restored.items.episodes.len(), 1);
        assert_eq!(restored.episode_favorites, [key]);
        assert!(restored.favorites.is_empty());
    }

    #[test]
    fn invalid_destination_is_left_intact() {
        let (collection, _, _, note, _) = sample_collection();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid.json");
        let original = b"{\"format\":\"unrelated-document\"}\n";
        std::fs::write(&path, original).unwrap();
        let result = collection
            .export(vec![Item::Note(note)], &[], None)
            .append(&path);
        assert!(result.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}
