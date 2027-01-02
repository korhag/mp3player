use super::{
    Message,
    ServerMessage::{self, *},
    State,
    flow::Review,
    sync::Mode,
};
use crate::theme::{self, AppPalette};
use iced::{
    Element, Length,
    widget::{
        button, checkbox, column, container, image, row, scrollable, text, text::Wrapping,
        text_input,
    },
};

fn time(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|dt| dt.format("%d %b %Y, %H:%M UTC").to_string())
        .unwrap_or_else(|| "Unknown".into())
}
fn action<'a>(
    label: &'a str,
    message: ServerMessage,
    enabled: bool,
    p: AppPalette,
) -> Element<'a, Message> {
    button(text(label).size(13))
        .padding([6, 9])
        .style(theme::quiet_button(p))
        .on_press_maybe(enabled.then_some(Message::Server(message)))
        .into()
}

impl State {
    pub(crate) fn sync_notice(&self) -> Option<String> {
        let s = &self.server;
        if !s.enabled() {
            return None;
        }
        if s.review
            .as_ref()
            .is_some_and(|r| r.prepared.automatic && r.prepared.preview.metadata)
        {
            return Some(format!("Sync · {}", s.status));
        }
        if !s.connected && s.pending_local > 0 {
            return Some(format!("Offline · {} pending", s.pending_local));
        }
        (s.saved.pending > 0).then(|| format!("Sync · {} to review", s.saved.pending))
    }

    pub(crate) fn server_view(&self, p: AppPalette) -> Element<'_, Message> {
        let s = &self.server;
        let idle = !s.busy
            && s.uploading.is_none()
            && !s.pairing
            && s.review.is_none()
            && s.restoring.is_none();
        let changed = !s.enabled() || s.saved.url != s.input.trim().trim_end_matches('/');
        let connect = if changed {
            "Connect"
        } else if s.saved.flight.is_some() {
            "Retry sync"
        } else {
            "Sync Now"
        };
        let state = if !s.enabled() {
            "Not configured"
        } else if s.connected {
            "Connected"
        } else if s.busy {
            "Connecting…"
        } else {
            "Offline"
        };
        let last = s
            .saved
            .last_sync
            .map(time)
            .unwrap_or_else(|| "Never".into());
        let mut view = column![
            text("Private server").size(20),
            text_input("https://server.tailnet.ts.net:8443", &s.input)
                .padding(8)
                .on_input(|v| Message::Server(Url(v))),
            row![
                button(text(if s.busy { "Syncing…" } else { connect }).size(14))
                    .padding([7, 12])
                    .on_press_maybe(idle.then_some(Message::Server(Connect)))
                    .style(theme::primary_button(p)),
                text(state).size(13),
                action(
                    "Disconnect",
                    Disconnect,
                    idle && s.enabled() && s.saved.flight.is_none(),
                    p
                )
            ]
            .align_y(iced::Alignment::Center)
            .spacing(8),
            text(&s.status).size(13).wrapping(Wrapping::WordOrGlyph),
        ]
        .spacing(9);
        if s.enabled() {
            let available = idle && !changed && s.saved.flight.is_none();
            view = view.push(
                text(format!(
                    "Last sync · {last}  ·  {} pending",
                    s.pending_local.max(s.saved.pending)
                ))
                .size(12)
                .color(p.muted),
            );
            if !s.summary.is_empty() {
                view = view.push(text(&s.summary).size(13));
            }
            let hint =
                "Transfers include all podcast metadata. Audio and file paths stay on this device.";
            let automatic = checkbox(!s.saved.paused)
                .label("Sync automatically when connected")
                .size(16)
                .text_size(13)
                .on_toggle_maybe(idle.then_some(|on: bool| Message::Server(Pause(!on))));
            view = view
                .push(automatic)
                .push(
                    row![
                        action("Export to Server", Start(Mode::Export), available, p),
                        action("Import from Server", Start(Mode::Import), available, p)
                    ]
                    .spacing(6),
                )
                .push(text(hint).size(12).color(p.muted));
        }
        if !s.backups.is_empty() {
            view = view.push(text("Restore a local metadata backup").size(14));
            let mut entries = column![].spacing(3);
            for &(id, ms) in &s.backups {
                entries = entries.push(
                    row![
                        text(time(ms)).size(12).width(Length::Fill),
                        action("Restore…", Restore(id), idle, p)
                    ]
                    .align_y(iced::Alignment::Center),
                );
            }
            view = view.push(container(scrollable(entries)).max_height(82));
        }
        if s.enabled() {
            view = view
                .push(text("Connect an iPhone or iPad").size(16))
                .push(action("Copy private link", CopyLink, true, p));
            if let Some(qr) = &s.qr {
                view = view.push(image(qr.clone()).width(150).height(150));
            }
            let pair = "Open in Safari → Share → Add to Home Screen. Launch the installed app before pairing.";
            view = view
                .push(text(pair).size(13))
                .push(action("Share Podcast Index credentials", Share, idle, p))
                .push(text(&s.code).size(13))
                .push(self.upload_button(p));
        } else {
            view = view.push(
                text(
                    "Enter your private Tailscale HTTPS address to review changes before syncing.",
                )
                .size(13),
            );
        }
        view.into()
    }

    pub(crate) fn server_dialog(&self, p: AppPalette) -> Option<Element<'_, Message>> {
        let s = &self.server;
        if let Some(id) = s.restoring {
            let (_, ms) = s.backups.iter().find(|(slot, _)| *slot == id)?;
            let detail = format!(
                "Replace the local podcast library with the backup from {}. Soundkeep will back up your current metadata first and pause sync. Downloaded audio stays on this device.",
                time(*ms)
            );
            return Some(
                column![
                    text("Restore metadata?").size(20),
                    text(detail).size(14),
                    row![
                        button("Restore")
                            .style(theme::primary_button(p))
                            .on_press(Message::Server(ConfirmRestore)),
                        action("Cancel", Later, true, p)
                    ]
                    .spacing(8)
                ]
                .spacing(14)
                .into(),
            );
        }
        let r = s.review.as_ref().filter(|r| !r.prepared.automatic)?;
        Some(review_dialog(r, p, s.saved.paused))
    }
}

