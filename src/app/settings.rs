use std::path::PathBuf;

use iced::Task;

use crate::config;
use crate::podcast::{FavoritesImportCounts, FavoritesTransfer};

use super::{Message, State, Tab};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Playback,
    Favorites,
    PodcastIndex,
    Server,
}

#[derive(Debug, Clone, Copy)]
pub enum FavoritesTransferAction {
    Export,
    Import,
}

impl State {
    pub(super) fn open_settings(&mut self, tab: SettingsTab) {
        self.menu = None;
        self.settings_tab = tab;
        if self.tab != Tab::Settings {
            self.tab = Tab::Settings;
            self.persist();
        }
    }

    pub(crate) fn file_dialog_busy(&self) -> bool {
        self.favorites_transfer_busy || self.saved.transfer_busy || self.saved.mp3_busy
    }

    pub(super) fn transfer_favorites(&mut self, action: FavoritesTransferAction) -> Task<Message> {
        if self.file_dialog_busy() {
            return Task::none();
        }
        self.favorites_transfer_busy = true;
        self.favorites_transfer_status = None;
        match action {
            FavoritesTransferAction::Export => {
                let transfer = self.podcasts.collection.export_favorites();
                let protected_paths = [
                    config::settings_path(),
                    config::collection_path(),
                    config::favorites_path(),
                    config::favorite_groups_path(),
                    config::layout_path(),
                    config::positions_path(),
                ];
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let path = favorites_dialog()
                                .set_file_name("soundkeep-favorites.json")
                                .save_file();
                            path.map(|path| export_favorites(&transfer, path, &protected_paths))
                                .transpose()
                        })
                        .await
                        .map_err(|error| format!("Could not export favorites. {error}"))?
                    },
                    Message::FavoritesExportFinished,
                )
            }
            FavoritesTransferAction::Import => Task::perform(
                async {
                    tokio::task::spawn_blocking(|| {
                        favorites_dialog()
                            .pick_file()
                            .map(|path| {
                                FavoritesTransfer::read(&path)
                                    .map_err(|error| format!("Could not import favorites. {error}"))
                            })
                            .transpose()
                    })
                    .await
                    .map_err(|error| format!("Could not import favorites. {error}"))?
                },
                Message::FavoritesImportFinished,
            ),
        }
    }

    pub(super) fn finish_favorites_export(&mut self, result: Result<Option<PathBuf>, String>) {
        self.favorites_transfer_busy = false;
        self.favorites_transfer_status = match result {
            Ok(Some(path)) => Some(format!("Exported favorites to {}.", path.display())),
            Ok(None) => None,
            Err(error) => Some(error),
        };
    }

    pub(super) fn finish_favorites_import(
        &mut self,
        result: Result<Option<FavoritesTransfer>, String>,
    ) {
        self.favorites_transfer_busy = false;
        let transfer = match result {
            Ok(Some(transfer)) => transfer,
            Ok(None) => {
                self.favorites_transfer_status = None;
                return;
            }
            Err(error) => {
                self.favorites_transfer_status = Some(error);
                return;
            }
        };
        let mut collection = self.podcasts.collection.clone();
        let FavoritesImportCounts {
            added,
            existing,
            groups_added,
        } = collection.import_favorites(transfer);
        if added > 0 {
            if !self.commit_collection(collection) {
                self.favorites_transfer_status = Some(self.status.clone());
                return;
            }
            if self.podcasts.selected.is_none() {
                self.podcasts.selected = self
                    .podcasts
                    .collection
                    .favorites
                    .first()
                    .map(|show| show.feed_url.clone());
            }
        }
        let group_label = if groups_added == 1 { "group" } else { "groups" };
        self.favorites_transfer_status = Some(format!(
            "Imported favorites. {added} added, {existing} already present, {groups_added} {group_label} created."
        ));
    }
}

fn favorites_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("Soundkeep favorites", &["json"])
}

