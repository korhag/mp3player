// ------------------------------------------------------------
// Module: podcasts_view
// Purpose: Search, favorites, groups, and the episode list
//          drawn inside the podcast pane grid.
// ------------------------------------------------------------

use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::text::{Paragraph, Renderer as TextRenderer};
use iced::advanced::widget::tree;
use iced::advanced::widget::{Tree, Widget};
use iced::advanced::{Clipboard, Layout, Shell, layout, mouse};
use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, mouse_area, responsive, row, rule, scrollable, text, text_input,
    tooltip,
};
use iced::{Element, Event, Font, Length, Pixels, Point, Rectangle, Size, Vector};

use crate::app::{MenuTarget, Message, PodcastMessage, SavedMessage, SettingsTab, State};
use crate::audio::Phase;
use crate::podcast::{
    self, DragItem, DropBand, DropSlot, DropTarget, Episode, EpisodeKey, FavoriteItem, FeedRefresh,
    Item, ListenState, Show,
};
use crate::theme::{self, AppPalette};
use crate::ui::icons::{self, icon};
use crate::util::{format_date, format_date_span, format_time};

// ------------------------------------------------------------
// Function: view
// Purpose: The Podcasts tab. Panes can be resized and dragged.
// ------------------------------------------------------------
pub fn view(state: &State, palette: AppPalette) -> Element<'_, Message> {
    super::podcast_panes::view(state, palette)
}

