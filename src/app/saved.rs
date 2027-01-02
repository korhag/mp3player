mod clip;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::Arc;

use iced::Task;
use iced::widget::text_editor;
use tempfile::TempPath;
use uuid::Uuid;

use crate::podcast::{
    Collection, EpisodeKey, Item, MergeCounts, Note, NoteTarget, SavedList, Transfer,
    modified_after,
};
use crate::util::format_clip_time;

use super::{Message, PodcastMessage, State, Tab};

pub use clip::ClipField;
use clip::{ClipDraft, ClipPlayback, Mark};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SavedSection {
    #[default]
    All,
    FavoriteShows,
    FavoriteEpisodes,
    Clips,
    Notes,
    List(Uuid),
}

#[derive(Debug, Clone, Copy)]
pub enum TransferAction {
    Export,
    Append,
    Import,
}

#[derive(Debug, Clone)]
pub enum DeleteSaved {
    Clip(Uuid),
    Note(Uuid),
    List(Uuid),
}

#[derive(Debug, Clone)]
pub enum SavedMessage {
    Section(SavedSection),
    Search(String),
    Select(Item, bool),
    SelectVisible,
    Open(Item),
    ToggleEpisode(EpisodeKey),
    AddToList(Vec<Item>),
    ListName(String),
    AddToExistingList(Uuid),
    CreateList,
    RenameList(Uuid),
    SaveListName,
    RemoveFromList {
        list: Uuid,
        item: Item,
    },
    NewNote(NoteTarget),
    EditNote(Uuid),
    WriteNote(text_editor::Action),
    SaveNote,
    Delete(DeleteSaved),
    ConfirmDelete,
    MarkStart,
    MarkEnd,
    CancelMark,
    NewClip(EpisodeKey),
    EditClip(Uuid),
    ClipFieldChanged(ClipField, String),
    SaveClip {
        export: bool,
    },
    ClipPrepared {
        ticket: Uuid,
        result: Result<Arc<TempPath>, String>,
    },
    CloseClipPlayback,
    ExportMp3(Uuid),
    Mp3Finished(Result<Option<String>, String>),
    Transfer(TransferAction),
    TransferFinished(Result<Option<String>, String>),
    ImportFinished(Result<Option<Box<Transfer>>, String>),
    ConfirmImport,
    CancelDialog,
}

#[derive(Default)]
pub(crate) struct SavedState {
    pub section: SavedSection,
    pub search: String,
    pub selected: HashSet<Item>,
    pub dialog: Option<Dialog>,
    pub dialog_error: String,
    pub mark: Option<Mark>,
    pub playback: Option<ClipPlayback>,
    pub transfer_busy: bool,
    pub mp3_busy: bool,
}

pub(crate) enum LocalImport {
    Saved(Box<Transfer>),
    Favorites(crate::podcast::FavoritesTransfer),
}

pub(crate) enum Dialog {
    Import {
        input: LocalImport,
        summary: String,
        conflicts: Vec<String>,
    },
    ListPicker {
        items: Vec<Item>,
        name: String,
    },
    RenameList {
        id: Uuid,
        name: String,
    },
    Note {
        id: Option<Uuid>,
        target: NoteTarget,
        text: text_editor::Content,
    },
    Clip(ClipDraft),
    Delete(DeleteSaved),
}

impl SavedState {
    pub fn visible_items(&self, collection: &Collection) -> Vec<Item> {
        let mut items = match self.section {
            SavedSection::All => collection.all_items(),
            SavedSection::FavoriteShows => collection.favorite_show_items(),
            SavedSection::FavoriteEpisodes => collection
                .episode_favorites
                .iter()
                .cloned()
                .map(Item::Episode)
                .collect(),
            SavedSection::Clips => collection
                .items
                .clips
                .iter()
                .map(|clip| Item::Clip(clip.id))
                .collect(),
            SavedSection::Notes => collection
                .items
                .notes
                .iter()
                .map(|note| Item::Note(note.id))
                .collect(),
            SavedSection::List(id) => collection
                .items
                .list(id)
                .map(|list| list.members.clone())
                .unwrap_or_default(),
        };
        let search = self.search.trim().to_lowercase();
        items.retain(|item| {
            item_text(collection, item).is_some_and(|(title, detail)| {
                search.is_empty() || title.to_lowercase().contains(&search)
                    || detail.to_lowercase().contains(&search)
                    || matches!(item, Item::Clip(id) if collection.items.notes.iter().any(|note|
                        note.target == NoteTarget::Clip(*id) && note.text.to_lowercase().contains(&search)))
            })
        });
        items
    }

