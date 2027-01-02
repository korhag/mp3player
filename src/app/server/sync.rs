//! The same record keys drive all three server actions. Only user edits create
//! removal markers. Keep the acknowledged baseline separate from unsent edits.
use crate::podcast::{self, Collection, Item, Listening};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub type Rows = BTreeMap<String, Value>;

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    pub url: String,
    pub rev: u64,
    pub rows: Rows,
    pub music: super::music::Music,
    pub library: Option<String>,
    pub paused: bool,
    pub first_review: bool,
    pub last_sync: Option<u64>,
    pub pending: usize,
    // The exact request must survive an application restart after a lost ACK.
    pub flight: Option<Flight>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Sync,
    Import,
    Export,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub key: String,
    pub value: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    base: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub mode: Mode,
    pub since: u64,
    pub batch: String,
    pub changes: Vec<Change>,
    pub known: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Commit {
    #[serde(flatten)]
    pub request: Request,
    pub token: String,
    pub decisions: BTreeMap<String, String>,
    #[serde(rename = "confirmRemovals")]
    pub confirm_removals: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Flight {
    pub commit: Commit,
    pub library: String,
    pub local_removals: BTreeSet<String>,
    pub music: super::music::Music,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Preview {
    pub token: String,
    pub library: String,
    pub rev: u64,
    pub added: usize,
    pub updated: usize,
    #[serde(default = "assume_metadata")]
    pub metadata: bool,
    pub conflicts: Vec<Conflict>,
    pub removals: Vec<Removal>,
}

fn assume_metadata() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct Conflict {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub local: String,
    pub server: String,
    pub both: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Removal {
    pub key: String,
    pub target: String,
    pub title: String,
}

#[derive(Debug, Deserialize)]
pub struct Receipt {
    pub batch: String,
    pub library: String,
    pub rev: u64,
    pub changes: Vec<Change>,
    #[serde(default)]
    pub baseline: Vec<Change>,
    pub accepted: Vec<String>,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub pending: usize,
}

fn episode(e: &podcast::Episode) -> Value {
    let mut item = json!({
        "guid": e.guid, "audio_url":e.audio_url,
        "title":e.title, "duration_secs":e.duration_secs
    });
    if let Some(published) = e.published_secs {
        item["published_secs"] = json!(published);
    }
    item
}

fn show(s: &podcast::Show) -> Value {
    json!({
        "feed_url":s.feed_url, "author":s.author, "title":s.title,
        "description":s.description, "image_url":s.image_url.as_deref().filter(|url| portable_url(url)),
        "episodes":[]
    })
}

pub fn portable(c: &Collection, l: &Listening) -> Rows {
    let mut rows = Rows::new();
    if !c.groups.is_empty() {
        rows.insert("groups".into(), json!(c.groups));
    }
    if !c.imported_items.is_empty() {
        rows.insert("imports".into(), json!(c.imported_items));
    }
    for s in &c.favorites {
        let mut v = show(s);
        v["episodes"] = s.episodes.iter().map(episode).collect();
        rows.insert(format!("fav:{}", s.feed_url), v);
    }
    for s in &c.items.shows {
        rows.insert(format!("show:{}", s.feed_url), show(s));
    }
    for e in &c.items.episodes {
        let mut v = episode(&e.episode);
        v["feed_url"] = json!(&e.feed_url);
        rows.insert(
            format!("episode:{}", json!([e.feed_url, e.episode.guid])),
            v,
        );
    }
    for key in &c.episode_favorites {
        rows.insert(
            format!("star:{}", json!([key.feed_url, key.guid])),
            json!(key),
        );
    }
    for item in &c.items.clips {
        rows.insert(format!("clip:{}", item.id), json!(item));
    }
    for item in &c.items.notes {
        rows.insert(format!("note:{}", item.id), json!(item));
    }
    for item in &c.items.lists {
        rows.insert(format!("list:{}", item.id), json!(item));
    }
    for url in &l.unplayed {
        rows.insert(
            format!("progress:{url}"),
            json!({"seconds":0,"played":false}),
        );
    }
    for (url, t) in &l.positions {
        rows.insert(
            format!("progress:{url}"),
            json!({"seconds":t,"played":false}),
        );
    }
    for url in &l.played {
        rows.insert(
            format!("progress:{url}"),
            json!({"seconds":0,"played":true}),
        );
    }
    rows
}

fn podcast_key(key: &str) -> bool {
    !key.starts_with("playlist:") && !key.starts_with("progress:")
}

fn portable_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        matches!(u.scheme(), "https" | "http") && u.username().is_empty() && u.password().is_none()
    })
}