pub(super) fn favorites_pane(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let mut body = column![]
        .spacing(6)
        .height(Length::Fill)
        .width(Length::Fill);
    let hint = favorite_hint(state);
    body = body.push(text(hint).size(12).color(palette.muted));
    body = body.push(super::list_scroll(favorite_list(state, palette)));
    container(body)
        .padding(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

pub(super) fn search_pane(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let mut body = column![key_line(state, palette), search_row(state, palette)]
        .spacing(6)
        .height(Length::Fill)
        .width(Length::Fill);
    if state.podcasts.results.is_empty() {
        body = body.push(
            text("Search or paste an RSS URL above.")
                .size(13)
                .color(palette.muted),
        );
    } else {
        body = body.push(super::list_scroll(result_list(state, palette)));
    }
    container(body)
        .padding(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

pub(super) fn detail_pane(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let Some(show) = state.podcasts.selected_show() else {
        let content = state
            .podcasts
            .selected
            .as_deref()
            .and_then(|feed| refresh_status(state, feed, palette))
            .unwrap_or_else(|| {
                text("Choose a show to see its episodes.")
                    .size(14)
                    .color(palette.muted)
                    .into()
            });
        return container(content)
            .padding(24)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    };
    let phase = state.audio.snapshot().phase();
    let words = podcast::query_words(&state.podcasts.episode_filter);
    let mut list = column![].spacing(2);
    let mut shown = 0usize;
    if words.is_empty() {
        for episode in &show.episodes {
            shown += 1;
            list = list.push(episode_row(state, &show.feed_url, episode, phase, palette));
        }
    } else {
        let mut matches: Vec<(u32, usize, &Episode)> = show
            .episodes
            .iter()
            .enumerate()
            .filter_map(|(index, episode)| {
                podcast::match_score(&words, &episode.title).map(|score| (score, index, episode))
            })
            .collect();
        matches.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
        for (_, _, episode) in matches {
            shown += 1;
            list = list.push(episode_row(state, &show.feed_url, episode, phase, palette));
        }
    }
    if shown == 0
        && (!state.podcasts.refreshes.contains_key(&show.feed_url) || !show.episodes.is_empty())
    {
        let message = if words.is_empty() {
            "This show has no episodes yet."
        } else {
            "No episodes match that filter."
        };
        list = list.push(text(message).size(13).color(palette.muted));
    }
    let mut body = column![detail_switch(show, state.podcasts.episodes_only, palette,)]
        .spacing(6)
        .height(Length::Fill)
        .width(Length::Fill);
    if !state.podcasts.episodes_only {
        body = body
            .push(show_summary(state, show, palette))
            .push(rule::horizontal(1).style(move |theme| rule::Style {
                color: palette.surface_alt,
                ..rule::default(theme)
            }));
        let hint = if !state.podcasts.is_favorite(&show.feed_url) {
            Some("Favorite this show to download episodes and load older ones.")
        } else if !state.podcasts.older_loaded.contains(&show.feed_url) {
            Some("The RSS feed lists only its latest episodes.")
        } else {
            None
        };
        if let Some(hint) = hint {
            body = body.push(text(hint).size(12).color(palette.muted));
        }
    }
    body = body.push(episode_tools(state, show, palette));
    let episode_area = column![
        refresh_status(state, &show.feed_url, palette)
            .unwrap_or_else(|| iced::widget::Space::new().into()),
        super::list_scroll(list),
    ]
    .height(Length::Fill);
    body = body.push(episode_area);
    container(body)
        .padding(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn refresh_status<'a>(
    state: &'a State,
    feed: &str,
    palette: AppPalette,
) -> Option<Element<'a, Message>> {
    let status = match state.podcasts.refreshes.get(feed)? {
        FeedRefresh::Pending => text("Refreshing…").size(12).color(palette.muted).into(),
        FeedRefresh::Failed(error) => row![
            text(error)
                .size(12)
                .color(palette.muted)
                .width(Length::Fill)
                .wrapping(Wrapping::WordOrGlyph),
            button(text("Retry").size(12).color(palette.text))
                .padding([4, 8])
                .style(theme::quiet_button(palette))
                .on_press(Message::Podcast(PodcastMessage::RefreshShow(
                    feed.to_string()
                ))),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .into(),
    };
    Some(status)
}

fn favorite_hint(state: &State) -> String {
    if state.podcasts.collection.favorites.is_empty() {
        "Favorite a show to keep its episodes.".to_string()
    } else {
        "Drag the top or bottom of a row to reorder. Drop on the middle to group.".to_string()
    }
}

// ------------------------------------------------------------
// Function: drag_ghost
// Purpose: The name of the favorite under the pointer. Drawing
//          it does not take the pointer, so the rows underneath
//          still receive the drop.
// ------------------------------------------------------------
pub fn drag_ghost(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let Some(gesture) = state.podcasts.drag.as_ref().filter(|gesture| gesture.armed) else {
        return column![].into();
    };
    let label = match &gesture.item {
        DragItem::Show(feed_url) => state
            .podcasts
            .collection
            .favorites
            .iter()
            .find(|show| &show.feed_url == feed_url)
            .map(|show| show.title.clone())
            .unwrap_or_else(|| "Show".to_string()),
        DragItem::Group(index) => match state.podcasts.collection.groups.get(*index) {
            Some(FavoriteItem::Group { name, .. }) => name.clone(),
            _ => "Group".to_string(),
        },
    };
    let pill = container(text(label).size(13).color(palette.text))
        .padding([6, 10])
        .style(theme::surface_panel(palette));
    GhostOverlay {
        content: pill.into(),
        cursor: state.cursor,
    }
    .into()
}

fn key_line(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let (label, color) = match &state.podcasts.key_status {
        podcast::KeyStatus::Valid => ("Podcast Index connected", palette.accent),
        podcast::KeyStatus::Missing => ("No API key", palette.muted),
        podcast::KeyStatus::Unchecked => ("API key saved, not checked yet", palette.muted),
        podcast::KeyStatus::Checking => ("Checking the API key...", palette.muted),
        podcast::KeyStatus::Rejected => ("API key rejected", palette.danger),
        podcast::KeyStatus::Unreachable(_) => ("Could not reach Podcast Index", palette.danger),
    };
    let label = text(label).size(13).color(color);
    if matches!(
        state.podcasts.key_status,
        podcast::KeyStatus::Valid | podcast::KeyStatus::Checking
    ) {
        return label.into();
    }
    row![
        label,
        button(text("Open settings").size(12).color(palette.text))
            .padding([4, 8])
            .style(theme::quiet_button(palette))
            .on_press(Message::SetSettingsTab(SettingsTab::PodcastIndex)),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .into()
}

fn search_row(state: &State, palette: AppPalette) -> Element<'_, Message> {
    row![
        text_input("Search shows or paste an RSS URL", &state.podcasts.query)
            .on_input(|value| Message::Podcast(PodcastMessage::QueryChanged(value)))
            .on_submit(Message::Podcast(PodcastMessage::Search))
            .padding(6)
            .width(Length::Fill),
        button(text("Search").size(12).color(palette.on_accent))
            .padding([6, 10])
            .style(theme::primary_button(palette))
            .on_press(Message::Podcast(PodcastMessage::Search)),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .into()
}

fn favorite_list(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let playing = playing_feed(state);
    let mut list = column![].spacing(2);
    for (index, item) in state.podcasts.collection.groups.iter().enumerate() {
        match item {
            FavoriteItem::Show(feed_url) => {
                if let Some(show) = find_favorite(state, feed_url) {
                    list = list.push(favorite_show_row(
                        state,
                        show,
                        DropSlot::Before(index),
                        DropSlot::Before(index + 1),
                        playing == Some(feed_url.as_str()),
                        palette,
                    ));
                }
            }
            FavoriteItem::Group {
                name,
                collapsed,
                shows,
            } => {
                list = list.push(group_header(
                    state,
                    index,
                    name,
                    *collapsed,
                    shows.len(),
                    palette,
                ));
                if *collapsed {
                    continue;
                }
                let mut inner = column![].spacing(2).width(Length::Fill);
                for (inner_index, feed_url) in shows.iter().enumerate() {
                    if let Some(show) = find_favorite(state, feed_url) {
                        inner = inner.push(favorite_show_row(
                            state,
                            show,
                            DropSlot::InGroup {
                                group: index,
                                before: inner_index,
                            },
                            DropSlot::InGroup {
                                group: index,
                                before: inner_index + 1,
                            },
                            playing == Some(feed_url.as_str()),
                            palette,
                        ));
                    }
                }
                list = list.push(expanded_group(inner, palette));
            }
        }
    }
    list = list.push(remove_from_group_row(state, palette));
    list.into()
}

// ------------------------------------------------------------
// Function: remove_from_group_row
// Purpose: The last row of the favorites list. It is always in
//          the tree. Its label appears while a show is held,
//          and dropping there takes the show out of its group.
// ------------------------------------------------------------
fn remove_from_group_row<'a>(state: &'a State, palette: AppPalette) -> Element<'a, Message> {
    let holding_show = state
        .podcasts
        .drag
        .as_ref()
        .is_some_and(|gesture| gesture.armed && matches!(gesture.item, DragItem::Show(_)));
    let target = DropTarget::Slot(DropSlot::Before(state.podcasts.collection.groups.len()));
    let active = holding_show && state.podcasts.drop_target.as_ref() == Some(&target);
    let report = state.podcasts.drag.is_some();
    let label = if holding_show {
        "Drop here to remove from group"
    } else {
        ""
    };
    let body = container(text(label).size(12).color(palette.muted))
        .width(Length::Fill)
        .height(Length::Fixed(32.0))
        .padding([8, 4])
        .align_y(iced::Alignment::Center)
        .style(theme::favorite_row(palette, false, false, active));
    let slot = target;
    band_sensor(body, report, false, None, move |_band, x, y| {
        Message::Podcast(PodcastMessage::DragTarget {
            target: slot.clone(),
            x,
            y,
        })
    })
    .into()
}

fn playing_feed(state: &State) -> Option<&str> {
    if state.saved.playback.is_some() {
        return None;
    }
    if state.queue.current().is_none() {
        return None;
    }
    state.podcasts.collection.favorites.iter().find_map(|show| {
        show.episodes
            .iter()
            .any(|episode| is_current_episode(state, episode))
            .then_some(show.feed_url.as_str())
    })
}

fn find_favorite<'a>(state: &'a State, feed_url: &str) -> Option<&'a Show> {
    state
        .podcasts
        .collection
        .favorites
        .iter()
        .find(|show| show.feed_url == feed_url)
}

// ------------------------------------------------------------
// Function: drag_row
// Purpose: A favorite row. The pointer position inside the row
//          chooses reorder or group, and the row stays in the
//          tree so the choice is not lost when the drag starts.
// ------------------------------------------------------------
fn drag_row<'a>(
    state: &'a State,
    body: Element<'a, Message>,
    before: DropTarget,
    on: DropTarget,
    after: DropTarget,
    press: DragItem,
    double_click: Option<Message>,
    right_press: Option<Message>,
    palette: AppPalette,
) -> Element<'a, Message> {
    let dragging = state
        .podcasts
        .drag
        .as_ref()
        .is_some_and(|gesture| gesture.armed);
    let before_active = dragging && state.podcasts.drop_target.as_ref() == Some(&before);
    let after_active = dragging && state.podcasts.drop_target.as_ref() == Some(&after);
    let report = state.podcasts.drag.is_some();
    let halves = reorder_by_halves(state, &before);
    let before_target = before;
    let on_target = on;
    let after_target = after;
    let stacked = column![
        edge_line(before_active, palette),
        body,
        edge_line(after_active, palette),
    ]
    .width(Length::Fill);
    let sensor = band_sensor(stacked, report, halves, Some(press), move |band, x, y| {
        let target = match band {
            DropBand::Before => before_target.clone(),
            DropBand::On => on_target.clone(),
            DropBand::After => after_target.clone(),
        };
        Message::Podcast(PodcastMessage::DragTarget { target, x, y })
    });
    let mut area = mouse_area(sensor).interaction(if dragging {
        iced::mouse::Interaction::Grabbing
    } else {
        iced::mouse::Interaction::Pointer
    });
    if let Some(message) = double_click {
        area = area.on_double_click(message);
    }
    if let Some(message) = right_press {
        area = area.on_right_press(message);
    }
    area.into()
}