    fn change_section(&mut self, section: SavedSection) {
        self.section = section;
        self.search.clear();
        self.selected.clear();
    }
}

pub(crate) fn item_text<'a>(collection: &'a Collection, item: &Item) -> Option<(&'a str, String)> {
    match item {
        Item::Show(feed) => {
            let show = collection.show(feed)?;
            Some((&show.title, show.author.clone()))
        }
        Item::Episode(key) => {
            let source = collection.items.episode(key)?;
            let show = collection.show(&key.feed_url)?;
            Some((&source.episode.title, show.title.clone()))
        }
        Item::Clip(id) => {
            let clip = collection.items.clip(*id)?;
            let source = collection.items.episode(&clip.episode)?;
            Some((
                &clip.title,
                format!(
                    "{} · {}–{}",
                    source.episode.title,
                    format_clip_time(clip.range.start_ms),
                    format_clip_time(clip.range.end_ms)
                ),
            ))
        }
        Item::Note(id) => {
            let note = collection.items.note(*id)?;
            let (title, _) = item_text(collection, &note.target.item())?;
            Some((&note.text, title.to_string()))
        }
    }
}

impl State {
    pub(crate) fn handle_saved(&mut self, message: SavedMessage) -> Task<Message> {
        self.menu = None;
        match message {
            SavedMessage::Section(section) => self.saved.change_section(section),
            SavedMessage::Search(search) => {
                self.saved.search = search;
                self.saved.selected.clear();
            }
            SavedMessage::Select(item, checked) => {
                if checked {
                    self.saved.selected.insert(item);
                } else {
                    self.saved.selected.remove(&item);
                }
            }
            SavedMessage::SelectVisible => {
                let items = self.saved.visible_items(&self.podcasts.collection);
                if !items.is_empty() && items.iter().all(|item| self.saved.selected.contains(item))
                {
                    self.saved.selected.clear();
                } else {
                    self.saved.selected = items.into_iter().collect();
                }
            }
            SavedMessage::Open(item) => return self.open_saved(item),
            SavedMessage::ToggleEpisode(key) => self.toggle_episode_favorite(&key),
            SavedMessage::AddToList(items) => self.open_saved_dialog(Dialog::ListPicker {
                items,
                name: String::new(),
            }),
            SavedMessage::ListName(value) => {
                if let Some(Dialog::ListPicker { name, .. } | Dialog::RenameList { name, .. }) =
                    &mut self.saved.dialog
                {
                    *name = value;
                }
            }
            SavedMessage::AddToExistingList(id) => self.add_to_list(Some(id)),
            SavedMessage::CreateList => self.add_to_list(None),
            SavedMessage::RenameList(id) => {
                if let Some(list) = self.podcasts.collection.items.list(id) {
                    self.open_saved_dialog(Dialog::RenameList {
                        id,
                        name: list.name.clone(),
                    });
                }
            }
            SavedMessage::SaveListName => self.rename_saved_list(),
            SavedMessage::RemoveFromList { list, item } => self.remove_from_saved_list(list, &item),
            SavedMessage::NewNote(target) => self.open_saved_dialog(Dialog::Note {
                id: None,
                target,
                text: text_editor::Content::new(),
            }),
            SavedMessage::EditNote(id) => {
                if let Some(note) = self.podcasts.collection.items.note(id) {
                    self.open_saved_dialog(Dialog::Note {
                        id: Some(id),
                        target: note.target.clone(),
                        text: text_editor::Content::with_text(&note.text),
                    });
                }
            }
            SavedMessage::WriteNote(action) => match &mut self.saved.dialog {
                Some(Dialog::Note { text, .. }) => text.perform(action),
                Some(Dialog::Clip(draft)) => draft.note.perform(action),
                _ => {}
            },
            SavedMessage::SaveNote => self.save_saved_note(),
            SavedMessage::Delete(target) => self.open_saved_dialog(Dialog::Delete(target)),
            SavedMessage::ConfirmDelete => self.delete_saved(),
            SavedMessage::MarkStart => self.mark_clip_start(),
            SavedMessage::MarkEnd => self.mark_clip_end(),
            SavedMessage::CancelMark => self.saved.mark = None,
            SavedMessage::NewClip(key) => self.open_clip_draft(key, None),
            SavedMessage::EditClip(id) => {
                if let Some(clip) = self.podcasts.collection.items.clip(id) {
                    self.open_clip_draft(clip.episode.clone(), Some(clip.clone()));
                }
            }
            SavedMessage::ClipFieldChanged(field, value) => {
                if let Some(Dialog::Clip(draft)) = &mut self.saved.dialog {
                    match field {
                        ClipField::Title => draft.title = value,
                        ClipField::Start => draft.start = value,
                        ClipField::End => draft.end = value,
                    }
                }
            }
            SavedMessage::SaveClip { export } => return self.save_clip(export),
            SavedMessage::ClipPrepared { ticket, result } => {
                self.finish_clip_preparation(ticket, result)
            }
            SavedMessage::CloseClipPlayback => {
                self.stop_playback();
                self.refresh_cover();
            }
            SavedMessage::ExportMp3(id) => return self.export_clip(id),
            SavedMessage::Mp3Finished(result) => {
                self.saved.mp3_busy = false;
                self.show_file_result(result);
            }
            SavedMessage::Transfer(action) => return self.transfer_saved(action),
            SavedMessage::TransferFinished(result) => {
                self.saved.transfer_busy = false;
                self.show_file_result(result);
            }
            SavedMessage::ImportFinished(result) => {
                self.saved.transfer_busy = false;
                match result {
                    Ok(Some(transfer)) => self.import_metadata(LocalImport::Saved(transfer), None),
                    Ok(None) => {}
                    Err(error) => self.status = error,
                }
            }
            SavedMessage::ConfirmImport => {
                if let Some(Dialog::Import {
                    input,
                    summary,
                    conflicts,
                }) = self.saved.dialog.take()
                {
                    self.import_metadata(input, Some((summary, conflicts)));
                }
            }
            SavedMessage::CancelDialog => self.saved.dialog = None,
        }
        Task::none()
    }

