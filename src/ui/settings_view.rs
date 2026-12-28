// ------------------------------------------------------------
// Module: settings_view
// Purpose: Playback controls, favorite podcast transfers, and
//          Podcast Index credentials.
// ------------------------------------------------------------

use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, pick_list, row, text, text_input};
use iced::{Element, Length};

use crate::app::{FavoritesTransferAction, Message, PodcastMessage, SettingsTab, State};
use crate::config;
use crate::podcast::{self, FavoriteItem, KeyStatus};
use crate::settings::SkipAmount;
use crate::theme::{self, AppPalette};

pub fn view(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let mut tabs = row![].spacing(4);
    for (tab, label) in [
        (SettingsTab::Playback, "Playback"),
        (SettingsTab::Favorites, "Favorites"),
        (SettingsTab::PodcastIndex, "Podcast Index"),
        (SettingsTab::Server, "Server"),
    ] {
        let entry = button(text(label).size(13))
            .padding([6, 12])
            .on_press(Message::SetSettingsTab(tab));
        tabs = tabs.push(if tab == state.settings_tab {
            entry.style(theme::primary_button(palette))
        } else {
            entry.style(theme::quiet_button(palette))
        });
    }
    let section = match state.settings_tab {
        SettingsTab::Playback => playback(state, palette),
        SettingsTab::Favorites => favorites(state, palette),
        SettingsTab::PodcastIndex => podcast_index(state, palette),
        SettingsTab::Server => state.server_view(palette),
    };
    let card = container(section)
        .padding(16)
        .width(Length::Fill)
        .max_width(520)
        .style(theme::surface_panel(palette));
    column![tabs, super::list_scroll(card)]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn favorites(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let collection = &state.podcasts.collection;
    let shows = collection.favorites.len();
    let groups = collection
        .groups
        .iter()
        .filter(|item| matches!(item, FavoriteItem::Group { .. }))
        .count();
    let show_label = if shows == 1 { "show" } else { "shows" };
    let group_label = if groups == 1 { "group" } else { "groups" };
    let available = !state.file_dialog_busy();
    let mut body = column![
        text("Favorite podcasts").size(20).color(palette.text),
        text(format!("{shows} favorite {show_label} · {groups} {group_label}"))
            .size(14)
            .color(palette.text),
        text("Use a Soundkeep JSON file to transfer your favorite shows and their groups. Import adds new shows and keeps your existing favorites in place.")
            .size(13)
            .color(palette.muted),
        row![
            button(text("Export favorites…").size(13))
                .padding([8, 12])
                .style(theme::primary_button(palette))
                .on_press_maybe(available.then_some(Message::FavoritesTransfer(FavoritesTransferAction::Export))),
            button(text("Import favorites…").size(13))
                .padding([8, 12])
                .style(theme::primary_button(palette))
                .on_press_maybe(available.then_some(Message::FavoritesTransfer(FavoritesTransferAction::Import))),
        ]
        .spacing(8),
    ]
    .spacing(10);
    if let Some(status) = &state.favorites_transfer_status {
        body = body.push(
            text(status)
                .size(13)
                .color(palette.text)
                .wrapping(Wrapping::WordOrGlyph),
        );
    }
    body.into()
}

fn podcast_index(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let dirty = state.podcasts.key_input != state.podcasts.saved_key
        || state.podcasts.secret_input != state.podcasts.saved_secret;
    let mut body = column![
        text("Podcast Index").size(20).color(palette.text),
        status_badge(&state.podcasts.key_status, palette),
        text_input("API key", &state.podcasts.key_input)
            .on_input(|value| Message::Podcast(PodcastMessage::KeyChanged(value)))
            .padding(8),
        text_input("API secret", &state.podcasts.secret_input)
            .secure(true)
            .on_input(|value| Message::Podcast(PodcastMessage::SecretChanged(value)))
            .padding(8),
    ]
    .spacing(10)
    .width(Length::Fill);
    if dirty {
        body = body.push(text("Unsaved changes").size(12).color(palette.muted));
    }
    body = body.push(
        row![
            button(text("Save and check").size(13).color(palette.on_accent))
                .padding([8, 12])
                .style(theme::primary_button(palette))
                .on_press(Message::Podcast(PodcastMessage::SaveKeys)),
            button(text("Request a key").size(13).color(palette.text))
                .padding([8, 12])
                .style(theme::quiet_button(palette))
                .on_press(Message::Podcast(PodcastMessage::OpenSignup)),
        ]
        .spacing(8),
    );
    body = body.push(
        text("Request a key with your own email. Podcast Index emails the key and secret. Paste them here and press Save and check. Each person has their own key, and they turn away free inboxes such as Gmail.")
            .size(12)
            .color(palette.muted),
    );
    if podcast::using_environment() {
        body = body.push(
            text("Using PODCASTINDEX_API_KEY from the environment. That overrides the key saved here.")
                .size(12)
                .color(palette.muted),
        );
    }
    body = body.push(
        text("Stored in settings.json on this PC.")
            .size(12)
            .color(palette.muted),
    );
    body.into()
}

fn playback(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let choices: Vec<SkipAmount> = config::SKIP_CHOICES.into_iter().map(SkipAmount).collect();
    column![
        text("Skip intervals").size(20).color(palette.text),
        skip_row(
            "Rewind",
            choices.clone(),
            state.skip_back_secs,
            Message::SkipBackChanged,
            palette,
        ),
        skip_row(
            "Forward",
            choices,
            state.skip_forward_secs,
            Message::SkipForwardChanged,
            palette,
        ),
    ]
    .spacing(10)
    .width(Length::Fill)
    .into()
}

fn skip_row<'a>(
    label: &'a str,
    choices: Vec<SkipAmount>,
    secs: u32,
    on_select: impl Fn(SkipAmount) -> Message + 'a,
    palette: AppPalette,
) -> Element<'a, Message> {
    row![
        text(label).size(14).color(palette.text).width(Length::Fill),
        pick_list(choices, Some(SkipAmount(secs)), on_select).width(120),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .into()
}

fn status_badge(status: &KeyStatus, palette: AppPalette) -> Element<'_, Message> {
    let (label, color, detail) = match status {
        KeyStatus::Missing => ("No API key", palette.muted, None),
        KeyStatus::Unchecked => ("Saved, not checked yet", palette.muted, None),
        KeyStatus::Checking => ("Checking the key...", palette.muted, None),
        KeyStatus::Valid => ("Connected", palette.accent, None),
        KeyStatus::Rejected => ("Key rejected by Podcast Index", palette.danger, None),
        KeyStatus::Unreachable(message) => (
            "Could not reach Podcast Index",
            palette.danger,
            Some(message.as_str()),
        ),
    };
    let mut column = column![
        row![
            text("●").size(16).color(color),
            text(label).size(14).color(palette.text),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
    ]
    .spacing(4);
    if let Some(detail) = detail {
        column = column.push(text(detail).size(12).color(palette.muted));
    }
    column.into()
}