fn edge_line(active: bool, palette: AppPalette) -> Element<'static, Message> {
    container(iced::widget::Space::new().width(Length::Fill).height(4))
        .width(Length::Fill)
        .height(4)
        .style(theme::drop_slot(palette, active, active))
        .into()
}

// ------------------------------------------------------------
// Function: reorder_by_halves
// Purpose: A show already in this group uses the whole row.
//          The top half inserts before it and the bottom half
//          inserts after it.
// ------------------------------------------------------------
fn reorder_by_halves(state: &State, before: &DropTarget) -> bool {
    let DropTarget::Slot(DropSlot::InGroup { group, .. }) = before else {
        return false;
    };
    let Some(DragItem::Show(feed)) = state.podcasts.drag.as_ref().map(|gesture| &gesture.item)
    else {
        return false;
    };
    match state.podcasts.collection.groups.get(*group) {
        Some(FavoriteItem::Group { shows, .. }) => shows.iter().any(|url| url == feed),
        _ => false,
    }
}

// ------------------------------------------------------------
// Struct: BandSensor
// Purpose: Reports the press and the drop band from the pointer
//          position inside this row. It does not capture the
//          press, so double-click and right-click still fire.
// ------------------------------------------------------------
struct BandSensor<'a> {
    content: Element<'a, Message>,
    report: bool,
    halves: bool,
    on_press: Option<Box<dyn Fn(f32, f32) -> Message + 'a>>,
    on_band: Box<dyn Fn(DropBand, f32, f32) -> Message + 'a>,
}