// Also check optional legacy baseline fields. Do not forward the raw snapshot,
// which includes a local music hash cache and download locations.
fn portable_fields(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().all(portable_fields),
        Value::Object(fields) => fields.iter().all(|(key, value)| match key.as_str() {
            "local_path"
            | "apiKey"
            | "api_key"
            | "secret"
            | "api_secret"
            | "podcast_index_key"
            | "podcast_index_secret" => false,
            "feed_url" | "audio_url" | "image_url" | "Show" => {
                value.is_null() || value.as_str().is_some_and(portable_url)
            }
            "shows" => value
                .as_array()
                .is_some_and(|items| items.iter().all(|v| v.as_str().is_some_and(portable_url))),
            "id" if fields.get("kind").and_then(Value::as_str) == Some("show") => {
                value.as_str().is_some_and(portable_url)
            }
            _ => portable_fields(value),
        }),
        _ => true,
    }
}

impl Request {
    pub fn new(
        mode: Mode,
        saved: &Snapshot,
        mut rows: Rows,
        removed: &BTreeSet<String>,
    ) -> Result<Self, String> {
        if mode != Mode::Sync {
            rows.retain(|key, _| podcast_key(key));
        }
        let known = rows.keys().cloned().collect();
        let mut changes = Vec::new();
        for key in removed {
            if !rows.contains_key(key) && (mode == Mode::Sync || podcast_key(key)) {
                rows.insert(key.clone(), Value::Null);
            }
        }
        for (key, value) in rows {
            let prior = saved.rows.get(&key);
            if !portable_fields(&value)
                || prior.is_some_and(|v| !portable_fields(v))
                || key
                    .strip_prefix("progress:")
                    .is_some_and(|url| !portable_url(url))
            {
                return Err("A podcast has a non-portable address. No metadata was sent.".into());
            }
            if mode == Mode::Sync
                && prior == Some(&value)
                && !matches!(key.as_str(), "groups" | "imports")
            {
                continue;
            }
            changes.push(Change {
                key,
                value,
                base: prior.cloned(),
            });
        }
        Ok(Self {
            mode,
            since: saved.rev,
            batch: Uuid::new_v4().to_string(),
            changes,
            known,
            library: saved.library.clone(),
        })
    }

    pub fn pending_count(&self, saved: &Snapshot) -> usize {
        self.changes
            .iter()
            .filter(|row| saved.rows.get(&row.key) != Some(&row.value))
            .count()
    }

    fn sent(&self, saved: &Snapshot) -> Rows {
        let mut rows: Rows = self
            .known
            .iter()
            .filter_map(|key| saved.rows.get(key).map(|v| (key.clone(), v.clone())))
            .collect();
        for change in &self.changes {
            apply(&mut rows, change);
        }
        rows
    }

    pub fn stale(&self, saved: &Snapshot, current: &Rows) -> bool {
        let mut sent = self.sent(saved);
        sent.retain(|key, _| podcast_key(key));
        sent.len() != current.keys().filter(|k| podcast_key(k)).count()
            || sent.iter().any(|(key, v)| current.get(key) != Some(v))
    }
}

fn apply(rows: &mut Rows, change: &Change) {
    if change.value.is_null() {
        rows.remove(&change.key);
    } else {
        rows.insert(change.key.clone(), change.value.clone());
    }
}

