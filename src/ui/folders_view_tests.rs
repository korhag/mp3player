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

fn row_dot(labels: &Labels, row: &str) -> Point {
    let row_center = labels.center(row);
    let more = labels
        .0
        .iter()
        .filter(|(label, _)| label == "⋯")
        .min_by(|a, b| {
            (a.1.center_y() - row_center.y)
                .abs()
                .total_cmp(&(b.1.center_y() - row_center.y).abs())
        })
        .expect("folder row has an actions button")
        .1
        .center();
    Point::new(more.x - 36.0, more.y)
}

pub(crate) fn folders_view_click(state: &State, label: &str, dot: bool) -> Vec<Message> {
    let mut renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let size = Size::new(780.0, 520.0);
    let mut window = UserInterface::build(super::view(state), size, Cache::new(), &mut renderer);
    let labels = Labels::collect(&mut window, &renderer);
    let at = if dot {
        row_dot(&labels, label)
    } else {
        labels.center(label)
    };
    click(&mut window, &mut renderer, at, Button::Left)
        .into_iter()
        .filter(|message| matches!(message, Message::Folder(_)))
        .collect()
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
    let theme = crate::theme::iced_theme(state.theme_id);
    let palette = state.theme_id.palette();
    let mut window = UserInterface::build(super::view(state), size, Cache::new(), &mut renderer);
    let labels = Labels::collect(&mut window, &renderer);
    for label in [
        "Folders",
        "All folders",
        "Expand all",
        "Collapse all",
        "Add all to queue",
        "Remove all from queue",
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
    let dot = row_dot(&labels, &name);
    assert!(Rectangle::new(dot, Size::new(1.0, 1.0)).is_within(&viewport));
    assert!(click(&mut window, &mut renderer, dot, Button::Left)
        .iter()
        .any(|message| matches!(message,
            Message::Folder(FolderMessage::Add { folder: Some(path), order: FolderOrder::InOrder }) if path == folder
        )));
    let mut messages = Vec::new();
    let cursor = Cursor::Available(dot);
    let _ = window.update(
        &[Event::Mouse(mouse::Event::CursorMoved { position: dot })],
        cursor,
        &mut renderer,
        &mut clipboard::Null,
        &mut messages,
    );
    let style = iced_runtime::core::renderer::Style {
        text_color: palette.text,
    };
    window.draw(&mut renderer, &theme, &style, cursor);
    let before_tooltip = renderer.screenshot(Size::new(780, 520), 1.0, palette.background);
    std::thread::sleep(std::time::Duration::from_millis(450));
    let _ = window.update(
        &[Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        ))],
        cursor,
        &mut renderer,
        &mut clipboard::Null,
        &mut messages,
    );
    window.draw(&mut renderer, &theme, &style, cursor);
    let after_tooltip = renderer.screenshot(Size::new(780, 520), 1.0, palette.background);
    assert_ne!(
        before_tooltip, after_tooltip,
        "Queue tooltip did not appear"
    );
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