fn band_sensor<'a>(
    content: impl Into<Element<'a, Message>>,
    report: bool,
    halves: bool,
    press: Option<DragItem>,
    on_band: impl Fn(DropBand, f32, f32) -> Message + 'a,
) -> BandSensor<'a> {
    let on_press = press.map(|item| {
        Box::new(move |x: f32, y: f32| {
            Message::Podcast(PodcastMessage::DragPressed {
                item: item.clone(),
                x,
                y,
            })
        }) as Box<dyn Fn(f32, f32) -> Message + 'a>
    });
    BandSensor {
        content: content.into(),
        report,
        halves,
        on_press,
        on_band: Box::new(on_band),
    }
}

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for BandSensor<'a> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        if shell.is_event_captured() {
            return;
        }
        let bounds = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(on_press) = self.on_press.as_ref() else {
                    return;
                };
                let Some(position) = cursor.position() else {
                    return;
                };
                if !bounds.contains(position) {
                    return;
                }
                shell.publish(on_press(position.x, position.y));
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if self.report => {
                let Some(local) = cursor.position_in(bounds) else {
                    return;
                };
                let Some(position) = cursor.position() else {
                    return;
                };
                let band = podcast::drop_zone(local.y, bounds.height, self.halves);
                shell.publish((self.on_band)(band, position.x, position.y));
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }
}

impl<'a> From<BandSensor<'a>> for Element<'a, Message> {
    fn from(sensor: BandSensor<'a>) -> Self {
        Element::new(sensor)
    }
}

// ------------------------------------------------------------
// Struct: GhostOverlay
// Purpose: Draws the dragged name beside the pointer. It never
//          handles the pointer, so the list under it stays live.
// ------------------------------------------------------------
struct GhostOverlay<'a> {
    content: Element<'a, Message>,
    cursor: Point,
}

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for GhostOverlay<'a> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let child = self.content.as_widget_mut().layout(
            &mut tree.children[0],
            renderer,
            &layout::Limits::new(Size::ZERO, limits.max()),
        );
        layout::Node::with_children(limits.max(), vec![child])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(child) = layout.children().next() else {
            return;
        };
        let child_bounds = child.bounds();
        let translation = Vector::new(
            self.cursor.x + 14.0 - child_bounds.x,
            self.cursor.y + 14.0 - child_bounds.y,
        );
        renderer.with_translation(translation, |renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child,
                cursor,
                viewport,
            );
        });
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        mouse::Interaction::None
    }
}

impl<'a> From<GhostOverlay<'a>> for Element<'a, Message> {
    fn from(overlay: GhostOverlay<'a>) -> Self {
        Element::new(overlay)
    }
}

// ------------------------------------------------------------
// Function: expanded_group
// Purpose: Shows in an open group sit beside a vertical rail so
//          the group reads as one expanded block.
// ------------------------------------------------------------
fn expanded_group<'a>(
    children: iced::widget::Column<'a, Message>,
    palette: AppPalette,
) -> Element<'a, Message> {
    let rail = container(iced::widget::Space::new())
        .width(2)
        .height(Length::Fill)
        .style(theme::group_rail(palette));
    row![rail, children]
        .spacing(8)
        .padding(iced::Padding::ZERO.top(2).bottom(2).left(12))
        .width(Length::Fill)
        .into()
}

fn group_header<'a>(
    state: &'a State,
    index: usize,
    name: &'a str,
    collapsed: bool,
    count: usize,
    palette: AppPalette,
) -> Element<'a, Message> {
    if state.podcasts.rename_group == Some(index) {
        return row![
            text_input("Group name", &state.podcasts.group_rename_text)
                .on_input(|value| Message::Podcast(PodcastMessage::GroupRenameInput(value)))
                .on_submit(Message::Podcast(PodcastMessage::ConfirmGroupRename))
                .width(Length::Fill)
                .padding(6),
            button(text("OK").size(12).color(palette.text))
                .padding([6, 8])
                .style(theme::quiet_button(palette))
                .on_press(Message::Podcast(PodcastMessage::ConfirmGroupRename)),
            button(text("Cancel").size(12).color(palette.text))
                .padding([6, 8])
                .style(theme::quiet_button(palette))
                .on_press(Message::Podcast(PodcastMessage::CancelGroupRename)),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center)
        .into();
    }
    let on = DropTarget::OnGroup(index);
    let after = if collapsed {
        DropTarget::Slot(DropSlot::Before(index + 1))
    } else {
        DropTarget::Slot(DropSlot::InGroup {
            group: index,
            before: 0,
        })
    };
    let hovered = state.podcasts.drop_target.as_ref() == Some(&on);
    let mark = if collapsed { "▸" } else { "▾" };
    let body = row![
        button(
            text(mark)
                .size(18)
                .width(16)
                .align_x(iced::Alignment::Center)
                .color(palette.muted),
        )
        .padding([1, 2])
        .style(theme::quiet_button(palette))
        .on_press(Message::Podcast(PodcastMessage::ToggleGroup(index))),
        text(name).size(14).color(palette.text),
        text(format!(
            "{count} {}",
            if count == 1 { "show" } else { "shows" }
        ))
        .size(12)
        .color(palette.muted),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    drag_row(
        state,
        container(body)
            .padding([2, 4])
            .width(Length::Fill)
            .style(theme::favorite_row(palette, false, false, hovered))
            .into(),
        DropTarget::Slot(DropSlot::Before(index)),
        on,
        after,
        DragItem::Group(index),
        Some(Message::Podcast(PodcastMessage::StartGroupRename(index))),
        Some(Message::OpenMenu(MenuTarget::Group(index))),
        palette,
    )
}

