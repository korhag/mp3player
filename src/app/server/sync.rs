//! Convert the desktop's collection to portable, independently editable records.
//! Download paths never leave the device. Keep an acknowledged snapshot so
//! edits made while a request is in flight survive its response.
use crate::podcast::{Collection, Listening, reconcile};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type Rows = BTreeMap<String, Value>;

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub url: String,
    pub rev: u64,
    pub rows: Rows,
    #[serde(default)]
    pub music: super::music::Music,
}

fn strip_path(e: &mut Value) {
    if let Some(obj) = e.as_object_mut() {
        obj.remove("local_path");
    }
}

pub fn portable(c: &Collection, l: &Listening) -> Rows {
    let mut rows = Rows::new();
    if !c.groups.is_empty() {
        rows.insert("groups".into(), json!(c.groups));
    }
    for s in &c.favorites {
        let mut v = json!(s);
        for e in v["episodes"].as_array_mut().unwrap() {
            strip_path(e);
        }
        rows.insert(format!("fav:{}", s.feed_url), v);
    }
    for s in &c.items.shows {
        rows.insert(format!("show:{}", s.feed_url), json!(s));
    }
    for e in &c.items.episodes {
        let mut v = json!(e);
        strip_path(&mut v);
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

fn apply(rows: &mut Rows, key: &str, v: &Value) {
    if v.is_null() {
        rows.remove(key);
    } else {
        rows.insert(key.to_owned(), v.clone());
    }
}
fn delta(before: &Rows, after: &Rows) -> Vec<Value> {
    let mut changes = Vec::new();
    for (key, value) in after {
        if before.get(key) != Some(value) {
            changes.push(json!({"key":key,"value":value}));
        }
    }
    for key in before.keys() {
        if !after.contains_key(key) {
            // Other devices may still reference an episode after a local prune.
            if key.starts_with("show:") || key.starts_with("episode:") {
                continue;
            }
            changes.push(json!({"key":key,"value":null}));
        }
    }
    changes
}
pub fn payload(before: &Snapshot, now: &Rows) -> Value {
    let changes = delta(&before.rows, now);
    let mut digest = Sha256::new();
    digest.update(before.rev.to_le_bytes());
    digest.update(serde_json::to_vec(&changes).unwrap());
    json!({"since":before.rev,"changes":changes,"batch":format!("{:x}",digest.finalize())})
}

pub fn merged(
    c: &Collection,
    l: &Listening,
    sent: &Rows,
    result: &Value,
) -> Result<(Collection, Listening, Rows, u64), String> {
    let rev = result["rev"].as_u64().ok_or("Invalid revision")?;
    let mut synced = sent.clone();
    for row in result["changes"].as_array().ok_or("Invalid response")? {
        apply(
            &mut synced,
            row["key"].as_str().ok_or("Missing key")?,
            &row["value"],
        );
    }
    let mut rows = synced.clone();
    for change in delta(sent, &portable(c, l)) {
        if change["key"]
            .as_str()
            .is_some_and(|k| k.starts_with("playlist:"))
        {
            continue;
        }
        apply(&mut rows, change["key"].as_str().unwrap(), &change["value"]);
    }
    let mut data = json!(c);
    let mut progress = Listening::default();
    for (prefix, field) in [
        ("fav:", "favorites"),
        ("star:", "episode_favorites"),
        ("episode:", "episodes"),
        ("show:", "shows"),
        ("note:", "notes"),
        ("clip:", "clips"),
        ("list:", "lists"),
    ] {
        let values = Value::Array(
            rows.iter()
                .filter(|(k, _)| k.starts_with(prefix))
                .map(|(_, v)| v.clone())
                .collect(),
        );
        if field == "favorites" || field == "episode_favorites" {
            data[field] = values;
        } else {
            data["items"][field] = values;
        }
    }
    data["groups"] = rows.get("groups").cloned().unwrap_or_else(|| json!([]));
    let mut out: Collection = serde_json::from_value(data).map_err(|e| e.to_string())?;
    out.groups = reconcile(out.groups, &out.favorites);
    let mut paths = BTreeMap::new();
    for s in &c.favorites {
        for e in &s.episodes {
            if let Some(p) = &e.local_path {
                paths.insert(e.audio_url.clone(), p.clone());
            }
        }
    }
    for source in &c.items.episodes {
        if let Some(p) = &source.episode.local_path {
            paths.insert(source.episode.audio_url.clone(), p.clone());
        }
    }
    for e in out
        .favorites
        .iter_mut()
        .flat_map(|s| &mut s.episodes)
        .chain(out.items.episodes.iter_mut().map(|s| &mut s.episode))
    {
        e.local_path = paths.get(&e.audio_url).cloned();
    }
    for (key, value) in &rows {
        if let Some(url) = key.strip_prefix("progress:") {
            if value["played"] == true {
                progress.played.insert(url.to_owned());
            } else if let Some(t) = value["seconds"].as_f64() {
                progress.positions.insert(url.to_owned(), t as f32);
            }
        }
    }
    Ok((out, progress, synced, rev))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merge_keeps_paths_and_new_edits() {
        let mut c = Collection::default();
        c.favorites.push(serde_json::from_value(json!({"title":"One","author":"Host","feed_url":"https://feed","episodes":[{"guid":"a","audio_url":"https://episode","title":"Track","duration_secs":90,"local_path":"/private/track"}]})).unwrap());
        let mut l = Listening::default();
        let sent = portable(&c, &l);
        assert!(
            !payload(&Snapshot::default(), &sent)
                .to_string()
                .contains("private")
        );
        l.played.insert("https://episode".into());
        let result = json!({"rev":2,"changes":[{"key":"progress:https://episode","value":{"played":false,"seconds":30}}]});
        let (c, l, _, _) = merged(&c, &l, &sent, &result).unwrap();
        assert!(c.favorites[0].episodes[0].local_path.is_some());
        assert!(l.played.contains("https://episode"));
    }
}
