// ------------------------------------------------------------
// Module: context_menu
// Purpose: A small menu drawn at the cursor. iced has no built-in
//          context menu, so this is a layer over the page.
// ------------------------------------------------------------

use iced::widget::{button, column, container, mouse_area, opaque, responsive, row, text};
use iced::{Element, Length};

use crate::app::{MenuTarget, Message, SavedMessage, State};
use crate::podcast::{EpisodeKey, Item, NoteTarget};
use crate::theme::{self, AppPalette};

pub fn layer<'a>(state: &'a State, palette: AppPalette) -> Element<'a, Message> {
    let Some(cursor) = state.menu.as_ref().map(|menu| menu.cursor) else {
        return column![].into();
    };
    responsive(move |size| {
        let entries = items(state);
        let width = 220.0;
        let height = 12.0 + 30.0 * entries.len() as f32;
        let x = cursor.x.clamp(0.0, (size.width - width).max(0.0));
        let y = cursor.y.clamp(0.0, (size.height - height).max(0.0));
        let rows = entries
            .into_iter()
            .fold(column![].spacing(2), |rows, (label, message, danger)| {
                rows.push(entry(label, message, palette, danger))
            });
        let panel = container(rows)
            .padding(6)
            .width(width)
            .style(theme::surface_panel(palette));
        mouse_area(
            container(
                column![
                    iced::widget::Space::new().height(y),
                    row![iced::widget::Space::new().width(x), opaque(panel)],
                ]
                .width(Length::Shrink)
                .height(Length::Shrink),
            )
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .on_press(Message::CloseMenu)
        .into()
    })
    .into()
}

fn items(state: &State) -> Vec<(String, Message, bool)> {
    let Some(menu) = &state.menu else {
        return Vec::new();
    };
    match &menu.target {
        MenuTarget::Queue(index) => queue_items(state, *index),
        MenuTarget::Folder(path) => super::folders_view::folder_menu(state, path.as_deref()),
        MenuTarget::FolderFile(path) => super::folders_view::file_menu(state, path),
        MenuTarget::Playlist(name) => vec![
            (
                "Load".to_string(),
                Message::LoadPlaylist(name.clone()),
                false,
            ),
            (
                "Rename".to_string(),
                Message::StartRename(name.clone()),
                false,
            ),
            (
                "Delete".to_string(),
                Message::DeletePlaylist(name.clone()),
                true,
            ),
        ],
        MenuTarget::Episode { feed_url, guid } => episode_items(state, feed_url, guid),
        MenuTarget::Show(feed_url) => show_items(state, feed_url),
        MenuTarget::Group(index) => group_items(*index),
    }
}

fn queue_items(state: &State, index: usize) -> Vec<(String, Message, bool)> {
    let mut entries = vec![
        ("Play".to_string(), Message::PlayIndex(index), false),
        ("Play next".to_string(), Message::PlayNext(index), false),
    ];
    let track = state.queue.tracks().get(index);
    let stream_only =
        track.is_some_and(|track| track.stream_url.is_some() && track.path.as_os_str().is_empty());
    if let Some(track) = track {
        if !track.path.as_os_str().is_empty() {
            entries.push((
                "Open file location".to_string(),
                Message::Reveal(track.path.clone()),
                false,
            ));
        }
    }
    if !stream_only {
        entries.push((
            "Locate file...".to_string(),
            Message::LocateTrack(index),
            false,
        ));
    }
    entries.push((
        "Remove from queue".to_string(),
        Message::RemoveIndex(index),
        true,
    ));
    entries
}