fn favorite_show_row<'a>(
    state: &'a State,
    show: &'a Show,
    before: DropSlot,
    after: DropSlot,
    playing: bool,
    palette: AppPalette,
) -> Element<'a, Message> {
    let selected = state.podcasts.selected.as_deref() == Some(show.feed_url.as_str());
    let on = DropTarget::OnShow(show.feed_url.clone());
    let hovered = state.podcasts.drop_target.as_ref() == Some(&on);
    let mut lines = column![wrapped_title(
        &show.title,
        13.0,
        if selected {
            palette.accent
        } else {
            palette.text
        }
    )]
    .spacing(0)
    .width(Length::Fill);
    if !show.author.is_empty() {
        lines = lines.push(text(&show.author).size(12).color(palette.muted));
    }
    drag_row(
        state,
        container(lines)
            .padding([2, 4])
            .width(Length::Fill)
            .style(theme::favorite_row(palette, selected, playing, hovered))
            .into(),
        DropTarget::Slot(before),
        on,
        DropTarget::Slot(after),
        DragItem::Show(show.feed_url.clone()),
        Some(Message::Podcast(PodcastMessage::OpenShow(
            show.feed_url.clone(),
        ))),
        Some(Message::OpenMenu(MenuTarget::Show(show.feed_url.clone()))),
        palette,
    )
}

fn result_list(state: &State, palette: AppPalette) -> Element<'_, Message> {
    let mut list = column![].spacing(2);
    for show in &state.podcasts.results {
        let selected = state.podcasts.selected.as_deref() == Some(show.feed_url.as_str());
        list = list.push(result_row(
            show,
            state.podcasts.is_favorite(&show.feed_url),
            selected,
            palette,
        ));
    }
    list.into()
}

fn result_row(
    show: &Show,
    saved: bool,
    selected: bool,
    palette: AppPalette,
) -> Element<'_, Message> {
    let marker = if saved { "Saved" } else { "Preview" };
    let marker_color = if saved { palette.accent } else { palette.muted };
    let title_color = if selected {
        palette.accent
    } else {
        palette.text
    };
    let mut lines = column![wrapped_title(&show.title, 13.0, title_color)]
        .spacing(1)
        .width(Length::Fill);
    let mut meta = row![text(marker).size(12).color(marker_color)].spacing(8);
    if !show.author.is_empty() {
        meta = meta.push(text(&show.author).size(12).color(palette.muted));
    }
    lines = lines.push(meta);
    let star = if saved {
        &icons::STAR_FILLED
    } else {
        &icons::STAR
    };
    let star_color = if saved { palette.accent } else { palette.muted };
    let row = row![
        mouse_area(lines)
            .on_press(Message::Podcast(PodcastMessage::OpenShow(
                show.feed_url.clone(),
            )))
            .interaction(iced::mouse::Interaction::Pointer),
        button(icon(star, star_color, 14.0))
            .padding(2)
            .style(theme::quiet_button(palette))
            .on_press(Message::Podcast(PodcastMessage::ToggleFavorite(
                show.feed_url.clone(),
            ))),
    ]
    .spacing(4)
    .align_y(iced::Alignment::Center)
    .width(Length::Fill);
    container(row)
        .padding([2, 6])
        .width(Length::Fill)
        .style(theme::episode_row(palette, false, selected))
        .into()
}

fn detail_switch(
    show: &Show,
    episodes_only: bool,
    palette: AppPalette,
) -> Element<'static, Message> {
    row![
        detail_tab("Show", false, episodes_only, palette),
        detail_tab("Episodes", true, episodes_only, palette),
        iced::widget::space::horizontal(),
        tooltip(
            button(icon(&icons::REFRESH, palette.text, 14.0))
                .padding(5)
                .style(theme::quiet_button(palette))
                .on_press(Message::Podcast(PodcastMessage::RefreshShow(
                    show.feed_url.clone()
                ))),
            text("Refresh show").size(12),
            tooltip::Position::Left,
        )
        .style(theme::surface_panel(palette)),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center)
    .into()
}

