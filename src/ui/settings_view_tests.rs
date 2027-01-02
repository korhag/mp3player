use iced::advanced::widget::{Id, Operation};
use iced::mouse::{self, Button, Cursor};
use iced::{Event, Font, Pixels, Rectangle, Renderer, Size};
use iced_runtime::core::{clipboard, renderer::Headless};
use iced_runtime::{UserInterface, user_interface::Cache};

use crate::app::{FavoritesTransferAction, Message, PodcastMessage, SettingsTab, State, Tab};

#[derive(Default)]
struct Labels(Vec<(String, Rectangle)>);

impl Operation for Labels {
    fn traverse(&mut self, children: &mut dyn FnMut(&mut dyn Operation)) {
        children(self);
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.0.push((text.into(), bounds));
    }
}

pub(crate) fn settings_view_qa(state: &mut State) {
    let mut renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let size = Size::new(780.0, 520.0);
    let viewport = Rectangle::with_size(size);
    let version = format!("v{}", crate::config::VERSION);
    let mut click = |state: &State, label: &str| {
        let mut window =
            UserInterface::build(super::view(state), size, Cache::new(), &mut renderer);
        let mut labels = Labels::default();
        window.operate(&renderer, &mut labels);
        let bounds = |needle: &str| {
            labels
                .0
                .iter()
                .find(|(label, _)| label == needle)
                .unwrap_or_else(|| panic!("Missing {needle}"))
                .1
        };
        for label in [label, "Vol", &version] {
            assert!(
                bounds(label).is_within(&viewport),
                "{label} is outside the minimum window"
            );
        }
        assert!(bounds(label).center_y() < bounds("Vol").center_y());

        let mut messages = Vec::new();
        let _ = window.update(
            &[
                Event::Mouse(mouse::Event::ButtonPressed(Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(Button::Left)),
            ],
            Cursor::Available(bounds(label).center()),
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        messages
    };

    let tab = state.tab;
    let settings_tab = state.settings_tab;
    let busy = state.favorites_transfer_busy;
    state.tab = Tab::Settings;
    state.settings_tab = SettingsTab::Playback;
    assert!(
        click(state, "Favorites")
            .iter()
            .any(|message| matches!(message, Message::SetSettingsTab(SettingsTab::Favorites)))
    );
    assert!(
        click(state, "Podcast Index")
            .iter()
            .any(|message| matches!(message, Message::SetSettingsTab(SettingsTab::PodcastIndex)))
    );

    state.settings_tab = SettingsTab::Favorites;
    state.favorites_transfer_busy = false;
    assert!(
        click(state, "Export favorites…")
            .iter()
            .any(|message| matches!(
                message,
                Message::FavoritesTransfer(FavoritesTransferAction::Export)
            ))
    );
    assert!(
        click(state, "Import favorites…")
            .iter()
            .any(|message| matches!(
                message,
                Message::FavoritesTransfer(FavoritesTransferAction::Import)
            ))
    );
    state.favorites_transfer_busy = true;
    assert!(
        click(state, "Import favorites…")
            .iter()
            .all(|message| !matches!(message, Message::FavoritesTransfer(_)))
    );

    state.settings_tab = SettingsTab::PodcastIndex;
    assert!(
        click(state, "Save and check")
            .iter()
            .any(|message| matches!(message, Message::Podcast(PodcastMessage::SaveKeys)))
    );

    let key_status = std::mem::replace(
        &mut state.podcasts.key_status,
        crate::podcast::KeyStatus::Missing,
    );
    use crate::podcast::KeyStatus;
    for (status, label) in [
        (KeyStatus::Missing, "Not configured"),
        (KeyStatus::Checking, "Verifying"),
        (KeyStatus::Valid, "✓"),
        (KeyStatus::Valid, "Connected"),
        (KeyStatus::Rejected, "Connection failed"),
    ] {
        state.podcasts.key_status = status;
        let _ = click(state, label);
    }
    state.podcasts.key_status = KeyStatus::Missing;
    state.tab = Tab::Podcasts;
    assert!(
        click(state, "Open settings")
            .iter()
            .any(|message| matches!(message, Message::SetSettingsTab(SettingsTab::PodcastIndex)))
    );

    state.podcasts.key_status = key_status;
    state.favorites_transfer_busy = busy;
    state.settings_tab = settings_tab;
    state.tab = tab;
}

pub(crate) fn server_review_qa(state: &State) {
    let mut renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let size = Size::new(780.0, 520.0);
    let viewport = Rectangle::with_size(size);
    let mut window = UserInterface::build(super::view(state), size, Cache::new(), &mut renderer);
    let mut labels = Labels::default();
    window.operate(&renderer, &mut labels);
    for needle in [
        "Sync with Server",
        "Sound design",
        "This device · Audio",
        "Server · Music",
        "Keep local group",
        "Keep server group",
        "Review later",
        "Apply changes",
    ] {
        let bounds = labels
            .0
            .iter()
            .find(|(label, _)| label == needle)
            .unwrap_or_else(|| panic!("Missing {needle}"))
            .1;
        assert!(
            bounds.is_within(&viewport),
            "{needle} is outside the minimum window"
        );
    }
}