fn episode_items(state: &State, feed_url: &str, guid: &str) -> Vec<(String, Message, bool)> {
    let episode_key = EpisodeKey::new(feed_url, guid);
    let downloaded = state
        .podcasts
        .collection
        .favorites
        .iter()
        .find(|show| show.feed_url == feed_url)
        .and_then(|show| show.episodes.iter().find(|episode| episode.guid == guid))
        .and_then(|episode| episode.local_path.clone().filter(|path| path.is_file()));
    let audio_url = state
        .podcasts
        .find_show(feed_url)
        .and_then(|show| show.episodes.iter().find(|episode| episode.guid == guid))
        .map(|episode| episode.audio_url.clone());
    let played = audio_url
        .as_ref()
        .is_some_and(|url| state.podcasts.listening.played.contains(url));
    let mut entries = vec![
        (
            "Play".to_string(),
            Message::Podcast(crate::app::PodcastMessage::PlayEpisode {
                feed_url: feed_url.to_string(),
                guid: guid.to_string(),
                from_start: false,
            }),
            false,
        ),
        (
            "Play from start".to_string(),
            Message::Podcast(crate::app::PodcastMessage::PlayEpisode {
                feed_url: feed_url.to_string(),
                guid: guid.to_string(),
                from_start: true,
            }),
            false,
        ),
        (
            "Play next".to_string(),
            Message::Podcast(crate::app::PodcastMessage::QueueEpisodeNext {
                feed_url: feed_url.to_string(),
                guid: guid.to_string(),
            }),
            false,
        ),
        (
            "Add to list…".to_string(),
            Message::Saved(SavedMessage::AddToList(vec![Item::Episode(
                episode_key.clone(),
            )])),
            false,
        ),
        (
            "Add note…".to_string(),
            Message::Saved(SavedMessage::NewNote(NoteTarget::Episode(
                episode_key.clone(),
            ))),
            false,
        ),
        (
            "New clip…".to_string(),
            Message::Saved(SavedMessage::NewClip(episode_key)),
            false,
        ),
        (
            if played {
                "Mark as not finished".to_string()
            } else {
                "Mark as finished".to_string()
            },
            Message::Podcast(crate::app::PodcastMessage::MarkPlayed {
                feed_url: feed_url.to_string(),
                guid: guid.to_string(),
                played: !played,
            }),
            false,
        ),
    ];
    if downloaded.is_some() {
        entries.push((
            "Remove download".to_string(),
            Message::Podcast(crate::app::PodcastMessage::RemoveDownload {
                feed_url: feed_url.to_string(),
                guid: guid.to_string(),
            }),
            true,
        ));
    } else {
        entries.push((
            "Download".to_string(),
            Message::Podcast(crate::app::PodcastMessage::DownloadEpisode {
                feed_url: feed_url.to_string(),
                guid: guid.to_string(),
            }),
            false,
        ));
    }
    if let Some(path) = downloaded {
        entries.push((
            "Open file location".to_string(),
            Message::Reveal(path),
            false,
        ));
    }
    entries
}

fn show_items(state: &State, feed_url: &str) -> Vec<(String, Message, bool)> {
    let mut entries = vec![
        (
            "Open".to_string(),
            Message::Podcast(crate::app::PodcastMessage::OpenShow(feed_url.to_string())),
            false,
        ),
        (
            "Refresh episodes".to_string(),
            Message::Podcast(crate::app::PodcastMessage::RefreshShow(
                feed_url.to_string(),
            )),
            false,
        ),
        (
            "Add to list…".to_string(),
            Message::Saved(SavedMessage::AddToList(vec![Item::Show(
                feed_url.to_string(),
            )])),
            false,
        ),
    ];
    if crate::podcast::group_index_of(&state.podcasts.collection.groups, feed_url).is_some() {
        entries.push((
            "Remove from group".to_string(),
            Message::Podcast(crate::app::PodcastMessage::RemoveFromGroup(
                feed_url.to_string(),
            )),
            false,
        ));
    }
    entries.push((
        "Remove from favorites".to_string(),
        Message::Podcast(crate::app::PodcastMessage::RemoveShow(feed_url.to_string())),
        true,
    ));
    entries
}

fn group_items(index: usize) -> Vec<(String, Message, bool)> {
    vec![
        (
            "Rename".to_string(),
            Message::Podcast(crate::app::PodcastMessage::StartGroupRename(index)),
            false,
        ),
        (
            "Move up".to_string(),
            Message::Podcast(crate::app::PodcastMessage::MoveGroup { index, delta: -1 }),
            false,
        ),
        (
            "Move down".to_string(),
            Message::Podcast(crate::app::PodcastMessage::MoveGroup { index, delta: 1 }),
            false,
        ),
        (
            "Ungroup".to_string(),
            Message::Podcast(crate::app::PodcastMessage::Ungroup(index)),
            false,
        ),
    ]
}

fn entry<'a>(
    label: impl Into<String>,
    message: Message,
    palette: AppPalette,
    danger: bool,
) -> Element<'a, Message> {
    let color = if danger { palette.danger } else { palette.text };
    let button = button(text(label.into()).size(13).color(color))
        .padding([6, 8])
        .width(Length::Fill)
        .on_press(message);
    if danger {
        button.style(theme::danger_button(palette)).into()
    } else {
        button.style(theme::quiet_button(palette)).into()
    }
}