fn detail_tab(
    label: &'static str,
    episodes_only: bool,
    selected_episodes_only: bool,
    palette: AppPalette,
) -> Element<'static, Message> {
    tab_button(
        label,
        episodes_only == selected_episodes_only,
        Message::Podcast(PodcastMessage::SetEpisodesOnly(episodes_only)),
        palette,
    )
}

// ------------------------------------------------------------
// Function: tab_button
// Purpose: A selected tab uses the accent fill. The same button
//          switches the show summary and a stacked pane.
// ------------------------------------------------------------
pub(super) fn tab_button(
    label: impl Into<String>,
    selected: bool,
    message: Message,
    palette: AppPalette,
) -> Element<'static, Message> {
    let color = if selected {
        palette.on_accent
    } else {
        palette.text
    };
    let button = button(text(label.into()).size(12).color(color))
        .padding([4, 10])
        .on_press(message);
    if selected {
        button.style(theme::primary_button(palette)).into()
    } else {
        button.style(theme::quiet_button(palette)).into()
    }
}

fn show_summary<'a>(state: &'a State, show: &'a Show, palette: AppPalette) -> Element<'a, Message> {
    const SCROLLBAR_GUTTER: f32 = 12.0;
    let description = show.description.trim();
    let expanded = state.podcasts.description_expanded;
    responsive(move |size| {
        let width = (size.width - SCROLLBAR_GUTTER).max(0.0);
        let overflow = !description.is_empty() && description_overflows(description, width);
        let mut details = column![show_heading(state, show, palette)].spacing(8);
        if !description.is_empty() {
            let paragraph = text(description)
                .size(DESCRIPTION_SIZE)
                .line_height(Pixels(DESCRIPTION_LINE_HEIGHT))
                .wrapping(Wrapping::WordOrGlyph)
                .width(Length::Fill)
                .color(palette.text);
            let mut excerpt = container(paragraph);
            if !expanded && overflow {
                excerpt = excerpt.max_height(PREVIEW_HEIGHT).clip(true);
            }
            details = details.push(excerpt);
        }
        // Scroll long summaries while keeping the toggle and the episode list in reach.
        let details =
            scrollable(container(details).padding(iced::Padding::ZERO.right(SCROLLBAR_GUTTER)))
                .width(Length::Fill);
        let mut summary = column![container(details).max_height(size.height * 0.58)].spacing(2);
        if overflow {
            summary = summary.push(
                button(
                    text(if expanded { "Show less" } else { "Show more" })
                        .size(12)
                        .color(palette.accent),
                )
                .padding([3, 0])
                .style(theme::quiet_button(palette))
                .on_press(Message::Podcast(PodcastMessage::ToggleDescription)),
            );
        }
        summary.into()
    })
    .height(Length::Shrink)
    .into()
}

const DESCRIPTION_SIZE: f32 = 13.0;
const DESCRIPTION_LINE_HEIGHT: f32 = 18.0;
const PREVIEW_HEIGHT: f32 = 3.0 * DESCRIPTION_LINE_HEIGHT;

fn description_overflows(description: &str, width: f32) -> bool {
    type ShowParagraph = <iced::Renderer as TextRenderer>::Paragraph;
    // Measuring one extra line is enough to tell whether the preview is complete.
    let paragraph = ShowParagraph::with_text(iced::advanced::Text {
        content: description,
        bounds: Size::new(width, PREVIEW_HEIGHT + DESCRIPTION_LINE_HEIGHT),
        size: Pixels(DESCRIPTION_SIZE),
        line_height: Pixels(DESCRIPTION_LINE_HEIGHT).into(),
        font: Font::DEFAULT,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: Default::default(),
        wrapping: Wrapping::WordOrGlyph,
    });
    paragraph.min_height() > PREVIEW_HEIGHT
}

fn show_heading<'a>(state: &'a State, show: &'a Show, palette: AppPalette) -> Element<'a, Message> {
    let favorite = state.podcasts.is_favorite(&show.feed_url);
    let actions = row![
        favorite_button(show, favorite, palette),
        button(text("Add to list…").size(12))
            .padding([4, 9])
            .style(theme::secondary_button(palette))
            .on_press(Message::Saved(SavedMessage::AddToList(vec![Item::Show(
                show.feed_url.clone(),
            )]))),
    ]
    .spacing(6)
    .wrap()
    .vertical_spacing(4);
    let heading = column![
        text(&show.title)
            .size(19)
            .font(Font {
                weight: iced::font::Weight::Semibold,
                ..Font::DEFAULT
            })
            .color(palette.text)
            .wrapping(Wrapping::WordOrGlyph),
        text(episode_subtitle(show))
            .size(12)
            .color(palette.muted)
            .wrapping(Wrapping::WordOrGlyph),
        actions,
    ]
    .spacing(4)
    .width(Length::Fill);
    row![artwork(state, show, palette), heading]
        .spacing(12)
        .align_y(iced::Alignment::Start)
        .into()
}

