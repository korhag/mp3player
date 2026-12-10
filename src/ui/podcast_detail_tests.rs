use std::collections::HashMap;

use iced::advanced::widget::{Id, Operation};
use iced::mouse::{self, Button, Cursor};
use iced::{Event, Font, Pixels, Rectangle, Renderer, Size, Task};
use iced_runtime::core::{clipboard, renderer::Headless};
use iced_runtime::{UserInterface, user_interface::Cache};

use crate::app::{Message, PodcastMessage, State};
use crate::podcast::{Episode, Show};

#[derive(Default)]
struct Labels(HashMap<String, Rectangle>);

impl Operation for Labels {
    fn traverse(&mut self, children: &mut dyn FnMut(&mut dyn Operation)) {
        children(self);
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.0.insert(text.to_owned(), bounds);
    }
}

pub(crate) fn podcast_detail_qa(
    state: &mut State,
    update: fn(&mut State, Message) -> Task<Message>,
) {
    let description = concat!(
        "Recordists visit a different neighborhood every week, exploring the places where people ",
        "work and live. This season follows the sounds of the waterfront from the first ferry of ",
        "the morning to the last trip home. Listen along with the boat crews, fishmongers, and ",
        "harbor pilots who know every pier by ear."
    );
    let feed = "https://example.org/sounds.xml";
    state.podcasts.collection.favorites.push(Show {
        feed_url: feed.into(),
        title: "Sounds of the City".into(),
        author: "City Radio".into(),
        image_url: None,
        description: description.into(),
        episodes: vec![Episode {
            guid: "first-ferry".into(),
            title: "The first ferry".into(),
            audio_url: "https://example.org/ferry.mp3".into(),
            duration_secs: 1800,
            published_secs: None,
            local_path: None,
        }],
    });
    state.podcasts.selected = Some(feed.into());
    let mut renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut inspect = |state: &mut State, width: f32, click: Option<&str>| {
        let size = Size::new(width, 460.0);
        let pane = super::podcasts_view::detail_pane(state, state.theme_id.palette());
        let mut window = UserInterface::build(pane, size, Cache::new(), &mut renderer);
        let mut labels = Labels::default();
        window.operate(&renderer, &mut labels);
        let mut messages = Vec::new();
        if let Some(label) = click {
            let bounds = labels.0[label];
            assert!(bounds.is_within(&Rectangle::with_size(size)));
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
            assert_eq!(
                messages.len(),
                1,
                "clicking {label} should send one message"
            );
        }
        drop(window);
        for message in messages {
            let _ = update(state, message);
        }
        labels.0
    };

    let wide = inspect(state, 800.0, None);
    assert!(!wide.contains_key("Show more"));
    assert!(wide.contains_key(description));
    assert_eq!(
        wide["Add to list…"].center_y(),
        wide["Remove from favorites"].center_y()
    );

    let collapsed = inspect(state, 245.0, Some("Show more"));
    assert!(!collapsed.contains_key("Show less"));
    let preview_height = collapsed[description].height;
    assert_eq!(preview_height, 54.0);
    let expanded = inspect(state, 245.0, Some("Show less"));
    assert!(expanded.contains_key(description));
    assert!(expanded[description].height > preview_height);
    assert!(!expanded.contains_key("Show more"));
    assert!(expanded["The first ferry"].is_within(&Rectangle::with_size(Size::new(245.0, 460.0))));
    inspect(state, 245.0, Some("Show more"));
    let next_feed = "https://example.org/field-recordings.xml";
    let mut next_show = state.podcasts.selected_show().unwrap().clone();
    next_show.feed_url = next_feed.into();
    state.podcasts.results.push(next_show);
    let _ = update(
        state,
        Message::Podcast(PodcastMessage::OpenShow(next_feed.into())),
    );
    let next = inspect(state, 245.0, None);
    assert!(next.contains_key("Show more"));
    assert!(!next.contains_key("Show less"));

    for short in ["A show about sound.", ""] {
        state.podcasts.results[0].description = short.into();
        let labels = inspect(state, 245.0, None);
        assert!(!labels.contains_key("Show more"));
        assert!(!labels.contains_key("Show less"));
    }
}