pub fn merged(
    c: &Collection,
    l: &Listening,
    saved: &Snapshot,
    reply: &Receipt,
) -> Result<(Collection, Listening, Snapshot), String> {
    let flight = saved.flight.as_ref().ok_or("Missing sync request")?;
    let request = &flight.commit.request;
    if reply.batch != request.batch
        || reply.library != flight.library
        || reply.rev < request.since
        || (request.mode == Mode::Import
            && (!reply.accepted.is_empty() || reply.baseline.len() != reply.changes.len()))
        || (request.mode != Mode::Import && !reply.baseline.is_empty())
        || (request.mode == Mode::Export && !reply.changes.is_empty())
        || (reply.removed > 0 && !flight.commit.confirm_removals)
    {
        return Err("Unverified sync response. Changes are still pending.".into());
    }
    let mut next = saved.clone();
    next.rev = reply.rev;
    next.library = Some(reply.library.clone());
    next.music = flight.music.clone();
    next.pending = reply.pending;
    next.flight = None;
    let mut rows = portable(c, l);
    let sent = request.sent(saved);
    let mut removals = c.sync_removals.clone();
    let outgoing: BTreeMap<_, _> = request.changes.iter().map(|r| (&r.key, r)).collect();
    let baseline: BTreeMap<_, _> = reply.baseline.iter().map(|r| (&r.key, r)).collect();
    for key in &reply.accepted {
        let change = outgoing.get(key).ok_or("Unknown sync acknowledgement")?;
        // The other device may already have removed this item. Acknowledging
        // that no-op clears the marker without deleting anything locally.
        apply(&mut next.rows, change);
        if let Some(set) = removals.get_mut(&saved.url)
            && (change.value.is_null() || rows.contains_key(key))
        {
            set.remove(key);
        }
    }
    let mut changed = BTreeSet::new();
    for change in &reply.changes {
        let key = &change.key;
        // A one-way import can combine unsent local fields with remote
        // fields. Only the actual server value has been acknowledged.
        let server = if request.mode == Mode::Import {
            *baseline
                .get(key)
                .ok_or("Missing server baseline for import")?
        } else {
            change
        };
        if !changed.insert(key)
            || !portable_fields(&change.value)
            || !portable_fields(&server.value)
            || (change.value.is_null()
                && (!flight.commit.confirm_removals || !flight.local_removals.contains(key)))
            || (request.mode != Mode::Sync && !podcast_key(key))
        {
            return Err("Unexpected sync changes. Your library was left intact.".into());
        }
        // Edits made during the request are still pending. Keep the old base
        // and cursor when both sides edited the same value, so the next
        // preview compares the actual edits instead of silently picking one.
        if !key.starts_with("playlist:")
            && rows.get(key) != sent.get(key)
            && rows.get(key) != Some(&change.value)
        {
            if saved.rows.get(key) != Some(&change.value) {
                next.rev = saved.rev;
                next.pending += 1;
                next.rows.remove(key);
                if let Some(v) = saved.rows.get(key) {
                    next.rows.insert(key.clone(), v.clone());
                }
            }
            continue;
        }
        apply(&mut next.rows, server);
        apply(&mut rows, change);
        if let Some(set) = removals.get_mut(&saved.url) {
            set.remove(key);
        }
    }
    removals.retain(|_, set| !set.is_empty());
    let (mut collection, listening) = if reply.changes.is_empty() {
        (c.clone(), l.clone())
    } else {
        materialize(c, &rows)?
    };
    collection.sync_removals = removals;
    Ok((collection, listening, next))
}