fn episode_tools<'a>(
    state: &'a State,
    show: &'a Show,
    palette: AppPalette,
) -> Element<'a, Message> {
    let favorite = state.podcasts.is_favorite(&show.feed_url);
    let has_key =
        podcast::credentials(&state.podcasts.saved_key, &state.podcasts.saved_secret).is_some();
    let mut tools = row![
        text_input("Filter episodes", &state.podcasts.episode_filter)
            .on_input(|value| Message::Podcast(PodcastMessage::EpisodeFilterChanged(value)))
            .padding(6)
            .width(Length::Fill),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    if favorite && has_key {
        tools = tools.push(
            button(text("Load older episodes").size(12).color(palette.text))
                .padding([4, 8])
                .style(theme::quiet_button(palette))
                .on_press(Message::Podcast(PodcastMessage::LoadOlder(
                    show.feed_url.clone(),
                ))),
        );
    }
    tools.into()
}

fn favorite_button(show: &Show, favorite: bool, palette: AppPalette) -> Element<'_, Message> {
    let message = Message::Podcast(PodcastMessage::ToggleFavorite(show.feed_url.clone()));
    if favorite {
        button(
            row![
                icon(&icons::STAR_FILLED, palette.accent, 13.0),
                text("Remove from favorites").size(12),
            ]
            .spacing(5)
            .align_y(iced::Alignment::Center),
        )
        .padding([4, 9])
        .style(theme::secondary_button(palette))
        .on_press(message)
        .into()
    } else {
        button(text("Add to favorites").size(12).color(palette.on_accent))
            .padding([4, 9])
            .style(theme::primary_button(palette))
            .on_press(message)
            .into()
    }
}

fn artwork<'a>(state: &'a State, show: &'a Show, palette: AppPalette) -> Element<'a, Message> {
    const SIZE: u32 = 64;
    let handle = show
        .image_url
        .as_ref()
        .and_then(|url| state.artwork.get(url));
    if let Some(handle) = handle {
        iced::widget::image(handle.clone())
            .width(SIZE)
            .height(SIZE)
            .border_radius(6)
            .content_fit(iced::ContentFit::Cover)
            .into()
    } else {
        container(icon(&icons::NOTE, palette.muted, 24.0))
            .width(SIZE)
            .height(SIZE)
            .style(move |_| container::Style {
                background: Some(palette.surface_alt.into()),
                border: iced::border::rounded(6),
                ..Default::default()
            })
            .align_x(iced::Alignment::Center)
            .align_y(iced::Alignment::Center)
            .into()
    }
}

fn episode_subtitle(show: &Show) -> String {
    let count = format!("{} episodes", show.episodes.len());
    let dates: Vec<i64> = show
        .episodes
        .iter()
        .filter_map(|episode| episode.published_secs)
        .collect();
    let span = dates
        .iter()
        .copied()
        .min()
        .zip(dates.iter().copied().max())
        .map(|(oldest, newest)| format_date_span(oldest, newest));
    match (show.author.is_empty(), span) {
        (false, Some(span)) => format!("{} · {} · {}", show.author, count, span),
        (true, Some(span)) => format!("{count} · {span}"),
        (false, None) => format!("{} · {count}", show.author),
        (true, None) => count,
    }
}

fn episode_row<'a>(
    state: &'a State,
    feed_url: &'a str,
    episode: &'a Episode,
    phase: Phase,
    palette: AppPalette,
) -> Element<'a, Message> {
    let current = is_current_episode(state, episode);
    let selected = state
        .podcasts
        .selected_episode
        .as_ref()
        .is_some_and(|(selected_feed, guid)| selected_feed == feed_url && guid == &episode.guid);
    let key = podcast::PodcastState::progress_key(feed_url, &episode.guid);
    let download = state.podcasts.progress.get(&key).copied();
    let mark = episode_mark(state, episode, current);
    let published = episode.published_secs.map(format_date).unwrap_or_default();
    let title_color = if current {
        palette.accent
    } else {
        palette.text
    };
    let play_icon = if current && phase == Phase::Playing {
        &icons::PAUSE
    } else {
        &icons::PLAY
    };
    let play_message = if current && matches!(phase, Phase::Playing | Phase::Paused) {
        Message::TogglePlay
    } else {
        Message::Podcast(PodcastMessage::PlayEpisode {
            feed_url: feed_url.to_string(),
            guid: episode.guid.clone(),
            from_start: false,
        })
    };
    let menu = Message::OpenMenu(MenuTarget::Episode {
        feed_url: feed_url.to_string(),
        guid: episode.guid.clone(),
    });
    let mut meta_parts = Vec::new();
    if !published.is_empty() {
        meta_parts.push(published);
    }
    meta_parts.push(format_time(episode.duration()));
    let mut meta = row![text(meta_parts.join(" · ")).size(12).color(palette.muted)]
        .spacing(6)
        .align_y(iced::Alignment::Center);
    if let Some((note, note_color)) = episode_note(state, episode, current, phase, mark, palette) {
        meta = meta.push(text("·").size(12).color(palette.muted));
        meta = meta.push(text(note).size(12).color(note_color));
    }
    let top = row![
        button(icon(play_icon, palette.text, 13.0))
            .padding(2)
            .style(theme::quiet_button(palette))
            .on_press(play_message),
        listen_mark(feed_url, episode, mark, palette),
        super::saved_view::episode_star(
            EpisodeKey::new(feed_url, &episode.guid),
            state
                .podcasts
                .collection
                .favorite_episode(feed_url, episode),
            palette,
        ),
        meta,
        iced::widget::Space::new().width(Length::Fill),
        download_button(feed_url, episode, download, palette),
        button(text("⋯").size(14).color(palette.text))
            .padding([2, 5])
            .style(theme::quiet_button(palette))
            .on_press(menu.clone()),
    ]
    .spacing(2)
    .align_y(iced::Alignment::Center)
    .width(Length::Fill);
    let body = column![top, wrapped_title(&episode.title, 13.0, title_color)]
        .spacing(2)
        .width(Length::Fill);
    let area = mouse_area(body)
        .on_press(Message::Podcast(PodcastMessage::SelectEpisode {
            feed_url: feed_url.to_string(),
            guid: episode.guid.clone(),
        }))
        .on_double_click(Message::Podcast(PodcastMessage::PlayEpisode {
            feed_url: feed_url.to_string(),
            guid: episode.guid.clone(),
            from_start: false,
        }))
        .on_right_press(menu)
        .interaction(iced::mouse::Interaction::Pointer);
    container(area)
        .padding([1, 6])
        .width(Length::Fill)
        .style(theme::episode_row(palette, current, selected))
        .into()
}

