use std::path::Path;

use iced::advanced::widget::{Id, Operation};
use iced::mouse::{self, Button, Cursor};
use iced::{Event, Font, Pixels, Point, Rectangle, Renderer, Size};
use iced_runtime::core::{clipboard, renderer::Headless};
use iced_runtime::{UserInterface, user_interface::Cache};

use crate::app::{FolderMessage, MenuTarget, Message, State};
use crate::library::FolderOrder;

type Window<'a> = UserInterface<'a, Message, iced::Theme, Renderer>;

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

impl Labels {
    fn collect(window: &mut Window<'_>, renderer: &Renderer) -> Self {
        let mut labels = Self::default();
        window.operate(renderer, &mut labels);
        labels
    }

    fn bounds(&self, needle: &str) -> Rectangle {
        self.0
            .iter()
            .find(|(label, _)| label == needle)
            .unwrap_or_else(|| panic!("Missing {needle} in {:?}", self.0))
            .1
    }

    fn center(&self, needle: &str) -> Point {
        self.bounds(needle).center()
    }
}

fn click(
    window: &mut Window<'_>,
    renderer: &mut Renderer,
    at: Point,
    button: Button,
) -> Vec<Message> {
    let mut messages = Vec::new();
    let _ = window.update(
        &[
            Event::Mouse(mouse::Event::ButtonPressed(button)),
            Event::Mouse(mouse::Event::ButtonReleased(button)),
        ],
        Cursor::Available(at),
        renderer,
        &mut clipboard::Null,
        &mut messages,
    );
    messages
}

pub(crate) fn folders_view_qa(state: &mut State, folder: &Path) {
    let mut renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let size = Size::new(780.0, 520.0);
    let viewport = Rectangle::with_size(size);
    let mut window = UserInterface::build(super::view(state), size, Cache::new(), &mut renderer);
    let labels = Labels::collect(&mut window, &renderer);
    for label in [
        "Folders",
        "Add all to queue",
        "01.wav",
        "Album",
        "Add folder",
    ] {
        assert!(
            labels.bounds(label).is_within(&viewport),
            "{label} is outside the minimum window"
        );
    }
    let name = folder.file_name().unwrap().to_string_lossy();
    let at = labels.center(&name);
    let opens_folder_menu = |messages: &[Message]| {
        messages.iter().any(|message| {
            matches!(message,
        Message::OpenMenu(MenuTarget::Folder(Some(path))) if path == folder)
        })
    };
    assert!(
        click(&mut window, &mut renderer, at, Button::Left)
            .iter()
            .any(|message| matches!(message,
        Message::Folder(FolderMessage::Toggle(path)) if path == folder))
    );
    assert!(opens_folder_menu(&click(
        &mut window,
        &mut renderer,
        at,
        Button::Right
    )));
    let more = labels
        .0
        .iter()
        .filter(|(label, _)| label == "⋯")
        .min_by(|a, b| {
            (a.1.center_y() - at.y)
                .abs()
                .total_cmp(&(b.1.center_y() - at.y).abs())
        })
        .expect("folder row has an actions button")
        .1
        .center();
    assert!(opens_folder_menu(&click(
        &mut window,
        &mut renderer,
        more,
        Button::Left
    )));
    drop(window);

    // Open at the bottom-right corner to exercise the menu's viewport clamp.
    state.cursor = Point::new(size.width - 1.0, size.height - 1.0);
    state.open_menu(MenuTarget::Folder(Some(folder.to_owned())));
    let mut window = UserInterface::build(super::view(state), size, Cache::new(), &mut renderer);
    let labels = Labels::collect(&mut window, &renderer);
    for label in [
        "Add in folder order",
        "Add with folders shuffled",
        "Add with tracks shuffled",
        "Remove from queue",
        "Forget folder",
    ] {
        assert!(
            labels.bounds(label).is_within(&viewport),
            "Menu item {label} is off-screen"
        );
    }
    let messages = click(
        &mut window,
        &mut renderer,
        labels.center("Add with folders shuffled"),
        Button::Left,
    );
    assert!(messages.iter().any(|message| matches!(message,
        Message::Folder(FolderMessage::Add { folder: Some(path), order: FolderOrder::ShuffleFolders }) if path == folder)));
    drop(window);
    state.menu = None;
}
