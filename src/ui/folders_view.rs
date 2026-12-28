use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use iced::border::{Border, Radius};
use iced::widget::text::Wrapping;
use iced::widget::{
    Column, Space, button, column, container, mouse_area, row, stack, text, tooltip,
};
use iced::{Background, Color, Element, Length, Padding};

use crate::app::{FolderMessage, MenuTarget, Message, State};
use crate::library::{FolderNode, FolderOrder, path_key};
use crate::theme::{self, AppPalette};

pub fn library(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let browsing = state.folders.show_browser;
    let mut toolbar = row![
        switch("Queue", !browsing, FolderMessage::ShowQueue, palette),
        switch("Folders", browsing, FolderMessage::ShowFolders, palette),
    ]
    .align_y(iced::Alignment::Center)
    .spacing(6);
    let body: Element<'_, Message> = if browsing {
        toolbar = toolbar.push(Space::new().width(Length::Fill));
        if state.server.enabled() {
            toolbar = toolbar.push(state.upload_button(palette));
        }
        if !state.folders.roots.is_empty() {
            toolbar = toolbar.push(
                button(text("Refresh").size(13))
                    .style(theme::quiet_button(palette))
                    .on_press(Message::Folder(FolderMessage::Refresh)),
            );
        }
        toolbar = toolbar.push(
            button(text("Add folder").size(13))
                .style(theme::primary_button(palette))
                .on_press(Message::Folder(FolderMessage::AddRoot)),
        );
        browser(state, palette)
    } else {
        row![
            super::playlists_view::view(
                state.server.playlists(),
                &state.playlists,
                &state.playlist_name,
                state.rename_target.as_deref(),
                &state.rename_text,
                palette,
            ),
            super::queue_view::view(
                state.queue.tracks(),
                state.queue.current_display_index(),
                palette,
            ),
        ]
        .spacing(12)
        .height(Length::Fill)
        .into()
    };
    column![toolbar, body]
        .spacing(8)
        .height(Length::Fill)
        .into()
}

fn switch(
    label: &'static str,
    selected: bool,
    message: FolderMessage,
    palette: AppPalette,
) -> Element<'static, Message> {
    let tab = button(text(label).size(13))
        .padding([4, 12])
        .on_press(Message::Folder(message));
    if selected {
        tab.style(theme::primary_button(palette)).into()
    } else {
        tab.style(theme::quiet_button(palette)).into()
    }
}

fn browser<'a>(state: &'a State, palette: AppPalette) -> Element<'a, Message> {
    let roots = &state.folders.roots;
    let body = if roots.is_empty() {
        column![text("Choose Add folder to browse your music. You can queue a whole folder or pick individual tracks.")
            .size(14)
            .color(palette.muted)]
        .padding(12)
    } else {
        let counts = state.folders.counts.get(state);
        let can_add = can_add_all(state)
            && roots.iter().enumerate().any(|(index, root)| {
                root.tree.as_ref().is_some_and(|tree| {
                    let queued = counts.available[index]
                        .get(&root.path)
                        .copied()
                        .unwrap_or(0);
                    queued < tree.track_count()
                })
            });
        let can_remove = roots
            .iter()
            .any(|root| counts.queued_folders.contains(&path_key(&root.path)));
        let can_expand = roots.iter().any(|root| root.tree.is_some());
        let active_color = queue_color(palette);
        let all = mouse_area(
            row![
                text("All folders").size(18).color(palette.text),
                toolbar_button("Expand all", FolderMessage::ExpandAll, can_expand, palette),
                toolbar_button(
                    "Collapse all",
                    FolderMessage::CollapseAll,
                    !state.folders.expanded.is_empty(),
                    palette,
                ),
                Space::new().width(Length::Fill),
                toolbar_button(
                    "Add all to queue",
                    FolderMessage::Add {
                        folder: None,
                        order: FolderOrder::InOrder,
                    },
                    can_add,
                    palette,
                ),
                tooltip(
                    toolbar_button(
                        "Remove all from queue",
                        FolderMessage::Remove { folder: None },
                        can_remove,
                        palette,
                    ),
                    text("Remove queued tracks from all listed folders").size(12),
                    tooltip::Position::Top,
                )
                .delay(Duration::from_millis(400))
                .style(theme::surface_panel(palette)),
                actions(MenuTarget::Folder(None), "All folder actions", palette),
            ]
            .align_y(iced::Alignment::Center)
            .spacing(6),
        )
        .on_right_press(Message::OpenMenu(MenuTarget::Folder(None)));

        let mut rows = column![].spacing(4);
        for (index, root) in roots.iter().enumerate() {
            let view = TreeView {
                expanded: &state.folders.expanded,
                queued_files: &counts.files,
                available: &counts.available[index],
                palette,
                active_color,
            };
            let tree = root.tree.as_deref();
            rows = rows.push(view.folder_row(&root.path, tree, 0, root.scanning));
            if let Some(tree) = tree
                && state.folders.expanded.contains(&root.path)
            {
                rows = view.contents(rows, tree, 1);
            }
        }
        column![all, super::list_scroll(rows)].spacing(8)
    };
    container(body)
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::surface_panel(palette))
        .into()
}