fn materialize(c: &Collection, rows: &Rows) -> Result<(Collection, Listening), String> {
    let mut data = json!(c);
    for (prefix, field) in [
        ("fav:", "favorites"),
        ("star:", "episode_favorites"),
        ("episode:", "episodes"),
        ("show:", "shows"),
        ("note:", "notes"),
        ("clip:", "clips"),
        ("list:", "lists"),
    ] {
        let target = if matches!(field, "favorites" | "episode_favorites") {
            &mut data[field]
        } else {
            &mut data["items"][field]
        };
        // Replace in place. Iterating the sorted map directly would reorder
        // every list, note and clip when an unrelated episode is updated.
        let mut incoming: BTreeMap<_, _> = rows
            .iter()
            .filter(|(key, _)| key.starts_with(prefix))
            .map(|(key, v)| (key.as_str(), v))
            .collect();
        let mut values = Vec::new();
        for old in target.as_array().unwrap() {
            let key = match prefix {
                "fav:" | "show:" => format!("{prefix}{}", old["feed_url"].as_str().unwrap()),
                "star:" | "episode:" => {
                    format!("{prefix}{}", json!([old["feed_url"], old["guid"]]))
                }
                _ => format!("{prefix}{}", old["id"].as_str().unwrap()),
            };
            if let Some(v) = incoming.remove(key.as_str()) {
                values.push(v.clone());
            }
        }
        values.extend(incoming.into_values().cloned());
        *target = Value::Array(values);
    }
    data["groups"] = rows.get("groups").cloned().unwrap_or_else(|| json!([]));
    data["imported_items"] = rows.get("imports").cloned().unwrap_or_else(|| json!([]));
    let mut out: Collection = serde_json::from_value(data).map_err(|e| e.to_string())?;
    out.groups = podcast::reconcile(out.groups, &out.favorites);
    let mut paths = BTreeMap::new();
    let mut by_url = BTreeMap::new();
    for (feed, e) in c
        .favorites
        .iter()
        .flat_map(|s| s.episodes.iter().map(|e| (&s.feed_url, e)))
        .chain(c.items.episodes.iter().map(|s| (&s.feed_url, &s.episode)))
    {
        if let Some(p) = &e.local_path {
            paths.insert((feed, &e.guid), p);
            by_url.insert((feed, &e.audio_url), p);
        }
    }
    for (feed, e) in out
        .favorites
        .iter_mut()
        .flat_map(|s| s.episodes.iter_mut().map(|e| (&s.feed_url, e)))
        .chain(
            out.items
                .episodes
                .iter_mut()
                .map(|s| (&s.feed_url, &mut s.episode)),
        )
    {
        e.local_path = paths
            .get(&(feed, &e.guid))
            .or_else(|| by_url.get(&(feed, &e.audio_url)))
            .copied()
            .cloned();
    }
    let mut progress = Listening::default();
    for (key, value) in rows {
        if let Some(url) = key.strip_prefix("progress:") {
            if value["played"] == true {
                progress.played.insert(url.to_owned());
            } else if let Some(t) = value["seconds"]
                .as_f64()
                .filter(|s| *s >= 0.0 && *s <= f32::MAX as f64)
            {
                if t > 0.0 {
                    progress.positions.insert(url.to_owned(), t as f32);
                } else {
                    progress.unplayed.insert(url.to_owned());
                }
            } else {
                return Err("Invalid episode position".into());
            }
        }
    }
    let expected = portable(&out, &progress);
    if rows.keys().any(|k| {
        podcast_key(k) && !matches!(k.as_str(), "groups" | "imports") && !expected.contains_key(k)
    }) {
        return Err("An item has the wrong identity. No changes were applied.".into());
    }
    validate(&out)?;
    Ok((out, progress))
}

pub fn validate(c: &Collection) -> Result<(), String> {
    let items = &c.items;
    let exists = |item: &Item| match item {
        Item::Show(feed) => c.show(feed).is_some(),
        _ => items.contains(item),
    };
    if items
        .clips
        .iter()
        .any(|clip| !clip.range.is_valid() || items.episode(&clip.episode).is_none())
        || items.notes.iter().any(|note| !exists(&note.target.item()))
        || c.episode_favorites
            .iter()
            .any(|k| items.episode(k).is_none())
        || items
            .lists
            .iter()
            .flat_map(|l| &l.members)
            .chain(&c.imported_items)
            .any(|i| !exists(i))
    {
        return Err("A saved item has a missing source. No changes were applied.".into());
    }
    Ok(())
}
