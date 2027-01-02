use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Collection, FavoriteItem, Show, invalid, read_json, reconcile, write_json};
use crate::podcast::feed_url;

const FORMAT: &str = "soundkeep-favorites";
const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavoritesTransfer {
    format: String,
    version: u32,
    shows: Vec<FavoriteShow>,
    groups: Vec<FavoriteItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FavoriteShow {
    feed_url: String,
    title: String,
    author: String,
    image_url: Option<String>,
    description: String,
}

impl From<&Show> for FavoriteShow {
    fn from(show: &Show) -> Self {
        Self {
            feed_url: show.feed_url.clone(),
            title: show.title.clone(),
            author: show.author.clone(),
            image_url: show.image_url.as_deref().and_then(feed_url),
            description: show.description.clone(),
        }
    }
}

impl From<FavoriteShow> for Show {
    fn from(show: FavoriteShow) -> Self {
        Self {
            feed_url: show.feed_url,
            title: show.title,
            author: show.author,
            image_url: show.image_url,
            description: show.description,
            episodes: Vec::new(),
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct FavoritesImportCounts {
    pub added: usize,
    pub existing: usize,
    pub groups_added: usize,
}

impl Collection {
    pub fn export_favorites(&self) -> FavoritesTransfer {
        FavoritesTransfer {
            format: FORMAT.to_owned(),
            version: VERSION,
            shows: self.favorites.iter().map(FavoriteShow::from).collect(),
            groups: reconcile(self.groups.clone(), &self.favorites),
        }
    }

    pub fn import_favorites(&mut self, mut transfer: FavoritesTransfer) -> FavoritesImportCounts {
        let existing_feeds: HashSet<_> = self.favorites.iter().map(|show| &show.feed_url).collect();
        let total = transfer.shows.len();
        transfer
            .shows
            .retain(|show| !existing_feeds.contains(&show.feed_url));
        let new_feeds: HashSet<_> = transfer.shows.iter().map(|show| &show.feed_url).collect();
        let mut counts = FavoritesImportCounts {
            added: new_feeds.len(),
            existing: total - new_feeds.len(),
            groups_added: 0,
        };

        // Names are editable and need not be unique. Each incoming group can
        // match one pre-existing group, in the order the user sees them.
        let mut local_groups: HashMap<String, VecDeque<usize>> = HashMap::new();
        for (index, item) in self.groups.iter().enumerate() {
            if let FavoriteItem::Group { name, .. } = item {
                local_groups
                    .entry(name.clone())
                    .or_default()
                    .push_back(index);
            }
        }
        for item in transfer.groups {
            match item {
                FavoriteItem::Show(feed) => {
                    if new_feeds.contains(&feed) {
                        self.groups.push(FavoriteItem::Show(feed));
                    }
                }
                FavoriteItem::Group {
                    id,
                    name,
                    collapsed,
                    mut shows,
                } => {
                    let matched = id.and_then(|stable| self.groups.iter().position(|row| {
                        matches!(row, FavoriteItem::Group { id: Some(other), .. } if *other == stable)
                    })).or_else(|| {
                        // Legacy files identify possibly duplicate names by occurrence.
                        let choices = local_groups.get_mut(&name)?;
                        if id.is_none() {
                            return choices.pop_front();
                        }
                        let at = choices.iter().position(|&i| matches!(
                            self.groups[i], FavoriteItem::Group { id: None, .. }
                        ))?;
                        choices.remove(at)
                    });
                    shows.retain(|feed| new_feeds.contains(feed));
                    if shows.is_empty() {
                        continue;
                    }
                    if let Some(index) = matched
                        && let FavoriteItem::Group {
                            id: current,
                            shows: members,
                            ..
                        } = &mut self.groups[index]
                    {
                        *current = current.or(id);
                        members.extend(shows);
                    } else {
                        self.groups.push(FavoriteItem::Group {
                            id,
                            name,
                            collapsed,
                            shows,
                        });
                        counts.groups_added += 1;
                    }
                }
            }
        }
        self.favorites
            .extend(transfer.shows.into_iter().map(Show::from));
        counts
    }
}

impl FavoritesTransfer {
    pub fn read(path: &Path) -> io::Result<Self> {
        let document: serde_json::Value = read_json(path)?;
        match document.get("format").and_then(|value| value.as_str()) {
            Some(FORMAT) => {}
            Some("soundkeep-podcasts") => {
                return Err(invalid(
                    "This is a Saved collection. Open Saved and choose Import JSON.",
                ));
            }
            _ => {
                return Err(invalid(
                    "Choose a Soundkeep favorites JSON file exported from Settings.",
                ));
            }
        }
        if document.get("version").and_then(|value| value.as_u64()) != Some(u64::from(VERSION)) {
            return Err(invalid("Unsupported Soundkeep favorites file version."));
        }
        let transfer: Self = serde_json::from_value(document).map_err(io::Error::other)?;
        transfer.validate()?;
        Ok(transfer)
    }

    pub fn write(&self, path: &Path) -> io::Result<()> {
        self.validate()?;
        write_json(path, self)
    }

    fn validate(&self) -> io::Result<()> {
        let mut unplaced = HashSet::new();
        for show in &self.shows {
            if feed_url(&show.feed_url).is_none() || !unplaced.insert(&show.feed_url) {
                return Err(invalid(
                    "The file contains an invalid or duplicate podcast feed.",
                ));
            }
            if show
                .image_url
                .as_ref()
                .is_some_and(|url| feed_url(url).is_none())
            {
                return Err(invalid("The file contains an invalid podcast artwork URL."));
            }
        }
        let mut group_ids = HashSet::new();
        for item in &self.groups {
            let members = match item {
                FavoriteItem::Show(feed) => std::slice::from_ref(feed),
                FavoriteItem::Group {
                    id, name, shows, ..
                } => {
                    if id.is_some_and(|id| id.is_nil() || !group_ids.insert(id)) {
                        return Err(invalid("Invalid or duplicate group identity."));
                    }
                    if name.trim().is_empty() || shows.is_empty() {
                        return Err(invalid(
                            "The file contains a group without a name or podcasts.",
                        ));
                    }
                    shows.as_slice()
                }
            };
            for feed in members {
                if !unplaced.remove(feed) {
                    return Err(invalid(
                        "The favorites layout contains an unknown or repeated podcast.",
                    ));
                }
            }
        }
        if !unplaced.is_empty() {
            return Err(invalid("The favorites layout is missing a podcast."));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::podcast::{Episode, EpisodeKey};
    use serde_json::json;

    fn feed(name: &str) -> String {
        format!("https://example.com/{name}.xml")
    }

    fn loose(name: &str) -> FavoriteItem {
        FavoriteItem::Show(feed(name))
    }

    fn group(name: &str, collapsed: bool, members: &[&str]) -> FavoriteItem {
        FavoriteItem::Group {
            id: None,
            name: name.to_owned(),
            collapsed,
            shows: members.iter().map(|member| feed(member)).collect(),
        }
    }

    fn collection(names: &[&str], groups: Vec<FavoriteItem>) -> Collection {
        Collection {
            favorites: names
                .iter()
                .map(|&name| Show {
                    feed_url: feed(name),
                    title: name.to_owned(),
                    author: "Host".to_owned(),
                    image_url: Some("https://example.com/art.png".to_owned()),
                    description: "Weekly show".to_owned(),
                    episodes: Vec::new(),
                })
                .collect(),
            groups,
            ..Collection::default()
        }
    }

    #[test]
    fn file_round_trip_restores_metadata_and_order_without_episode_data() {
        let layout = vec![
            group("Haberler", true, &["b", "a"]),
            loose("d"),
            group("Haberler", false, &["c"]),
        ];
        let mut source = collection(&["a", "b", "c", "d"], layout.clone());
        let expected = source.favorites.clone();
        source.favorites[0].episodes.push(Episode {
            guid: "private-episode".to_owned(),
            title: "Private episode".to_owned(),
            audio_url: "https://example.com/private.mp3".to_owned(),
            local_path: Some("private-download.mp3".into()),
            duration_secs: 40,
            published_secs: None,
        });
        source
            .episode_favorites
            .push(EpisodeKey::new(&feed("a"), "private-episode"));
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("favorites.json");
        source.export_favorites().write(&path).unwrap();
        let document: serde_json::Value = read_json(&path).unwrap();
        assert_eq!(document.as_object().unwrap().len(), 4);
        assert_eq!(document["format"], FORMAT);
        assert_eq!(document["version"], VERSION);
        assert_eq!(
            document["shows"][0],
            json!({
                "feed_url": feed("a"), "title": "a", "author": "Host",
                "image_url": "https://example.com/art.png", "description": "Weekly show"
            })
        );
        let mut restored = Collection::default();
        let counts = restored.import_favorites(FavoritesTransfer::read(&path).unwrap());
        assert_eq!(
            (counts.added, counts.existing, counts.groups_added),
            (4, 0, 2)
        );
        assert_eq!(restored.groups, layout);
        assert_eq!(restored.favorites, expected);
        assert!(restored.episode_favorites.is_empty());
    }

    #[test]
    fn merge_pairs_groups_by_occurrence_and_keeps_local_shows_and_positions() {
        let mut local = collection(
            &["a", "b", "c"],
            vec![
                group("News", true, &["a"]),
                loose("b"),
                group("News", false, &["c"]),
            ],
        );
        local.favorites[1].title = "Local title".to_owned();
        local.favorites[1].episodes.push(Episode {
            guid: "cached".to_owned(),
            title: "Cached episode".to_owned(),
            audio_url: "https://example.com/cached.mp3".to_owned(),
            duration_secs: 200,
            published_secs: None,
            local_path: Some("episode.mp3".into()),
        });
        let existing = local.favorites.clone();
        let incoming = collection(
            &["b", "x", "y", "z", "w", "d"],
            vec![
                group("News", false, &["b", "x"]),
                loose("d"),
                group("News", true, &["y"]),
                group("News", true, &["z"]),
                group("Music", false, &["w"]),
            ],
        )
        .export_favorites();
        let counts = local.import_favorites(incoming.clone());
        assert_eq!(
            (counts.added, counts.existing, counts.groups_added),
            (5, 1, 2)
        );
        assert_eq!(&local.favorites[..existing.len()], existing);
        assert_eq!(
            local.groups,
            [
                group("News", true, &["a", "x"]),
                loose("b"),
                group("News", false, &["c", "y"]),
                loose("d"),
                group("News", true, &["z"]),
                group("Music", false, &["w"]),
            ]
        );
        let before = serde_json::to_value(&local).unwrap();
        let counts = local.import_favorites(incoming);
        assert_eq!(
            (counts.added, counts.existing, counts.groups_added),
            (0, 6, 0)
        );
        assert_eq!(serde_json::to_value(&local).unwrap(), before);
    }

    #[test]
    fn groups_with_only_existing_shows_still_match_their_occurrence() {
        let mut local = collection(
            &["a", "b"],
            vec![group("News", true, &["a"]), group("News", true, &["b"])],
        );
        let transfer = collection(
            &["a", "c"],
            vec![group("News", false, &["a"]), group("News", false, &["c"])],
        )
        .export_favorites();
        local.import_favorites(transfer);
        assert_eq!(
            local.groups,
            [
                group("News", true, &["a"]),
                group("News", true, &["b", "c"]),
            ]
        );
    }

    #[test]
    fn exports_a_legacy_favorite_without_a_layout_entry_as_a_loose_show() {
        let old = collection(&["a", "b"], vec![group("News", true, &["b"])]);
        let transfer = old.export_favorites();
        transfer.validate().unwrap();
        assert_eq!(transfer.groups, [group("News", true, &["b"]), loose("a")]);
        Collection::default().export_favorites().validate().unwrap();
    }

    #[test]
    fn rejects_bad_json_versions_feeds_and_group_membership() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("input.json");
        std::fs::write(&path, b"{").unwrap();
        assert!(FavoritesTransfer::read(&path).is_err());
        write_json(
            &path,
            &json!({"format": "soundkeep-podcasts", "version": 1}),
        )
        .unwrap();
        assert!(
            FavoritesTransfer::read(&path)
                .unwrap_err()
                .to_string()
                .contains("Open Saved")
        );
        let valid = collection(&["a"], vec![loose("a")]).export_favorites();
        let mut bad = serde_json::to_value(&valid).unwrap();
        bad["version"] = json!(2);
        write_json(&path, &bad).unwrap();
        assert!(
            FavoritesTransfer::read(&path)
                .unwrap_err()
                .to_string()
                .contains("version")
        );
        for groups in [
            vec![loose("missing")],
            vec![],
            vec![loose("a"), loose("a")],
            vec![group("", false, &["a"])],
            vec![group("Empty", false, &[]), loose("a")],
        ] {
            let mut bad = valid.clone();
            bad.groups = groups;
            write_json(&path, &bad).unwrap();
            assert!(FavoritesTransfer::read(&path).is_err());
        }
        let mut bad = valid.clone();
        bad.shows.push(bad.shows[0].clone());
        write_json(&path, &bad).unwrap();
        assert!(FavoritesTransfer::read(&path).is_err());
        let mut bad = valid;
        bad.shows[0].feed_url = "file:///local".to_owned();
        bad.groups = vec![FavoriteItem::Show("file:///local".to_owned())];
        write_json(&path, &bad).unwrap();
        assert!(FavoritesTransfer::read(&path).is_err());
    }
}