    fn open_saved(&mut self, item: Item) -> Task<Message> {
        match item {
            Item::Show(feed) => {
                self.tab = Tab::Podcasts;
                self.persist();
                self.podcast(PodcastMessage::OpenShow(feed))
            }
            Item::Episode(key) => self.play_episode(&key.feed_url, &key.guid, false, false),
            Item::Clip(id) => self.play_clip(id),
            Item::Note(id) => self.handle_saved(SavedMessage::EditNote(id)),
        }
    }

    fn open_saved_dialog(&mut self, dialog: Dialog) {
        self.saved.dialog = Some(dialog);
        self.saved.dialog_error.clear();
    }

    fn commit_saved_dialog(&mut self, collection: Collection, status: String) -> bool {
        if self.commit_collection(collection) {
            self.saved.dialog = None;
            self.status = status;
            true
        } else {
            self.saved.dialog_error = self.status.clone();
            false
        }
    }

    fn remember_item(&self, collection: &mut Collection, item: &Item) -> Option<Item> {
        match item {
            Item::Show(feed) => {
                collection.remember_show(self.podcasts.find_show(feed)?);
                Some(item.clone())
            }
            Item::Episode(key) => {
                let (show, episode) = self.podcasts.episode_for_playback(key)?;
                Some(Item::Episode(collection.remember_episode(show, episode)))
            }
            Item::Clip(_) | Item::Note(_) if collection.items.contains(item) => Some(item.clone()),
            _ => None,
        }
    }