fn review_dialog(r: &Review, p: AppPalette, paused: bool) -> Element<'_, Message> {
    let preview = &r.prepared.preview;
    let req = &r.prepared.request;
    let title = match req.mode {
        Mode::Sync => "Sync with Server",
        Mode::Import => "Import from Server",
        Mode::Export => "Export to Server",
    };
    let count = preview.conflicts.len();
    let mut details = column![].spacing(12).width(Length::Fill);
    if paused {
        details =
            details.push(text("Automatic sync will stay paused after this transfer.").size(13));
    } else if req.mode != Mode::Sync {
        let hint = "This transfer covers the whole podcast library. Automatic two-way sync resumes immediately and can then send changes in the other direction.";
        details = details.push(text(hint).size(13));
    }
    if count > 0 {
        details = details.push(
            checkbox(r.all)
                .label("Do this for all remaining conflicts of the same type")
                .size(16)
                .text_size(13)
                .on_toggle(|v| Message::Server(All(v))),
        );
    }
    for c in &preview.conflicts {
        let group = c.kind == "group";
        let selected = r
            .decisions
            .get(&c.id)
            .map(String::as_str)
            .or(c.both.then_some("both"));
        let option = |key: &'static str, label: &'static str| {
            let b = button(text(label).size(13))
                .padding([6, 9])
                .on_press(Message::Server(Choose(c.id.clone(), key.into())));
            if selected == Some(key) {
                b.style(theme::primary_button(p))
            } else {
                b.style(theme::secondary_button(p))
            }
        };
        let mut actions = row![
            option(
                "local",
                if group {
                    "Keep local group"
                } else {
                    "Keep local"
                }
            ),
            option(
                "server",
                if group {
                    "Keep server group"
                } else {
                    "Keep server"
                }
            )
        ]
        .spacing(6);
        if c.both {
            actions = actions.push(option("both", "Keep both"));
        }
        details = details.push(
            column![
                text(&c.title).size(16).wrapping(Wrapping::WordOrGlyph),
                text(format!("This device · {}", c.local))
                    .size(14)
                    .wrapping(Wrapping::WordOrGlyph),
                text(format!("Server · {}", c.server))
                    .size(14)
                    .wrapping(Wrapping::WordOrGlyph),
                actions
            ]
            .spacing(6),
        );
    }
    if !preview.removals.is_empty() {
        details = details.push(text("Proposed removals").size(16));
        for item in &preview.removals {
            let target = if item.target == "local" {
                "This device"
            } else {
                "Server"
            };
            details = details.push(
                text(format!("{target} · {}", item.title))
                    .size(14)
                    .wrapping(Wrapping::WordOrGlyph),
            );
        }
        details = details
            .push(
                checkbox(r.confirm)
                    .size(16)
                    .text_size(13)
                    .label(format!("Confirm all {} removals", preview.removals.len()))
                    .on_toggle(|v| Message::Server(Confirm(v))),
            )
            .push(
                text("Leave unchecked to keep removals pending.")
                    .size(12)
                    .color(p.muted),
            );
    }
    let apply = if r.confirm {
        "Apply changes and removals"
    } else {
        "Apply changes"
    };
    let actions = row![
        button(text(apply).size(14))
            .padding([7, 12])
            .style(theme::primary_button(p))
            .on_press_maybe(
                r.ready()
                    .then(|| Message::Server(Commit(req.batch.clone())))
            ),
        action("Review later", Later, true, p)
    ]
    .spacing(8);
    column![
        text(title).size(20),
        text(format!(
            "{} to add · {} to update · {} conflicts · {} removals",
            preview.added,
            preview.updated,
            count,
            preview.removals.len()
        ))
        .size(14),
        container(scrollable(
            container(details).padding(iced::Padding::ZERO.right(14))
        ))
        .max_height(270)
        .width(Length::Fill),
        actions
    ]
    .spacing(12)
    .into()
}
