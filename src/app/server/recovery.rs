//! Device-only checkpoints. These never enter a JSON export or a sync request.
//! Keep local download references so restoring a removed show works offline.
use super::{State, sync, write};
use crate::{
    config,
    podcast::{self, Collection, Listening},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

const SLOTS: u8 = 5;

#[derive(Serialize, Deserialize)]
struct Backup {
    collection: Collection,
    listening: Listening,
    // A prior cursor without its baseline would mistake a restored edit for
    // an unchanged record. Keep both, never credentials or music files.
    url: String,
    library: Option<String>,
    rev: u64,
    rows: sync::Rows,
}

fn slot(id: u8) -> PathBuf {
    config::data_dir()
        .join("metadata-backups")
        .join(format!("library-{id}.json"))
}

pub fn recent() -> Vec<(u8, u64)> {
    let mut entries: Vec<_> = (0..SLOTS)
        .filter_map(|id| {
            let time = fs::metadata(slot(id)).ok()?.modified().ok()?;
            Some((
                id,
                time.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64,
            ))
        })
        .collect();
    entries.sort_by_key(|&(_, time)| std::cmp::Reverse(time));
    entries
}

fn save(backup: &Backup) -> io::Result<()> {
    let entries = recent();
    let id = (0..SLOTS)
        .find(|i| entries.iter().all(|(n, _)| i != n))
        .unwrap_or_else(|| entries.last().unwrap().0);
    let path = slot(id);
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec(backup)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist(&path)?;
    if fs::read(&path)? != bytes {
        return Err(io::Error::other("Could not verify backup"));
    }
    let _: Backup = serde_json::from_slice(&bytes)?;
    Ok(())
}

impl State {
    pub(in crate::app) fn backup_metadata(&mut self) -> Result<(), String> {
        let saved = &self.server.saved;
        let backup = Backup {
            collection: self.podcasts.collection.clone(),
            listening: self.podcasts.listening.clone(),
            url: saved.url.clone(),
            library: saved.library.clone(),
            rev: saved.rev,
            rows: saved.rows.clone(),
        };
        save(&backup)
            .map_err(|e| format!("Nothing was changed. Could not back up metadata. {e}"))?;
        self.server.backups = recent();
        Ok(())
    }

    pub(super) fn restore_metadata(&mut self, id: u8) -> Result<(), String> {
        let backup: Backup =
            serde_json::from_slice(&fs::read(slot(id)).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        sync::validate(&backup.collection)?;
        self.backup_metadata()?;
        let mut saved = self.server.saved.clone();
        if saved.url == backup.url && saved.library == backup.library {
            saved.rev = backup.rev;
            saved.rows = backup.rows;
        }
        saved.flight = None;
        saved.pending = 0;
        saved.paused = true;
        write(&saved).map_err(|e| e.to_string())?;
        self.server.saved = saved;
        self.replace_metadata(backup.collection, backup.listening)?;
        self.podcasts.collection_error = None;
        self.server.status = "Metadata restored. Sync is paused until you review it.".into();
        Ok(())
    }

    pub(super) fn replace_metadata(
        &mut self,
        collection: Collection,
        listening: Listening,
    ) -> Result<(), String> {
        collection.save().map_err(|e| e.to_string())?;
        if let Err(e) = podcast::save_listening(&listening) {
            self.podcasts
                .collection
                .save()
                .map_err(|e| format!("Restore the previous metadata backup. {e}"))?;
            return Err(e.to_string());
        }
        self.podcasts.collection = collection;
        self.podcasts.listening = listening;
        if !self
            .podcasts
            .selected
            .as_ref()
            .is_some_and(|feed| self.podcasts.is_favorite(feed))
        {
            self.podcasts.selected = self
                .podcasts
                .collection
                .favorites
                .first()
                .map(|s| s.feed_url.clone());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checkpoints_rotate_without_touching_downloads_or_credentials() {
        config::with_test_data(|dir| {
            let audio = dir.join("download.mp3");
            fs::write(&audio, b"local").unwrap();
            let backup = Backup {
                collection: Collection::default(),
                listening: Listening::default(),
                url: String::new(),
                library: None,
                rev: 0,
                rows: sync::Rows::new(),
            };
            for _ in 0..SLOTS + 1 {
                save(&backup).unwrap();
            }
            assert_eq!(recent().len(), SLOTS as usize);
            let bytes = fs::read(slot(0)).unwrap();
            let restored: Backup = serde_json::from_slice(&bytes).unwrap();
            sync::validate(&restored.collection).unwrap();
            assert!(!String::from_utf8(bytes).unwrap().contains("secret"));
            assert_eq!(fs::read(&audio).unwrap(), b"local");
        });
    }
}
