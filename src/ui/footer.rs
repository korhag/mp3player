// ------------------------------------------------------------
// Module: footer
// Purpose: Status line, application version, and theme picker.
// ------------------------------------------------------------

use iced::widget::{button, pick_list, row, text, tooltip};
use iced::{Element, Length};

use crate::app::{Message, State};
use crate::config;
use crate::theme::{self, AppPalette, ThemeId};

// ------------------------------------------------------------
// Function: view
// Purpose: Footer under the transport bar.
// ------------------------------------------------------------
pub fn view(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let version = format!("v{}", config::VERSION);
    let (label, color) = if state.updater.preparing {
        (format!("{version} · Preparing update…"), palette.accent)
    } else if state.updater.offer.is_some() {
        (format!("{version} · Update available"), palette.accent)
    } else {
        (version, palette.muted)
    };
    let version_control = button(text(label).size(12).color(color))
        .padding([4, 8])
        .style(theme::quiet_button(palette))
        .on_press(Message::OpenUpdates);
    row![
        text(&state.status)
            .size(12)
            .color(palette.muted)
            .width(Length::Fill),
        state.sync_notice().map(|message| {
            button(text(message).size(12))
                .style(theme::quiet_button(palette))
                .on_press(Message::SetSettingsTab(crate::app::SettingsTab::Server))
        }),
        tooltip(
            version_control,
            text("Soundkeep updates").size(12),
            tooltip::Position::Top
        )
        .style(theme::surface_panel(palette)),
        pick_list(ThemeId::ALL, Some(state.theme_id), Message::ThemeSelected).width(180),
    ]
    .spacing(12)
    .align_y(iced::Alignment::Center)
    .into()
}
