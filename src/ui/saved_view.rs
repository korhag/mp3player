use iced::widget::text::Wrapping;
use iced::widget::{
    button, checkbox, column, container, opaque, row, text, text_editor, text_input, tooltip,
};
use iced::{Alignment, Element, Length};

use crate::app::{
    ClipField, DeleteSaved, Message, PodcastMessage, SavedDialog, SavedMessage, SavedSection,
    State, TransferAction, saved_item_text,
};
use crate::audio::Snapshot;
use crate::podcast::{EpisodeKey, Item, NoteTarget};
use crate::theme::{self, AppPalette};
use crate::util::format_clip_time;

use super::icons::{self, icon};

const SECTIONS: [(SavedSection, &str); 5] = [
    (SavedSection::All, "All saved"),
    (SavedSection::FavoriteShows, "Favorite shows"),
    (SavedSection::FavoriteEpisodes, "Favorite episodes"),
    (SavedSection::Clips, "Clips"),
    (SavedSection::Notes, "Notes"),
];

pub fn view(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let section = state.saved.section;
    let collection = &state.podcasts.collection;
    let mut nav = column![].spacing(3);
    for (target, name) in SECTIONS {
        nav = nav.push(section_button(name, target, section, palette));
    }
    nav = nav.push(text("Lists").size(12).color(palette.muted));
    for list in &collection.items.lists {
        nav = nav.push(section_button(
            &list.name,
            SavedSection::List(list.id),
            section,
            palette,
        ));
    }
    let sidebar = container(
        column![
            super::list_scroll(nav),
            action(
                "New list…",
                Some(SavedMessage::AddToList(Vec::new())),
                palette
            ),
        ]
        .spacing(10),
    )
    .padding(10)
    .width(164)
    .height(Length::Fill)
    .style(theme::surface_panel(palette));

    let items = state.saved.visible_items(collection);
    let chosen = items
        .iter()
        .filter(|item| state.saved.selected.contains(*item))
        .cloned()
        .collect::<Vec<_>>();
    let all_selected = !items.is_empty() && chosen.len() == items.len();
    let mut selection_bar = row![
        action(
            if all_selected {
                "Clear selection"
            } else {
                "Select all"
            },
            (!items.is_empty()).then_some(SavedMessage::SelectVisible),
            palette
        ),
        action(
            "Add selected to list…",
            (!chosen.is_empty()).then_some(SavedMessage::AddToList(chosen.clone())),
            palette
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    if !chosen.is_empty() {
        selection_bar = selection_bar.push(
            text(format!("{} selected", chosen.len()))
                .size(12)
                .color(palette.muted),
        );
    }
    if let SavedSection::List(id) = section {
        selection_bar = selection_bar
            .push(action(
                "Rename list…",
                Some(SavedMessage::RenameList(id)),
                palette,
            ))
            .push(action(
                "Delete list…",
                Some(SavedMessage::Delete(DeleteSaved::List(id))),
                palette,
            ));
    }
    let busy = state.file_dialog_busy();
    let file_actions = row![
        action(
            "Export JSON…",
            (!busy).then_some(SavedMessage::Transfer(TransferAction::Export)),
            palette
        ),
        action(
            "Append to JSON…",
            (!busy).then_some(SavedMessage::Transfer(TransferAction::Append)),
            palette
        ),
        action(
            "Import JSON…",
            (!busy).then_some(SavedMessage::Transfer(TransferAction::Import)),
            palette
        ),
    ]
    .spacing(5);

    let mut rows = column![].spacing(4);
    if items.is_empty() {
        let empty = if !state.saved.search.trim().is_empty() {
            "No saved items match this search."
        } else {
            match section {
                SavedSection::All => "Star an episode, save a clip, or add a note to get started.",
                SavedSection::FavoriteShows => "Star a show in Podcasts to find it here.",
                SavedSection::FavoriteEpisodes => "Star an episode in Podcasts to find it here.",
                SavedSection::Clips => "Mark a start and end while listening to save a clip.",
                SavedSection::Notes => "Add a note to an episode or a clip to find it here.",
                SavedSection::List(_) => "Use Add to list on a saved item to put it here.",
            }
        };
        rows = rows.push(
            text(empty)
                .size(14)
                .color(palette.muted)
                .wrapping(Wrapping::WordOrGlyph),
        );
    }
    for item in items {
        rows = rows.push(item_row(state, item, palette));
    }
    let mut body = column![
        text_input("Search saved items", &state.saved.search)
            .on_input(|search| Message::Saved(SavedMessage::Search(search)))
            .padding(7),
        file_actions,
        selection_bar,
    ]
    .spacing(7);
    if let Some(error) = &state.podcasts.collection_error {
        body = body.push(
            text(error)
                .size(12)
                .color(palette.danger)
                .wrapping(Wrapping::WordOrGlyph),
        );
    }
    let main = container(body.push(super::list_scroll(rows)))
        .padding(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::surface_panel(palette));
    row![sidebar, main].spacing(12).height(Length::Fill).into()
}

fn section_button<'a>(
    name: &'a str,
    target: SavedSection,
    active: SavedSection,
    palette: AppPalette,
) -> Element<'a, Message> {
    let content = text(name).size(13).wrapping(Wrapping::WordOrGlyph);
    let entry = button(content)
        .width(Length::Fill)
        .padding([5, 8])
        .on_press(Message::Saved(SavedMessage::Section(target)));
    if target == active {
        entry.style(theme::primary_button(palette)).into()
    } else {
        entry.style(theme::quiet_button(palette)).into()
    }
}

