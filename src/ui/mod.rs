// ------------------------------------------------------------
// Module: ui
// Purpose: Composes the minimal player layout.
// ------------------------------------------------------------

mod context_menu;
mod controls;
mod folder_counts;
mod folders_view;
#[cfg(test)]
mod folders_view_tests;
mod footer;
#[cfg(test)]
pub(crate) use folders_view_tests::{folders_view_click, folders_view_qa};
mod icons;
mod now_playing;
mod playlists_view;
#[cfg(test)]
mod podcast_detail_tests;
#[cfg(test)]
pub(crate) use podcast_detail_tests::podcast_detail_qa;
mod podcast_panes;
mod podcasts_view;
mod pointer;
mod queue_view;
mod saved_view;
mod settings_view;
#[cfg(test)]
mod settings_view_tests;
#[cfg(test)]
pub(crate) use settings_view_tests::{server_review_qa, settings_view_qa};
mod tabs;
mod update_prompt;
#[cfg(test)]
mod update_prompt_tests;
#[cfg(test)]
pub(crate) use update_prompt_tests::updates_view_qa;

use iced::widget::scrollable::Scrollbar;
use iced::widget::{column, container, scrollable, stack};
use iced::{Element, Length};

use crate::app::{Message, State, Tab};
use crate::theme;
pub(crate) use folder_counts::FolderCounts;

// ------------------------------------------------------------
// Function: view
// Purpose: Sidebar, queue, transport bar, and footer.
// ------------------------------------------------------------
pub fn view(state: &State) -> Element<'_, Message> {
    let palette = state.theme_id.palette();
    let body = match state.tab {
        Tab::Library => folders_view::library(state, palette),
        Tab::Podcasts => podcasts_view::view(state, palette),
        Tab::Saved => saved_view::view(state, palette),
        Tab::Settings => settings_view::view(state, palette),
    };

    let page = column![
        tabs::view(state.tab, state.theme_id, palette),
        body,
        controls::view(state, palette),
        footer::view(state, palette),
    ]
    .spacing(12)
    .padding(16);

    let page = container(page)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::app_background(palette));
    let mut layers = vec![page.into()];
    if state
        .podcasts
        .drag
        .as_ref()
        .is_some_and(|gesture| gesture.armed)
    {
        layers.push(podcasts_view::drag_ghost(state, palette));
    }
    if state.menu.is_some() {
        layers.push(context_menu::layer(state, palette));
    }
    if state.saved.dialog.is_some() {
        layers.push(saved_view::dialog(state, palette));
    }
    if let Some(dialog) = state.server_dialog(palette) {
        let card = container(dialog)
            .padding(18)
            .width(510)
            .style(theme::surface_panel(palette));
        layers.push(iced::widget::opaque(
            container(card)
                .center(Length::Fill)
                .padding(18)
                .style(update_prompt::scrim),
        ));
    }
    if state.updater.dialog_open {
        layers.push(update_prompt::layer(&state.updater, palette));
    }
    // The root stays a stack even when nothing floats over the page.
    // Swapping the page in as a plain container rebuilds every widget
    // under it, and the favorites list jumps back to the top.
    // The tracker sits outside the stack so the page tree never moves.
    pointer::tracker(stack(layers), state.podcasts.drag.is_some()).into()
}

// ------------------------------------------------------------
// Function: list_scroll
// Purpose: A vertical list whose scrollbar is reserved beside
//          the rows, so it cannot cover titles or buttons.
// ------------------------------------------------------------
pub fn list_scroll<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    scrollable(content)
        .direction(scrollable::Direction::Vertical(Scrollbar::new().spacing(6)))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