fn can_add_all(state: &State) -> bool {
    let roots = &state.folders.roots;
    !roots
        .iter()
        .any(|root| root.scanning && root.tree.is_none())
        && roots.iter().any(|root| {
            root.tree
                .as_ref()
                .is_some_and(|tree| tree.track_count() > 0)
        })
}

struct TreeView<'a> {
    expanded: &'a HashSet<PathBuf>,
    queued_files: &'a HashSet<PathBuf>,
    available: &'a HashMap<PathBuf, usize>,
    palette: AppPalette,
    active_color: Color,
}

impl TreeView<'_> {
    fn contents<'a>(
        &self,
        mut rows: Column<'a, Message>,
        node: &'a FolderNode,
        depth: usize,
    ) -> Column<'a, Message> {
        if node.files.is_empty() && node.children.is_empty() {
            return rows.push(
                container(
                    text("No supported audio files")
                        .size(13)
                        .color(self.palette.muted),
                )
                .padding(indent(depth)),
            );
        }
        for path in &node.files {
            rows = rows.push(file_row(
                path,
                depth,
                self.queued_files.contains(&path_key(path)),
                self.palette,
                self.active_color,
            ));
        }
        for child in &node.children {
            rows = rows.push(self.folder_row(&child.path, Some(child), depth, false));
            if self.expanded.contains(&child.path) {
                rows = self.contents(rows, child, depth + 1);
            }
        }
        rows
    }

    fn folder_row<'a>(
        &self,
        path: &'a Path,
        tree: Option<&FolderNode>,
        depth: usize,
        scanning: bool,
    ) -> Element<'a, Message> {
        let palette = self.palette;
        let expanded = self.expanded.contains(path);
        let menu = MenuTarget::Folder(Some(path.to_owned()));
        let queued = self.available.get(path).copied().unwrap_or(0);
        let count = tree.map(FolderNode::track_count);
        let mut status = match count {
            Some(1) => "1 track".to_string(),
            Some(count) => format!("{count} tracks"),
            None => String::new(),
        };
        if scanning || tree.is_none() {
            if !status.is_empty() {
                status.push_str(" · ");
            }
            status.push_str(if scanning {
                "Scanning…"
            } else {
                "Unavailable"
            });
        }
        let mut label =
            column![text(name(path)).size(14).wrapping(Wrapping::WordOrGlyph)].width(Length::Fill);
        if depth == 0 {
            label = label.push(
                text(path.to_string_lossy())
                    .size(11)
                    .color(palette.muted)
                    .wrapping(Wrapping::WordOrGlyph),
            );
        }
        let mark = if tree.is_none() {
            " "
        } else if expanded {
            "▾"
        } else {
            "▸"
        };
        let body = row![text(mark).width(14).color(palette.muted), label]
            .spacing(4)
            .align_y(iced::Alignment::Center);
        let mut toggle = button(body)
            .width(Length::Fill)
            .padding([3, 4])
            .style(theme::quiet_button(palette));
        if tree.is_some() {
            toggle = toggle.on_press(Message::Folder(FolderMessage::Toggle(path.to_owned())));
        }
        let queue_action = if let Some(count) = count.filter(|count| *count > 0) {
            let queue_state = QueueState::for_folder(queued, count);
            let (message, action) = if queue_state == QueueState::Full {
                (
                    FolderMessage::Remove {
                        folder: Some(path.to_owned()),
                    },
                    "Remove from queue",
                )
            } else {
                (
                    FolderMessage::Add {
                        folder: Some(path.to_owned()),
                        order: FolderOrder::InOrder,
                    },
                    if queue_state == QueueState::Partial {
                        "Add remaining tracks"
                    } else {
                        "Add to queue"
                    },
                )
            };
            queue_dot(
                queue_state,
                format!("{queued} of {count} queued · {action}"),
                message,
                palette,
                self.active_color,
            )
        } else {
            Space::new().width(28).height(24).into()
        };
        let row = row![
            toggle,
            text(status).size(12).color(palette.muted),
            queue_action,
            actions(menu.clone(), "Folder actions", palette),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center)
        .padding(indent(depth));
        mouse_area(row)
            .on_right_press(Message::OpenMenu(menu))
            .into()
    }
}