    fn toggle_episode_favorite(&mut self, key: &EpisodeKey) {
        let mut collection = self.podcasts.collection.clone();
        let Some(Item::Episode(key)) =
            self.remember_item(&mut collection, &Item::Episode(key.clone()))
        else {
            return;
        };
        let status = if collection.episode_favorites.contains(&key) {
            collection.episode_favorites.retain(|saved| saved != &key);
            self.server.removed(
                &mut collection,
                format!("star:{}", serde_json::json!([key.feed_url, key.guid])),
            );
            collection.prune_sources();
            "Removed the episode from favorites."
        } else {
            collection.episode_favorites.insert(0, key);
            "Added the episode to favorites."
        };
        if self.commit_collection(collection) {
            self.status = status.to_string();
        }
    }

    fn add_to_list(&mut self, existing: Option<Uuid>) {
        let Some(Dialog::ListPicker { name, .. }) = &self.saved.dialog else {
            return;
        };
        let name = name.trim().to_string();
        if existing.is_none() && !self.valid_list_name(&name, None) {
            return;
        }
        let Some(Dialog::ListPicker { items, .. }) = &self.saved.dialog else {
            return;
        };
        let mut collection = self.podcasts.collection.clone();
        let id = existing.unwrap_or_else(Uuid::new_v4);
        let Some(members) = items
            .iter()
            .map(|item| self.remember_item(&mut collection, item))
            .collect::<Option<Vec<_>>>()
        else {
            self.saved.dialog_error =
                "Some of the selected items are no longer available.".to_string();
            return;
        };
        if existing.is_none() {
            collection.items.lists.push(SavedList {
                id,
                name,
                members: Vec::new(),
                modified_ms: modified_after(0),
            });
        }
        let Some(list) = collection.items.lists.iter_mut().find(|list| list.id == id) else {
            self.saved.dialog_error = "That list is no longer available.".to_string();
            return;
        };
        let before = list.members.len();
        for member in members {
            if !list.members.contains(&member) {
                list.members.push(member);
            }
        }
        let added = list.members.len() - before;
        let status = match (existing, added) {
            (None, 0) => format!("Created {}.", list.name),
            (Some(_), 0) => format!("Already in {}.", list.name),
            _ => format!("Added {added} to {}.", list.name),
        };
        if self.commit_saved_dialog(collection, status)
            && existing.is_none()
            && self.tab == Tab::Saved
        {
            self.saved.change_section(SavedSection::List(id));
        }
    }

    fn rename_saved_list(&mut self) {
        let Some(Dialog::RenameList { id, name }) = &self.saved.dialog else {
            return;
        };
        let (id, name) = (*id, name.trim().to_string());
        if !self.valid_list_name(&name, Some(id)) {
            return;
        }
        let mut collection = self.podcasts.collection.clone();
        if let Some(list) = collection.items.lists.iter_mut().find(|list| list.id == id) {
            list.name = name;
            list.modified_ms = modified_after(list.modified_ms);
            self.commit_saved_dialog(collection, "Renamed the list.".to_string());
        }
    }

    fn valid_list_name(&mut self, name: &str, except: Option<Uuid>) -> bool {
        if name.is_empty() {
            self.saved.dialog_error = "Enter a list name.".to_string();
            return false;
        }
        if self
            .podcasts
            .collection
            .items
            .lists
            .iter()
            .any(|list| Some(list.id) != except && list.name.to_lowercase() == name.to_lowercase())
        {
            self.saved.dialog_error = "A list already uses that name.".to_string();
            return false;
        }
        true
    }

    fn remove_from_saved_list(&mut self, id: Uuid, item: &Item) {
        let mut collection = self.podcasts.collection.clone();
        let Some(list) = collection.items.lists.iter_mut().find(|list| list.id == id) else {
            return;
        };
        list.members.retain(|member| member != item);
        collection.prune_sources();
        if self.commit_collection(collection) {
            self.saved.selected.remove(item);
            self.status = "Removed from the list.".to_string();
        }
    }

