//! The desktop keeps its M3U8 files local. A corresponding portable playlist
//! stores ordered content hashes only. A remote edit must not get overwritten by
//! the unchanged M3U8 on the next poll.
use super::{client, send, sync::Rows};
use crate::{
    config,
    library::{self, Track},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Music {
    revision: String,
    tracks: BTreeMap<String, Remote>,
    hashes: BTreeMap<PathBuf, Cached>,
    linked: BTreeMap<String, Link>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Remote {
    hash: String,
    title: String,
    artist: String,
    seconds: f64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Cached {
    bytes: u64,
    mtime: u128,
    hash: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Link {
    id: Uuid,
    tracks: Vec<String>,
}

fn stamp(path: &Path) -> Option<(u64, u128)> {
    let meta = path.metadata().ok()?;
    Some((
        meta.len(),
        meta.modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos(),
    ))
}
impl Music {
    pub(super) fn playlist_key(&self, name: &str) -> Option<String> {
        self.linked
            .get(name)
            .map(|item| format!("playlist:{}", item.id))
    }

    fn hash(&mut self, path: &Path) -> Option<String> {
        let (bytes, mtime) = stamp(path)?;
        if let Some(old) = self.hashes.get(path)
            && (old.bytes, old.mtime) == (bytes, mtime)
        {
            return Some(old.hash.clone());
        }
        let mut file = fs::File::open(path).ok()?;
        let mut h = Sha256::new();
        std::io::copy(&mut file, &mut h).ok()?;
        let hash = format!("{:x}", h.finalize());
        self.hashes.insert(
            path.to_owned(),
            Cached {
                bytes,
                mtime,
                hash: hash.clone(),
            },
        );
        Some(hash)
    }

    pub fn prepare(&mut self, url: &str, before: &Rows, now: &mut Rows) -> Result<(), String> {
        let http = client()?;
        let health = send(http.get(format!("{url}/api/v1/health")))?;
        let rev = health["library"].as_str().unwrap_or_default();
        if self.revision != rev || rev.is_empty() {
            let files: Vec<Remote> =
                serde_json::from_value(send(http.get(format!("{url}/api/v1/library")))?)
                    .map_err(|_| "Invalid music library")?;
            self.tracks = files.into_iter().map(|t| (t.hash.clone(), t)).collect();
            self.revision = rev.into();
        }
        self.collect(&config::playlist_dir(), before, now)
    }
    fn collect(&mut self, dir: &Path, before: &Rows, now: &mut Rows) -> Result<(), String> {
        now.extend(
            before
                .iter()
                .filter(|(k, _)| k.starts_with("playlist:"))
                .map(|(k, v)| (k.clone(), v.clone())),
        );
        let names: BTreeSet<String> = library::list(dir)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|e| e.name)
            .collect();
        let mut removed = self.linked.clone();
        removed.retain(|name, _| !names.contains(name));
        let mut used = BTreeSet::new();
        for name in names {
            let Ok(files) = library::load(dir, &name) else {
                continue;
            };
            used.extend(files.iter().cloned());
            let Some(tracks) = files
                .iter()
                .map(|path| self.hash(path))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            // Keep the last complete version until the user makes every file available.
            if tracks.is_empty() || tracks.iter().any(|h| !self.tracks.contains_key(h)) {
                continue;
            }
            let mut previous = self.linked.get(&name).cloned();
            if previous.as_ref().is_some_and(|l| l.tracks == tracks) {
                continue;
            }
            if previous.is_none()
                && let Some(old) = removed
                    .iter()
                    .find(|(_, l)| l.tracks == tracks)
                    .map(|(n, _)| n.clone())
            {
                previous = removed.remove(&old);
                self.linked.remove(&old);
            }
            // Stable even if the first reply is lost before the mappings are saved.
            let id = previous.map(|link| link.id).unwrap_or_else(|| {
                let digest = Sha256::digest(json!([name, tracks]).to_string().as_bytes());
                Uuid::from_bytes(digest[..16].try_into().unwrap())
            });
            let key = format!("playlist:{id}");
            let modified_ms = files_modified(dir, &name);
            now.insert(
                key,
                json!({"id":id,"name":name,"tracks":tracks,"modified_ms":modified_ms}),
            );
            self.linked.insert(name, Link { id, tracks });
        }
        self.hashes.retain(|path, _| used.contains(path));
        for (name, old) in removed {
            self.linked.remove(&name);
            now.remove(&format!("playlist:{}", old.id));
        }
        Ok(())
    }
    pub fn playback(&self, url: &str, list: &Value) -> Vec<Track> {
        let paths: BTreeMap<_, _> = self.hashes.iter().map(|(p, h)| (&h.hash, p)).collect();
        list["tracks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| {
                let t = self.tracks.get(id.as_str()?)?;
                if t.hash.len() != 64 || !t.hash.bytes().all(|ch| ch.is_ascii_hexdigit()) {
                    return None;
                }
                let mut track = Track::from_stream(
                    &t.title,
                    &t.artist,
                    &format!("{url}/api/v1/audio/{}", t.hash),
                    Duration::try_from_secs_f64(t.seconds).unwrap_or_default(),
                );
                if let Some(path) = paths.get(&t.hash) {
                    track.path = (*path).clone()
                }
                Some(track)
            })
            .collect()
    }
}
fn files_modified(dir: &Path, name: &str) -> u64 {
    let path = dir.join(format!("{}.m3u8", library::sanitize_name(name)));
    stamp(&path)
        .map(|(_, mtime)| (mtime / 1_000_000) as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hash_order_renames_and_remote_edits_survive_polls() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let path = dir.join("private.mp3");
        fs::write(&path, b"test").unwrap();
        let tracks = vec![Track::from_path(&path); 2];
        library::save(dir, "Local", &tracks).unwrap();
        let mut music = Music::default();
        let mut sent = Rows::new();
        music.collect(dir, &Rows::new(), &mut sent).unwrap();
        assert!(sent.is_empty());
        let hash = music.hash(&path).unwrap();
        music.tracks.insert(
            hash.clone(),
            Remote {
                hash: hash.clone(),
                title: "Test".into(),
                artist: "".into(),
                seconds: 3.0,
            },
        );
        music.collect(dir, &Rows::new(), &mut sent).unwrap();
        let (key, v) = sent.first_key_value().unwrap();
        let key = key.clone();
        assert_eq!(v["tracks"], json!([hash, hash]));
        assert!(!v.to_string().contains("private"));
        assert_eq!(music.playback("https://host", v)[0].path, path);
        sent.get_mut(&key).unwrap()["name"] = json!("Phone");
        let mut next = Rows::new();
        music.collect(dir, &sent, &mut next).unwrap();
        assert_eq!(next, sent);
        library::rename(dir, "Local", "Renamed").unwrap();
        let mut renamed = Rows::new();
        music.collect(dir, &next, &mut renamed).unwrap();
        assert_eq!(renamed[&key]["name"], "Renamed");
        library::delete(dir, "Renamed").unwrap();
        let mut deleted = Rows::new();
        music.collect(dir, &renamed, &mut deleted).unwrap();
        assert!(deleted.is_empty());
    }
}
