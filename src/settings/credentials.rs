//! The key and secret are one entry, so replacing a pair takes a single write.
//! The settings file may contain old credentials until a verified migration.
use super::Settings;
use keyring::{Entry, Error};

const UNAVAILABLE: &str = "Could not access the system credential store. Unlock it and try again.";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    Unavailable,
    MigrationPending,
}

impl Warning {
    pub fn message(self) -> &'static str {
        match self {
            Self::Unavailable => UNAVAILABLE,
            Self::MigrationPending => {
                "The old settings file still holds your credentials. Unlock the system credential store and retry Save and check."
            }
        }
    }
}

#[cfg(not(test))]
fn entry() -> Result<Entry, &'static str> {
    // Isolate the installed build, debug builds and separate profile directories.
    use sha2::{Digest, Sha256};
    let profile = Sha256::digest(crate::config::data_dir().as_os_str().as_encoded_bytes());
    Entry::new("Soundkeep.PodcastIndex", &format!("{profile:x}")).map_err(|_| UNAVAILABLE)
}

#[cfg(test)]
fn entry() -> Result<Entry, &'static str> {
    Ok(Entry::new_with_credential(Box::<
        keyring::mock::MockCredential,
    >::default()))
}

fn read(store: &Entry) -> Result<Option<(String, String)>, &'static str> {
    match store.get_password() {
        Ok(value) => serde_json::from_str(&value)
            .map(Some)
            .map_err(|_| UNAVAILABLE),
        Err(Error::NoEntry) => Ok(None),
        Err(_) => Err(UNAVAILABLE),
    }
}

fn write(store: &Entry, key: &str, secret: &str) -> Result<(), &'static str> {
    let pair = serde_json::to_string(&(key, secret)).map_err(|_| UNAVAILABLE)?;
    store.set_password(&pair).map_err(|_| UNAVAILABLE)?;
    if !read(store)?.is_some_and(|(k, s)| k == key && s == secret) {
        return Err(UNAVAILABLE);
    }
    Ok(())
}

pub fn save(key: &str, secret: &str) -> Result<(), &'static str> {
    write(&entry()?, key, secret)
}

pub fn forget() -> Result<(), &'static str> {
    match entry()?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(_) => Err(UNAVAILABLE),
    }
}

pub fn restore(settings: &mut Settings) -> Result<(), Warning> {
    let legacy =
        !settings.podcast_index_key.is_empty() || !settings.podcast_index_secret.is_empty();
    entry()
        .and_then(|store| restore_from(&store, settings))
        .map_err(|_| {
            if legacy {
                Warning::MigrationPending
            } else {
                Warning::Unavailable
            }
        })
}

fn restore_from(store: &Entry, settings: &mut Settings) -> Result<(), &'static str> {
    let key = &settings.podcast_index_key;
    let secret = &settings.podcast_index_secret;
    let saved = read(store)?;
    if key.is_empty() && secret.is_empty() {
        if let Some(pair) = saved {
            (settings.podcast_index_key, settings.podcast_index_secret) = pair;
        }
        return Ok(());
    }
    // A crash after the keychain write can leave the same pair in both places.
    // A different pair needs a deliberate Save and check or Forget action.
    if let Some((k, s)) = saved {
        if k != *key || s != *secret {
            return Err(Warning::MigrationPending.message());
        }
    } else {
        write(store, key, secret)?;
    }
    settings
        .save()
        .map_err(|_| Warning::MigrationPending.message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_preserves_the_old_file_until_secure_storage_succeeds() {
        crate::config::with_test_data(|_| {
            let path = crate::config::settings_path();
            let old = r#"{"podcast_index_key":"sample-key","podcast_index_secret":"sample-secret","shuffle":true}"#;
            std::fs::write(&path, old).unwrap();
            let mut settings = Settings::load();
            let store = entry().unwrap();
            let mock: &keyring::mock::MockCredential =
                store.get_credential().downcast_ref().unwrap();
            mock.set_error(Error::Invalid("store".into(), "locked".into()));
            assert!(restore_from(&store, &mut settings).is_err());
            settings.skip_back_secs = 30;
            settings.save_pending().unwrap();
            let pending = path.with_extension("pending.json");
            assert!(
                !std::fs::read_to_string(&pending)
                    .unwrap()
                    .contains("sample-")
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
            let mut settings = Settings::load();
            assert_eq!(settings.skip_back_secs, 30);
            restore_from(&store, &mut settings).unwrap();
            assert!(!pending.exists());
            let updated = std::fs::read_to_string(&path).unwrap();
            assert!(!updated.contains("sample-") && !updated.contains("podcast_index"));
            let mut next = Settings::load();
            assert!(next.shuffle && next.podcast_index_key.is_empty());
            restore_from(&store, &mut next).unwrap();
            assert_eq!(next.podcast_index_key, "sample-key");
            assert_eq!(next.podcast_index_secret, "sample-secret");
        });
    }
}
