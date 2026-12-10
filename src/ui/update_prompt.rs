// ------------------------------------------------------------
// Module: update_prompt
// Purpose: Update status, release notes, and installation controls.
// ------------------------------------------------------------

use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, opaque, row, scrollable, space, text};
use iced::{Background, Color, Element, Length, Theme};

use crate::app::{Message, Updater};
use crate::config;
use crate::theme::{self, AppPalette};

// ------------------------------------------------------------
// Function: layer
// Purpose: Centers the update dialog with its actions below the scrollable details.
// ------------------------------------------------------------
pub fn layer(updater: &Updater, palette: AppPalette) -> Element<'_, Message> {
    let status = if updater.preparing {
        "Preparing the update…".to_owned()
    } else if updater.checking {
        "Checking for updates…".to_owned()
    } else if updater.error.is_some() {
        "The update could not be installed.".to_owned()
    } else if updater.check_error.is_some() {
        "Update check failed.".to_owned()
    } else if let Some(offer) = &updater.offer {
        if offer.source_version.is_empty() || offer.source_version == config::VERSION {
            "An updated build is available.".to_owned()
        } else {
            format!("Version {} is available.", offer.source_version)
        }
    } else if updater.checked {
        "Soundkeep is up to date.".to_owned()
    } else {
        "Check for a newer build in your project folder.".to_owned()
    };

    let mut details = column![text(status).size(16).color(palette.text)].spacing(8);
    if let Some(error) = updater.error.as_ref().or(updater.check_error.as_ref()) {
        details = details.push(
            text(error)
                .size(13)
                .color(palette.danger)
                .wrapping(Wrapping::WordOrGlyph),
        );
    }
    if let Some(offer) = &updater.offer {
        let notes = offer.notes.trim();
        if !notes.is_empty() {
            details = details.push(
                column![
                    text("What’s new").size(13).color(palette.muted),
                    text(notes)
                        .size(14)
                        .color(palette.text)
                        .wrapping(Wrapping::WordOrGlyph),
                ]
                .spacing(4),
            );
        }
    }
    let busy = updater.preparing || updater.checking;
    let mut actions = row![
        button(
            text("Check now")
                .size(13)
                .color(if busy { palette.muted } else { palette.text })
        )
        .padding([7, 10])
        .style(theme::secondary_button(palette))
        .on_press_maybe((!busy).then_some(Message::CheckForUpdates)),
        space::horizontal(),
        button(text("Close").size(13))
            .padding([7, 10])
            .style(theme::quiet_button(palette))
            .on_press(Message::CloseUpdates)
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    if updater.offer.is_some() {
        actions = actions.push(
            button(text("Update and restart").size(13))
                .padding([7, 12])
                .style(theme::primary_button(palette))
                .on_press_maybe((!busy).then_some(Message::InstallUpdate)),
        );
    }
    let body = column![
        column![
            text("Soundkeep updates").size(20).color(palette.text),
            text(format!("Installed version · v{}", config::VERSION))
                .size(12)
                .color(palette.muted),
        ]
        .spacing(3),
        container(scrollable(
            container(details).padding(iced::Padding::ZERO.right(12))
        ))
        .max_height(250)
        .width(Length::Fill),
        actions,
    ]
    .spacing(16);
    let card = container(body)
        .padding(20)
        .width(460)
        .style(theme::surface_panel(palette));
    opaque(
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::Alignment::Center)
            .align_y(iced::Alignment::Center)
            .padding(24)
            .style(scrim),
    )
    .into()
}

pub(super) fn scrim(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.55,
        })),
        ..Default::default()
    }
}
