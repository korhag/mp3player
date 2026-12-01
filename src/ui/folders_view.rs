use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use iced::widget::text::Wrapping;
use iced::widget::{Column, Space, button, column, container, mouse_area, row, text, tooltip};
use iced::{Element, Length, Padding};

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
        let all = mouse_area(
            row![
                text("All folders").size(18).color(palette.text),
                Space::new().width(Length::Fill),
                add_button("Add all to queue", None, can_add_all(state), palette),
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
        if queued > 0 {
            status.push_str(&format!(" · {queued} queued"));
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
        let row = row![
            toggle,
            text(status).size(12).color(palette.muted),
            add_button(
                "Add",
                Some(path.to_owned()),
                count.is_some_and(|n| n > 0),
                palette
            ),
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
    let action: Element<'_, Message> = if queued {
        text("Queued").size(12).color(palette.muted).into()
    } else {
        button(text("Add").size(12))
            .padding([3, 8])
            .style(theme::quiet_button(palette))
            .on_press(Message::Folder(FolderMessage::AddFile(path.to_owned())))
            .into()
    };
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

fn add_button(
    label: &'static str,
    folder: Option<PathBuf>,
    enabled: bool,
    palette: AppPalette,
) -> Element<'static, Message> {
    let color = if enabled { palette.text } else { palette.muted };
    let action = button(text(label).size(12).color(color))
        .padding([3, 8])
        .style(theme::quiet_button(palette));
    if enabled {
        action
            .on_press(Message::Folder(FolderMessage::Add {
                folder,
                order: FolderOrder::InOrder,
            }))
            .into()
    } else {
        action.into()
    }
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