fn export_favorites(
    transfer: &FavoritesTransfer,
    mut path: PathBuf,
    protected_paths: &[PathBuf],
) -> Result<PathBuf, String> {
    if path.extension().is_none() {
        path.set_extension("json");
        if path.exists() {
            return Err(
                "A file with that name already exists. Select it by its full .json filename."
                    .to_string(),
            );
        }
    }
    let canonical_path = path.canonicalize().ok();
    let canonical_parent = path.parent().and_then(|parent| parent.canonicalize().ok());
    if protected_paths.iter().any(|protected| {
        let same_name =
            path.file_name()
                .zip(protected.file_name())
                .is_some_and(|(name, protected)| {
                    if cfg!(windows) {
                        name.eq_ignore_ascii_case(protected)
                    } else {
                        name == protected
                    }
                });
        (same_name
            && canonical_parent.as_ref().is_some_and(|parent| {
                protected
                    .parent()
                    .is_some_and(|p| p.canonicalize().is_ok_and(|p| p == *parent))
            }))
            || path == *protected
            || canonical_path
                .as_deref()
                .is_some_and(|path| protected.canonicalize().is_ok_and(|p| p == path))
    }) {
        return Err("Choose a separate file for the favorites export.".to_string());
    }
    transfer
        .write(&path)
        .map_err(|error| format!("Could not export favorites. {error}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use crate::app::update;
    use crate::podcast::{Collection, FavoriteItem, Show};
    use crate::settings::Settings;

    use super::*;

    fn favorites() -> FavoritesTransfer {
        let url = "https://example.com/feed.xml".to_string();
        let mut source = Collection::default();
        source.favorites.push(Show {
            feed_url: url.clone(),
            title: "Example show".into(),
            author: String::new(),
            image_url: None,
            description: String::new(),
            episodes: Vec::new(),
        });
        source.groups.push(FavoriteItem::Group {
            name: "News".into(),
            collapsed: true,
            shows: vec![url],
        });
        source.export_favorites()
    }

    #[test]
    fn settings_tabs_work_at_minimum_size_and_remember_navigation() {
        config::with_test_data(|_| {
            let mut state = State::from_settings(&Settings::default());
            assert_eq!(state.settings_tab, SettingsTab::Playback);
            let _ = update(&mut state, Message::SetSettingsTab(SettingsTab::Favorites));
            assert_eq!(state.tab, Tab::Settings);
            let _ = update(&mut state, Message::SetTab(Tab::Library));
            let _ = update(&mut state, Message::SetTab(Tab::Settings));
            assert_eq!(state.settings_tab, SettingsTab::Favorites);
            crate::ui::settings_view_qa(&mut state);
        });
    }

    #[test]
    fn favorites_import_persists_and_cancellation_releases_dialog() {
        config::with_test_data(|directory| {
            let mut state = State::from_settings(&Settings::default());
            let path = directory.join("favorites.json");
            favorites().write(&path).unwrap();
            let transfer = FavoritesTransfer::read(&path).unwrap();
            state.favorites_transfer_busy = true;
            let _ = update(
                &mut state,
                Message::FavoritesImportFinished(Ok(Some(transfer))),
            );
            assert!(!state.file_dialog_busy());
            let (saved, error) = Collection::load();
            assert!(error.is_none());
            assert_eq!(saved.favorites.len(), 1);
            assert_eq!(saved.groups, state.podcasts.collection.groups);
            assert!(
                state
                    .favorites_transfer_status
                    .as_deref()
                    .unwrap()
                    .contains("1 added")
            );

            state.favorites_transfer_busy = true;
            let _ = update(&mut state, Message::FavoritesImportFinished(Ok(None)));
            assert!(!state.file_dialog_busy());
            assert!(state.favorites_transfer_status.is_none());
            assert_eq!(state.podcasts.collection.favorites, saved.favorites);
            assert_eq!(state.podcasts.collection.groups, saved.groups);

            state.favorites_transfer_busy = true;
            let _ = update(&mut state, Message::FavoritesExportFinished(Ok(None)));
            assert!(!state.file_dialog_busy());
            assert!(state.favorites_transfer_status.is_none());
        });
    }

    #[test]
    fn favorites_import_leaves_state_intact_when_collection_cannot_be_saved() {
        config::with_test_data(|_| {
            let mut state = State::from_settings(&Settings::default());
            std::fs::create_dir_all(config::collection_path()).unwrap();
            state.favorites_transfer_busy = true;
            let _ = update(
                &mut state,
                Message::FavoritesImportFinished(Ok(Some(favorites()))),
            );
            assert!(!state.file_dialog_busy());
            assert!(state.podcasts.collection.favorites.is_empty());
            assert!(state.podcasts.collection.groups.is_empty());
            assert!(state.podcasts.selected.is_none());
            assert!(
                state
                    .favorites_transfer_status
                    .as_deref()
                    .unwrap()
                    .starts_with("Could not save the podcast collection")
            );
            assert!(config::collection_path().is_dir());
        });
    }

    #[test]
    fn favorites_export_protects_collection_and_writes_selected_file() {
        config::with_test_data(|directory| {
            let active = config::collection_path();
            let protected = [active.clone()];
            let transfer = favorites();
            std::fs::create_dir_all(active.parent().unwrap()).unwrap();
            assert!(export_favorites(&transfer, active.clone(), &protected).is_err());
            assert!(!active.exists());
            if cfg!(windows) {
                assert!(
                    export_favorites(
                        &transfer,
                        active.with_file_name("COLLECTION.JSON"),
                        &protected
                    )
                    .is_err()
                );
            }

            let path = export_favorites(&transfer, directory.join("transfer"), &protected).unwrap();
            assert_eq!(path, directory.join("transfer.json"));
            assert!(FavoritesTransfer::read(&path).is_ok());
            assert!(export_favorites(&transfer, directory.join("transfer"), &protected).is_err());
        });
    }
}