fn episode_mark(state: &State, episode: &Episode, current: bool) -> ListenState {
    let saved = podcast::listen_state(&state.podcasts.listening, &episode.audio_url);
    if saved == ListenState::Finished {
        return ListenState::Finished;
    }
    if current && state.position.as_secs_f32() >= 1.0 {
        return ListenState::Started;
    }
    saved
}

fn listen_mark<'a>(
    feed_url: &'a str,
    episode: &'a Episode,
    mark: ListenState,
    palette: AppPalette,
) -> Element<'a, Message> {
    let (glyph, color) = match mark {
        ListenState::Finished => ("✓", palette.accent),
        ListenState::Started => ("●", palette.accent),
        ListenState::New => ("○", palette.muted),
    };
    button(
        text(glyph)
            .size(13)
            .width(14)
            .align_x(iced::Alignment::Center)
            .color(color),
    )
    .padding([1, 2])
    .style(theme::quiet_button(palette))
    .on_press(Message::Podcast(PodcastMessage::MarkPlayed {
        feed_url: feed_url.to_string(),
        guid: episode.guid.clone(),
        played: mark != ListenState::Finished,
    }))
    .into()
}

fn episode_note(
    state: &State,
    episode: &Episode,
    current: bool,
    phase: Phase,
    mark: ListenState,
    palette: AppPalette,
) -> Option<(String, iced::Color)> {
    if current {
        let label = match phase {
            Phase::Loading => "Loading...",
            Phase::Playing => "Playing",
            Phase::Paused => "Paused",
            Phase::Stopped => "Stopped",
        };
        return Some((label.to_string(), palette.accent));
    }
    if mark == ListenState::Started
        && let Some(saved) = state.podcasts.listening.positions.get(&episode.audio_url)
    {
        return Some((
            remaining_label(episode.duration_secs, *saved),
            palette.muted,
        ));
    }
    None
}

fn remaining_label(duration_secs: u64, saved_secs: f32) -> String {
    if duration_secs == 0 {
        return format!(
            "at {}",
            format_time(std::time::Duration::from_secs_f32(saved_secs))
        );
    }
    let left = duration_secs.saturating_sub(saved_secs.round().max(0.0) as u64);
    format!("{} left", format_time(std::time::Duration::from_secs(left)))
}

fn download_button<'a>(
    feed_url: &'a str,
    episode: &'a Episode,
    download: Option<f32>,
    palette: AppPalette,
) -> Element<'a, Message> {
    if let Some(fraction) = download {
        return text(format!("{}%", (fraction * 100.0).round() as u8))
            .size(12)
            .color(palette.muted)
            .into();
    }
    if episode.is_downloaded() {
        return text("Saved").size(12).color(palette.accent).into();
    }
    button(text("↓").size(13).color(palette.text))
        .padding([2, 6])
        .style(theme::quiet_button(palette))
        .on_press(Message::Podcast(PodcastMessage::DownloadEpisode {
            feed_url: feed_url.to_string(),
            guid: episode.guid.clone(),
        }))
        .into()
}

fn wrapped_title(label: &str, size: f32, color: iced::Color) -> Element<'_, Message> {
    text(label.to_string())
        .size(size)
        .color(color)
        .wrapping(Wrapping::WordOrGlyph)
        .width(Length::Fill)
        .into()
}

fn is_current_episode(state: &State, episode: &Episode) -> bool {
    if state.saved.playback.is_some() {
        return false;
    }
    let Some(track) = state.queue.current() else {
        return false;
    };
    if track.stream_url.as_deref() == Some(episode.audio_url.as_str()) {
        return true;
    }
    episode
        .local_path
        .as_ref()
        .is_some_and(|path| !path.as_os_str().is_empty() && path == &track.path)
}