fn file_row<'a>(
    path: &'a Path,
    depth: usize,
    queued: bool,
    palette: AppPalette,
    active_color: Color,
) -> Element<'a, Message> {
    let menu = MenuTarget::FolderFile(path.to_owned());
    let title = container(
        text(name(path))
            .size(13)
            .color(palette.text)
            .wrapping(Wrapping::WordOrGlyph),
    )
    .width(Length::Fill)
    .padding(Padding::ZERO.left(22));
    let (queue_state, description, message) = if queued {
        (
            QueueState::Full,
            "Queued · Remove from queue",
            FolderMessage::RemoveFile(path.to_owned()),
        )
    } else {
        (
            QueueState::Empty,
            "Not queued · Add to queue",
            FolderMessage::AddFile(path.to_owned()),
        )
    };
    let action = queue_dot(
        queue_state,
        description.to_owned(),
        message,
        palette,
        active_color,
    );
    let row = row![
        mouse_area(title)
            .on_double_click(Message::Folder(FolderMessage::PlayFile(path.to_owned())))
            .interaction(iced::mouse::Interaction::Pointer),
        action,
        actions(menu.clone(), "Track actions", palette)
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center)
    .padding(indent(depth));
    mouse_area(row)
        .on_right_press(Message::OpenMenu(menu))
        .into()
}

fn indent(depth: usize) -> Padding {
    Padding::ZERO.left(14.0 * depth.min(12) as f32)
}

fn name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
}

fn actions(
    target: MenuTarget,
    description: &'static str,
    palette: AppPalette,
) -> Element<'static, Message> {
    tooltip(
        button(text("⋯").size(16))
            .padding([2, 8])
            .style(theme::quiet_button(palette))
            .on_press(Message::OpenMenu(target)),
        text(description).size(12),
        tooltip::Position::FollowCursor,
    )
    .style(theme::surface_panel(palette))
    .into()
}

fn toolbar_button(
    label: &'static str,
    message: FolderMessage,
    enabled: bool,
    palette: AppPalette,
) -> Element<'static, Message> {
    let color = if enabled { palette.text } else { palette.muted };
    button(text(label).size(12).color(color))
        .padding([3, 8])
        .style(theme::quiet_button(palette))
        .on_press_maybe(enabled.then_some(Message::Folder(message)))
        .into()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueueState {
    Empty,
    Partial,
    Full,
}

impl QueueState {
    fn for_folder(queued: usize, total: usize) -> Self {
        if queued == 0 {
            Self::Empty
        } else if queued >= total {
            Self::Full
        } else {
            Self::Partial
        }
    }
}

fn queue_color(palette: AppPalette) -> Color {
    if palette.accent.relative_contrast(palette.surface) >= 3.0
        && palette.accent.relative_contrast(palette.surface_alt) >= 3.0
    {
        palette.accent
    } else {
        palette.text
    }
}

