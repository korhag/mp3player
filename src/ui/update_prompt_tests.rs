use std::collections::HashMap;

use iced::advanced::widget::{Id, Operation};
use iced::mouse::{self, Button, Cursor};
use iced::{Event, Font, Pixels, Rectangle, Renderer, Size};
use iced_runtime::core::{clipboard, renderer::Headless};
use iced_runtime::{UserInterface, user_interface::Cache};

use crate::app::{Message, PodcastMessage, State};
use crate::config;
use crate::update::Offer;

#[derive(Default)]
struct Labels(HashMap<String, Rectangle>);

impl Operation for Labels {
    fn traverse(&mut self, children: &mut dyn FnMut(&mut dyn Operation)) {
        children(self);
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, value: &str) {
        self.0.insert(value.to_owned(), bounds);
    }
}

pub(crate) fn updates_view_qa(state: &mut State) {
    let mut renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let size = Size::new(780.0, 520.0);
    let mut click = |state: &State, label: &str| {
        let mut window =
            UserInterface::build(super::view(state), size, Cache::new(), &mut renderer);
        let mut labels = Labels::default();
        window.operate(&renderer, &mut labels);
        let bounds = labels
            .0
            .get(label)
            .unwrap_or_else(|| panic!("Missing {label}"));
        assert!(
            bounds.is_within(&Rectangle::with_size(size)),
            "{label} is off-screen"
        );
        let mut messages = Vec::new();
        let _ = window.update(
            &[
                Event::Mouse(mouse::Event::ButtonPressed(Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(Button::Left)),
            ],
            Cursor::Available(bounds.center()),
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        messages.retain(|message| {
            !matches!(
                message,
                Message::CursorMoved(_) | Message::Podcast(PodcastMessage::DragReleased)
            )
        });
        (labels.0, messages)
    };

    let version = format!("v{}", config::VERSION);
    state.updater.checked = true;
    let (labels, messages) = click(state, &version);
    assert!(matches!(messages.as_slice(), [Message::OpenUpdates]));
    assert!(!labels.contains_key("Check now"));

    state.updater.dialog_open = true;
    let (labels, messages) = click(state, "Check now");
    assert!(labels.contains_key("Soundkeep is up to date."));
    assert!(matches!(messages.as_slice(), [Message::CheckForUpdates]));
    assert!(!labels.contains_key("Update and restart"));
    state.updater.check_error = Some("Could not read the project folder.".into());
    let (labels, messages) = click(state, "Check now");
    assert!(labels.contains_key("Could not read the project folder."));
    assert!(matches!(messages.as_slice(), [Message::CheckForUpdates]));

    state.updater.check_error = None;
    state.updater.dialog_open = false;
    let notes = "Updated podcast descriptions and controls.\n".repeat(60);
    state.updater.offer = Some(Offer {
        source_version: "1.2.3".into(),
        source_fingerprint: "example".into(),
        notes: notes.clone(),
    });
    let (labels, messages) = click(state, &format!("{version} · Update available"));
    assert!(matches!(messages.as_slice(), [Message::OpenUpdates]));
    assert!(!labels.contains_key("Update and restart"));

    state.updater.dialog_open = true;
    let (labels, messages) = click(state, "Update and restart");
    assert!(labels.contains_key("Version 1.2.3 is available."));
    assert!(labels.contains_key(notes.trim()));
    assert!(matches!(messages.as_slice(), [Message::InstallUpdate]));
    state.updater.preparing = true;
    let (labels, messages) = click(state, "Update and restart");
    assert!(labels.contains_key("Preparing the update…"));
    assert!(messages.is_empty());
    let (_, messages) = click(state, "Close");
    assert!(matches!(messages.as_slice(), [Message::CloseUpdates]));
    state.updater.preparing = false;
    state.updater.checking = true;
    let (labels, messages) = click(state, "Check now");
    assert!(labels.contains_key("Checking for updates…"));
    assert!(messages.is_empty());
}