    fn save_saved_note(&mut self) {
        let Some(Dialog::Note { id, target, text }) = &self.saved.dialog else {
            return;
        };
        let body = text.text().trim_end().to_string();
        if body.trim().is_empty() {
            self.saved.dialog_error = "Write a note before saving.".to_string();
            return;
        }
        let mut collection = self.podcasts.collection.clone();
        let Some(parent) = self.remember_item(&mut collection, &target.item()) else {
            self.saved.dialog_error = "The note's source is no longer available.".to_string();
            return;
        };
        if let Some(note) = collection
            .items
            .notes
            .iter_mut()
            .find(|note| Some(note.id) == *id)
        {
            note.text = body;
            note.modified_ms = modified_after(note.modified_ms);
        } else {
            let target = match parent {
                Item::Episode(key) => NoteTarget::Episode(key),
                Item::Clip(id) => NoteTarget::Clip(id),
                _ => return,
            };
            collection.items.notes.insert(
                0,
                Note {
                    id: Uuid::new_v4(),
                    target,
                    text: body,
                    modified_ms: modified_after(0),
                },
            );
        }
        self.commit_saved_dialog(collection, "Saved the note.".to_string());
    }

    fn delete_saved(&mut self) {
        let Some(Dialog::Delete(target)) = &self.saved.dialog else {
            return;
        };
        let target = target.clone();
        let mut collection = self.podcasts.collection.clone();
        let mut removed = HashSet::new();
        match target {
            DeleteSaved::Clip(id) => {
                removed.insert(Item::Clip(id));
                collection.items.clips.retain(|clip| clip.id != id);
                collection.items.notes.retain(|note| {
                    if note.target == NoteTarget::Clip(id) {
                        removed.insert(Item::Note(note.id));
                        false
                    } else {
                        true
                    }
                });
            }
            DeleteSaved::Note(id) => {
                removed.insert(Item::Note(id));
                collection.items.notes.retain(|note| note.id != id);
            }
            DeleteSaved::List(id) => {
                self.server.removed(&mut collection, format!("list:{id}"));
                collection.items.lists.retain(|list| list.id != id);
            }
        }
        for item in &removed {
            let key = match item {
                Item::Clip(id) => format!("clip:{id}"),
                Item::Note(id) => format!("note:{id}"),
                _ => continue,
            };
            self.server.removed(&mut collection, key);
        }
        collection
            .imported_items
            .retain(|item| !removed.contains(item));
        for list in &mut collection.items.lists {
            list.members.retain(|item| !removed.contains(item));
        }
        collection.prune_sources();
        if self.commit_saved_dialog(collection, "Deleted the saved item.".to_string()) {
            self.saved.selected.retain(|item| !removed.contains(item));
            if matches!(target, DeleteSaved::List(id) if self.saved.section == SavedSection::List(id))
            {
                self.saved.change_section(SavedSection::All);
            }
        }
    }