fn queue_dot(
    state: QueueState,
    description: String,
    message: FolderMessage,
    palette: AppPalette,
    active_color: Color,
) -> Element<'static, Message> {
    let color = if state == QueueState::Empty {
        palette.text
    } else {
        active_color
    };
    let fill_width = if state == QueueState::Full { 12 } else { 6 };
    let radius = if state == QueueState::Partial {
        Radius {
            top_left: 6.0,
            bottom_left: 6.0,
            ..Radius::default()
        }
    } else {
        6.0.into()
    };
    let fill =
        container(Space::new().width(fill_width).height(12)).style(move |_| container::Style {
            background: (state != QueueState::Empty).then_some(Background::Color(color)),
            border: Border {
                radius,
                ..Border::default()
            },
            ..container::Style::default()
        });
    let outline = container(Space::new().width(12).height(12)).style(move |_| container::Style {
        border: Border {
            color,
            width: 1.5,
            radius: 6.0.into(),
        },
        ..container::Style::default()
    });
    let dot = stack![container(fill).width(12).height(12), outline]
        .width(12)
        .height(12);
    tooltip(
        button(container(dot).center_x(28).center_y(24))
            .padding(0)
            .style(theme::quiet_button(palette))
            .on_press(Message::Folder(message)),
        text(description).size(12),
        tooltip::Position::Top,
    )
    .delay(Duration::from_millis(400))
    .style(theme::surface_panel(palette))
    .into()
}

pub(super) fn folder_menu(state: &State, path: Option<&Path>) -> Vec<(String, Message, bool)> {
    let roots = &state.folders.roots;
    let root = roots.iter().find(|root| Some(root.path.as_path()) == path);
    let can_add = if let Some(path) = path {
        roots
            .iter()
            .filter_map(|root| root.tree.as_deref())
            .any(|tree| tree.find(path).is_some_and(|node| node.track_count() > 0))
    } else {
        can_add_all(state)
    };
    let counts = state.folders.counts.get(state);
    let can_remove = if let Some(path) = path {
        counts.queued_folders.contains(&path_key(path))
    } else {
        roots
            .iter()
            .any(|root| counts.queued_folders.contains(&path_key(&root.path)))
    };
    let folder = path.map(Path::to_owned);
    let mut entries = Vec::new();
    if can_add {
        for (label, order) in [
            ("Add in folder order", FolderOrder::InOrder),
            ("Add with folders shuffled", FolderOrder::ShuffleFolders),
            ("Add with tracks shuffled", FolderOrder::ShuffleTracks),
        ] {
            entries.push((
                label.into(),
                Message::Folder(FolderMessage::Add {
                    folder: folder.clone(),
                    order,
                }),
                false,
            ));
        }
    }
    if can_remove {
        entries.push((
            "Remove from queue".into(),
            Message::Folder(FolderMessage::Remove { folder }),
            true,
        ));
    }
    if let Some(root) = root {
        entries.push((
            "Forget folder".into(),
            Message::Folder(FolderMessage::Forget(root.path.clone())),
            true,
        ));
    }
    if entries.is_empty() {
        entries.push((
            "Refresh folders".into(),
            Message::Folder(FolderMessage::Refresh),
            false,
        ));
    }
    entries
}

pub(super) fn file_menu(state: &State, path: &Path) -> Vec<(String, Message, bool)> {
    let path = path.to_owned();
    let key = path_key(&path);
    let queued = state.folders.counts.get(state).files.contains(&key);
    let mut entries = vec![(
        "Play".into(),
        Message::Folder(FolderMessage::PlayFile(path.clone())),
        false,
    )];
    if queued {
        entries.push((
            "Remove from queue".into(),
            Message::Folder(FolderMessage::RemoveFile(path.clone())),
            true,
        ));
    } else {
        entries.push((
            "Add to queue".into(),
            Message::Folder(FolderMessage::AddFile(path.clone())),
            false,
        ));
    }
    entries.push(("Open file location".into(), Message::Reveal(path), false));
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeId;

    #[test]
    fn queue_dots_stay_visible_on_every_theme_and_hover_background() {
        for theme in ThemeId::ALL {
            let palette = theme.palette();
            for color in [palette.text, queue_color(palette)] {
                for background in [palette.surface, palette.surface_alt] {
                    assert!(
                        color.relative_contrast(background) >= 3.0,
                        "{} queue indicator has insufficient contrast",
                        theme.label()
                    );
                }
            }
        }
    }
}