fn item_row(state: &State, item: Item, palette: AppPalette) -> Element<'_, Message> {
    let collection = &state.podcasts.collection;
    let Some((title, detail)) = saved_item_text(collection, &item) else {
        return column![].into();
    };
    let selected = state.saved.selected.contains(&item);
    let checkbox_item = item.clone();
    let selection = checkbox(selected).size(16).on_toggle(move |checked| {
        Message::Saved(SavedMessage::Select(checkbox_item.clone(), checked))
    });
    let (kind, verb) = match item {
        Item::Show(_) => ("Show", "Open"),
        Item::Episode(_) => ("Episode", "Play"),
        Item::Clip(_) => ("Clip", "Play clip"),
        Item::Note(_) => ("Note", "Edit note…"),
    };
    let mut actions = row![
        action(verb, Some(SavedMessage::Open(item.clone())), palette),
        action(
            "Add to list…",
            Some(SavedMessage::AddToList(vec![item.clone()])),
            palette
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    match &item {
        Item::Show(feed) => {
            let favorite = state.podcasts.is_favorite(feed);
            actions = actions.push(
                button(
                    text(if favorite { "Unstar show" } else { "Star show" })
                        .size(12)
                        .color(palette.text),
                )
                .padding([4, 8])
                .style(theme::quiet_button(palette))
                .on_press(Message::Podcast(PodcastMessage::ToggleFavorite(
                    feed.clone(),
                ))),
            );
        }
        Item::Episode(key) => {
            actions = actions
                .push(episode_star(
                    key.clone(),
                    collection.episode_favorites.contains(key),
                    palette,
                ))
                .push(action(
                    "Add note…",
                    Some(SavedMessage::NewNote(NoteTarget::Episode(key.clone()))),
                    palette,
                ))
                .push(action(
                    "New clip…",
                    Some(SavedMessage::NewClip(key.clone())),
                    palette,
                ));
        }
        Item::Clip(id) => {
            actions = actions
                .push(action(
                    "Edit clip…",
                    Some(SavedMessage::EditClip(*id)),
                    palette,
                ))
                .push(action(
                    "Add note…",
                    Some(SavedMessage::NewNote(NoteTarget::Clip(*id))),
                    palette,
                ))
                .push(action(
                    "Export MP3…",
                    (!state.file_dialog_busy()).then_some(SavedMessage::ExportMp3(*id)),
                    palette,
                ))
                .push(action(
                    "Delete…",
                    Some(SavedMessage::Delete(DeleteSaved::Clip(*id))),
                    palette,
                ));
        }
        Item::Note(id) => {
            actions = actions.push(action(
                "Delete…",
                Some(SavedMessage::Delete(DeleteSaved::Note(*id))),
                palette,
            ))
        }
    }
    if let SavedSection::List(id) = state.saved.section {
        actions = actions.push(action(
            "Remove from list",
            Some(SavedMessage::RemoveFromList { list: id, item }),
            palette,
        ));
    }
    let metadata = if detail.is_empty() {
        kind.to_string()
    } else {
        format!("{kind} · {detail}")
    };
    container(
        row![
            selection,
            column![
                text(excerpt(title, 160))
                    .size(14)
                    .color(palette.text)
                    .wrapping(Wrapping::WordOrGlyph),
                text(metadata)
                    .size(12)
                    .color(palette.muted)
                    .wrapping(Wrapping::WordOrGlyph),
                actions,
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([4, 8])
    .width(Length::Fill)
    .style(theme::episode_row(palette, false, selected))
    .into()
}

fn excerpt(value: &str, limit: usize) -> String {
    let mut characters = value.chars();
    let mut short: String = characters
        .by_ref()
        .take(limit)
        .map(|character| {
            if character.is_whitespace() {
                ' '
            } else {
                character
            }
        })
        .collect();
    if characters.next().is_some() {
        short.push('…');
    }
    short
}

pub(super) fn episode_star(
    key: EpisodeKey,
    favorite: bool,
    palette: AppPalette,
) -> Element<'static, Message> {
    let (glyph, color, label) = if favorite {
        (
            &icons::STAR_FILLED,
            palette.accent,
            "Remove episode from favorites",
        )
    } else {
        (&icons::STAR, palette.muted, "Favorite episode")
    };
    tooltip(
        button(icon(glyph, color, 14.0))
            .padding(3)
            .style(theme::quiet_button(palette))
            .on_press(Message::Saved(SavedMessage::ToggleEpisode(key))),
        text(label).size(12),
        tooltip::Position::Top,
    )
    .into()
}

pub(super) fn clip_controls<'a>(
    state: &'a State,
    snapshot: &Snapshot,
    palette: AppPalette,
) -> Option<Element<'a, Message>> {
    if state.saved.playback.is_some() {
        return Some(action(
            "Close clip",
            Some(SavedMessage::CloseClipPlayback),
            palette,
        ));
    }
    let episode = state.markable_episode(snapshot)?;
    if let Some(mark) = state
        .saved
        .mark
        .as_ref()
        .filter(|mark| &mark.episode == episode)
    {
        Some(
            row![
                text(format!(
                    "Start marked at {}",
                    format_clip_time(mark.start_ms)
                ))
                .size(12)
                .color(palette.muted),
                action("Mark end", Some(SavedMessage::MarkEnd), palette),
                action("Cancel mark", Some(SavedMessage::CancelMark), palette),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into(),
        )
    } else {
        Some(action("Mark start", Some(SavedMessage::MarkStart), palette))
    }
}

pub(super) fn dialog<'a>(state: &'a State, palette: AppPalette) -> Element<'a, Message> {
    let Some(dialog) = &state.saved.dialog else {
        return column![].into();
    };
    let mut body = column![].spacing(10).width(Length::Fill);
    let cancel = || action("Cancel", Some(SavedMessage::CancelDialog), palette);
    match dialog {
        SavedDialog::Import {
            summary, conflicts, ..
        } => {
            body = body
                .push(title("Import JSON", palette))
                .push(text(summary).size(14));
            if !conflicts.is_empty() {
                let values = conflicts.iter().fold(column![].spacing(8), |items, value| {
                    items.push(text(value).size(13).wrapping(Wrapping::WordOrGlyph))
                });
                body = body
                    .push(text("Both versions of these edits will be kept.").size(13))
                    .push(container(iced::widget::scrollable(values)).max_height(180));
            }
            body = body
                .push(text("Soundkeep will back up your metadata first.").size(13))
                .push(
                    row![
                        primary("Import", Some(SavedMessage::ConfirmImport), palette),
                        cancel()
                    ]
                    .spacing(6),
                );
        }
        SavedDialog::ListPicker { items, name } => {
            body = body.push(title(
                if items.is_empty() {
                    "New list"
                } else {
                    "Add to list"
                },
                palette,
            ));
            if !items.is_empty() && !state.podcasts.collection.items.lists.is_empty() {
                let lists = state.podcasts.collection.items.lists.iter().fold(
                    column![].spacing(4),
                    |rows, list| {
                        rows.push(
                            button(text(&list.name).size(14).wrapping(Wrapping::WordOrGlyph))
                                .width(Length::Fill)
                                .padding([6, 8])
                                .style(theme::quiet_button(palette))
                                .on_press(Message::Saved(SavedMessage::AddToExistingList(list.id))),
                        )
                    },
                );
                body = body.push(
                    container(iced::widget::scrollable(lists).height(Length::Shrink))
                        .max_height(180),
                );
            }
            body = body
                .push(
                    text_input("New list name", name)
                        .padding(8)
                        .on_input(|name| Message::Saved(SavedMessage::ListName(name)))
                        .on_submit(Message::Saved(SavedMessage::CreateList)),
                )
                .push(
                    row![
                        primary("Create list", Some(SavedMessage::CreateList), palette),
                        cancel()
                    ]
                    .spacing(6),
                );
        }
        SavedDialog::RenameList { name, .. } => {
            body = body
                .push(title("Rename list", palette))
                .push(
                    text_input("List name", name)
                        .padding(8)
                        .on_input(|name| Message::Saved(SavedMessage::ListName(name)))
                        .on_submit(Message::Saved(SavedMessage::SaveListName)),
                )
                .push(
                    row![
                        primary("Save name", Some(SavedMessage::SaveListName), palette),
                        cancel()
                    ]
                    .spacing(6),
                );
        }
        SavedDialog::Note {
            id,
            target,
            text: content,
        } => {
            body = body.push(title(
                if id.is_some() {
                    "Edit note"
                } else {
                    "Add note"
                },
                palette,
            ));
            let title = match target {
                NoteTarget::Episode(key) => state
                    .podcasts
                    .find_episode(key)
                    .map(|(_, episode)| episode.title.as_str()),
                NoteTarget::Clip(id) => state
                    .podcasts
                    .collection
                    .items
                    .clip(*id)
                    .map(|clip| clip.title.as_str()),
            };
            if let Some(title) = title {
                body = body.push(text(excerpt(title, 130)).size(13).color(palette.muted));
            }
            body = body.push(note_editor(content, "Write a note…", 150)).push(
                row![
                    primary("Save note", Some(SavedMessage::SaveNote), palette),
                    cancel()
                ]
                .spacing(6),
            );
        }
        SavedDialog::Clip(draft) => {
            body = body.push(title(
                if draft.id.is_some() {
                    "Edit clip"
                } else {
                    "New clip"
                },
                palette,
            ));
            if let Some((_, episode)) = state.podcasts.find_episode(&draft.episode) {
                body = body.push(
                    text(excerpt(&episode.title, 130))
                        .size(13)
                        .color(palette.muted),
                );
            }
            let time_field = |label, field, value: &'a str| {
                column![
                    text(label).size(12).color(palette.muted),
                    text_input("0:00.000", value)
                        .padding(7)
                        .on_input(move |value| Message::Saved(SavedMessage::ClipFieldChanged(
                            field, value
                        ))),
                ]
                .spacing(3)
                .width(Length::Fill)
            };
            body = body
                .push(
                    text_input("Clip name", &draft.title)
                        .padding(8)
                        .on_input(|value| {
                            Message::Saved(SavedMessage::ClipFieldChanged(ClipField::Title, value))
                        }),
                )
                .push(
                    row![
                        time_field("Start", ClipField::Start, &draft.start),
                        time_field("End", ClipField::End, &draft.end)
                    ]
                    .spacing(8),
                );
            if draft.id.is_none() {
                body = body.push(note_editor(&draft.note, "Add a note (optional)", 100));
            }
            body = body.push(
                row![
                    primary(
                        "Save clip",
                        Some(SavedMessage::SaveClip { export: false }),
                        palette
                    ),
                    action(
                        "Save clip and export MP3…",
                        (!state.file_dialog_busy())
                            .then_some(SavedMessage::SaveClip { export: true }),
                        palette
                    ),
                    cancel(),
                ]
                .spacing(6),
            );
        }
        SavedDialog::Delete(target) => {
            let (heading, explanation) = match target {
                DeleteSaved::Clip(_) => (
                    "Delete clip?",
                    "This removes the clip and its notes from Saved and your lists.",
                ),
                DeleteSaved::Note(_) => (
                    "Delete note?",
                    "This removes the note from Saved and your lists.",
                ),
                DeleteSaved::List(_) => {
                    ("Delete list?", "This removes the list and its memberships.")
                }
            };
            body = body
                .push(title(heading, palette))
                .push(
                    text(explanation)
                        .size(13)
                        .color(palette.text)
                        .wrapping(Wrapping::WordOrGlyph),
                )
                .push(
                    row![
                        button(text("Delete").size(13).color(palette.danger))
                            .padding([6, 10])
                            .style(theme::danger_button(palette))
                            .on_press(Message::Saved(SavedMessage::ConfirmDelete)),
                        cancel(),
                    ]
                    .spacing(6),
                );
        }
    }
    if !state.saved.dialog_error.is_empty() {
        body = body.push(
            text(&state.saved.dialog_error)
                .size(13)
                .color(palette.danger)
                .wrapping(Wrapping::WordOrGlyph),
        );
    }
    let card = container(body)
        .padding(18)
        .width(470)
        .style(theme::surface_panel(palette));
    opaque(
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .padding(18)
            .style(super::update_prompt::scrim),
    )
}

fn title(label: &str, palette: AppPalette) -> iced::widget::Text<'_> {
    text(label).size(19).color(palette.text)
}

fn note_editor<'a>(
    content: &'a text_editor::Content,
    hint: &'static str,
    height: u32,
) -> Element<'a, Message> {
    text_editor(content)
        .placeholder(hint)
        .height(height)
        .on_action(|action| Message::Saved(SavedMessage::WriteNote(action)))
        .into()
}

fn action<'a>(
    label: &'a str,
    message: Option<SavedMessage>,
    palette: AppPalette,
) -> Element<'a, Message> {
    button(text(label).size(12).color(if message.is_some() {
        palette.text
    } else {
        palette.muted
    }))
    .padding([4, 8])
    .style(theme::quiet_button(palette))
    .on_press_maybe(message.map(Message::Saved))
    .into()
}

fn primary<'a>(
    label: &'a str,
    message: Option<SavedMessage>,
    palette: AppPalette,
) -> Element<'a, Message> {
    button(text(label).size(13).color(palette.on_accent))
        .padding([6, 10])
        .style(theme::primary_button(palette))
        .on_press_maybe(message.map(Message::Saved))
        .into()
}