    fn transfer_saved(&mut self, action: TransferAction) -> Task<Message> {
        if self.file_dialog_busy() {
            return Task::none();
        }
        self.saved.transfer_busy = true;
        if matches!(action, TransferAction::Import) {
            return Task::perform(
                async {
                    tokio::task::spawn_blocking(|| {
                        let path = json_dialog().pick_file();
                        path.map(|path| {
                            Transfer::read(&path)
                                .map(Box::new)
                                .map_err(|error| format!("Could not import the JSON file: {error}"))
                        })
                        .transpose()
                    })
                    .await
                    .map_err(|error| error.to_string())?
                },
                |result| Message::Saved(SavedMessage::ImportFinished(result)),
            );
        }

        let collection = &self.podcasts.collection;
        let mut selection = self.saved.visible_items(collection);
        let has_selection = selection
            .iter()
            .any(|item| self.saved.selected.contains(item));
        let entire_view = !has_selection && self.saved.search.trim().is_empty();
        if has_selection {
            selection.retain(|item| self.saved.selected.contains(item));
        }
        let (lists, primary_list) = match self.saved.section {
            SavedSection::All if entire_view => (
                collection.items.lists.iter().map(|list| list.id).collect(),
                None,
            ),
            SavedSection::List(id) if entire_view => (vec![id], Some(id)),
            _ => (Vec::new(), None),
        };
        let transfer = collection.export(selection, &lists, primary_list);
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || match action {
                    TransferAction::Export => {
                        let path = json_dialog()
                            .set_file_name("soundkeep-podcasts.json")
                            .save_file();
                        let Some(mut path) = path else {
                            return Ok(None);
                        };
                        if path.extension().is_none() {
                            path.set_extension("json");
                        }
                        let active_collection = crate::config::collection_path();
                        if path == active_collection
                            || path
                                .canonicalize()
                                .ok()
                                .zip(active_collection.canonicalize().ok())
                                .is_some_and(|(destination, collection)| destination == collection)
                        {
                            return Err(
                                "Choose an export file outside the active podcast collection."
                                    .to_string(),
                            );
                        }
                        transfer
                            .write(&path)
                            .map_err(|error| format!("Could not export JSON: {error}"))?;
                        Ok(Some(format!("Exported {}.", path.display())))
                    }
                    TransferAction::Append => {
                        let Some(path) = json_dialog().pick_file() else {
                            return Ok(None);
                        };
                        let counts = transfer
                            .append(&path)
                            .map_err(|error| format!("Could not append to JSON: {error}"))?;
                        Ok(Some(merge_status("Appended", counts)))
                    }
                    TransferAction::Import => unreachable!(),
                })
                .await
                .map_err(|error| error.to_string())?
            },
            |result| Message::Saved(SavedMessage::TransferFinished(result)),
        )
    }

    // Recompute on confirmation so a download or sync that finished while
    // the dialog was open cannot be overwritten by an old library clone.
    pub(super) fn import_metadata(
        &mut self,
        input: LocalImport,
        confirmed: Option<(String, Vec<String>)>,
    ) {
        let mut collection = self.podcasts.collection.clone();
        let (summary, conflicts, changed, status) = match &input {
            LocalImport::Saved(transfer) => {
                let conflicts = collection.conflicts(transfer);
                let counts = collection.import((**transfer).clone());
                (
                    format!(
                        "{} to add · {} to update · {} already present",
                        counts.added, counts.updated, counts.existing
                    ),
                    conflicts,
                    counts.added + counts.updated > 0,
                    merge_status("Imported", counts),
                )
            }
            LocalImport::Favorites(transfer) => {
                let counts: crate::podcast::FavoritesImportCounts =
                    collection.import_favorites(transfer.clone());
                (
                    format!(
                        "{} shows and {} groups to add · {} already present. Existing shows stay in their current groups.",
                        counts.added, counts.groups_added, counts.existing
                    ),
                    Vec::new(),
                    counts.added > 0,
                    format!(
                        "Imported favorites. {} added, {} already present, {} groups created.",
                        counts.added, counts.existing, counts.groups_added
                    ),
                )
            }
        };
        if changed
            && !confirmed.is_some_and(|(shown, notes)| shown == summary && notes == conflicts)
        {
            self.open_saved_dialog(Dialog::Import {
                input,
                summary,
                conflicts,
            });
            return;
        }
        let outcome = if !changed {
            status
        } else if let Err(error) = self.backup_metadata() {
            error
        } else if !self.commit_collection(collection) {
            self.status.clone()
        } else {
            if self.podcasts.selected.is_none() {
                self.podcasts.selected = self
                    .podcasts
                    .collection
                    .favorites
                    .first()
                    .map(|show| show.feed_url.clone());
            }
            status
        };
        match input {
            LocalImport::Saved(_) => self.status = outcome,
            LocalImport::Favorites(_) => self.favorites_transfer_status = Some(outcome),
        }
    }

    fn show_file_result(&mut self, result: Result<Option<String>, String>) {
        match result {
            Ok(Some(status)) | Err(status) => self.status = status,
            Ok(None) => {}
        }
    }
}

fn json_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("Soundkeep JSON", &["json"])
}

fn merge_status(action: &str, counts: MergeCounts) -> String {
    format!(
        "{action} · {} added · {} updated · {} already present",
        counts.added, counts.updated, counts.existing
    )
}
