// ------------------------------------------------------------
// Module: layout
// Purpose: The three podcast panes and the saved split tree.
//          A missing or broken file falls back to the default.
// ------------------------------------------------------------

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use iced::widget::pane_grid::{self, Axis, Configuration, Node, Region, Target};
use serde::{Deserialize, Serialize};

use crate::config;

// ------------------------------------------------------------
// Enum: PodcastPane
// Purpose: Which tool a pane is showing. The grid can move them;
//          it cannot create a second copy of one.
// ------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PodcastPane {
    Favorites,
    Search,
    Detail,
}

// ------------------------------------------------------------
// Struct: PaneTabs
// Purpose: The tools stacked in one pane. `active` is the one
//          the pane is showing.
// ------------------------------------------------------------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneTabs {
    tabs: Vec<PodcastPane>,
    active: PodcastPane,
}

impl PaneTabs {
    pub fn single(kind: PodcastPane) -> Self {
        Self {
            tabs: vec![kind],
            active: kind,
        }
    }

    pub fn tabs(&self) -> &[PodcastPane] {
        &self.tabs
    }

    pub fn active(&self) -> PodcastPane {
        self.active
    }

    pub fn select(&mut self, kind: PodcastPane) {
        if self.tabs.contains(&kind) {
            self.active = kind;
        }
    }

    // --------------------------------------------------------
    // Method: push
    // Purpose: Adds a tool and shows it. A tool already in this
    //          pane is only made active.
    // --------------------------------------------------------
    pub fn push(&mut self, kind: PodcastPane) {
        if !self.tabs.contains(&kind) {
            self.tabs.push(kind);
        }
        self.active = kind;
    }

    // --------------------------------------------------------
    // Method: take_active
    // Purpose: Removes the tool on screen. The next tool in the
    //          list takes its place, or the last one when the
    //          active tool was at the end.
    // --------------------------------------------------------
    pub fn take_active(&mut self) -> Option<PodcastPane> {
        let index = self.tabs.iter().position(|tab| *tab == self.active)?;
        let taken = self.tabs.remove(index);
        if let Some(next) = self
            .tabs
            .get(index)
            .copied()
            .or_else(|| self.tabs.last().copied())
        {
            self.active = next;
        }
        Some(taken)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SavedNode {
    Split {
        axis: SavedAxis,
        ratio: f32,
        a: Box<SavedNode>,
        b: Box<SavedNode>,
    },
    Pane(PodcastPane),
    Tabs {
        tabs: Vec<PodcastPane>,
        active: PodcastPane,
    },
}

pub fn load_panes() -> pane_grid::State<PaneTabs> {
    panes_from_path(&config::layout_path())
}

pub fn save_panes(state: &pane_grid::State<PaneTabs>) -> std::io::Result<()> {
    let Some(saved) = capture(state) else {
        return Ok(());
    };
    save_to(&config::layout_path(), &saved)
}

fn panes_from_path(path: &Path) -> pane_grid::State<PaneTabs> {
    let Ok(text) = fs::read_to_string(path) else {
        return default_panes();
    };
    panes_from_json(&text)
}

pub fn panes_from_json(text: &str) -> pane_grid::State<PaneTabs> {
    let Ok(saved) = serde_json::from_str::<SavedNode>(text) else {
        return default_panes();
    };
    if !is_valid(&saved) {
        return default_panes();
    }
    pane_grid::State::with_configuration(to_configuration(saved))
}

pub fn default_panes() -> pane_grid::State<PaneTabs> {
    pane_grid::State::with_configuration(to_configuration(default_saved()))
}

// ------------------------------------------------------------
// Function: default_saved
// Purpose: Favorites over Search on the left, episodes on the right.
// ------------------------------------------------------------
pub fn default_saved() -> SavedNode {
    SavedNode::Split {
        axis: SavedAxis::Vertical,
        ratio: 0.32,
        a: Box::new(SavedNode::Split {
            axis: SavedAxis::Horizontal,
            ratio: 0.6,
            a: Box::new(SavedNode::Pane(PodcastPane::Favorites)),
            b: Box::new(SavedNode::Pane(PodcastPane::Search)),
        }),
        b: Box::new(SavedNode::Pane(PodcastPane::Detail)),
    }
}

// ------------------------------------------------------------
// Function: capture
// Purpose: Reads the live split tree back into the saved form.
// ------------------------------------------------------------
pub fn capture(state: &pane_grid::State<PaneTabs>) -> Option<SavedNode> {
    node_to_saved(state.layout(), state)
}

fn node_to_saved(node: &Node, state: &pane_grid::State<PaneTabs>) -> Option<SavedNode> {
    match node {
        Node::Split {
            axis, ratio, a, b, ..
        } => Some(SavedNode::Split {
            axis: match axis {
                Axis::Horizontal => SavedAxis::Horizontal,
                Axis::Vertical => SavedAxis::Vertical,
            },
            ratio: *ratio,
            a: Box::new(node_to_saved(a, state)?),
            b: Box::new(node_to_saved(b, state)?),
        }),
        Node::Pane(pane) => {
            let tabs = state.get(*pane)?;
            let kinds = tabs.tabs().to_vec();
            let active = tabs.active();
            match kinds.as_slice() {
                [] => None,
                [kind] => Some(SavedNode::Pane(*kind)),
                _ => Some(SavedNode::Tabs {
                    tabs: kinds,
                    active,
                }),
            }
        }
    }
}

// ------------------------------------------------------------
// Function: drop_pane
// Purpose: A drop on the middle of another pane adds the active
//          tool as a tab. A drop on an edge moves one tab out
//          when the pane has several, and the whole pane when
//          it has one.
// ------------------------------------------------------------
pub fn drop_pane(state: &mut pane_grid::State<PaneTabs>, pane: pane_grid::Pane, target: Target) {
    if let Target::Pane(target_pane, Region::Center) = target {
        if target_pane != pane {
            merge_tab(state, pane, target_pane);
        }
        return;
    }
    if state.get(pane).is_some_and(|tabs| tabs.tabs().len() > 1) {
        split_active_tab(state, pane, target);
        return;
    }
    state.drop(pane, target);
}

fn merge_tab(
    state: &mut pane_grid::State<PaneTabs>,
    pane: pane_grid::Pane,
    target: pane_grid::Pane,
) {
    let Some(kind) = state.get_mut(pane).and_then(PaneTabs::take_active) else {
        return;
    };
    if state.get(pane).is_some_and(|tabs| tabs.tabs().is_empty()) {
        let _ = state.close(pane);
    }
    if let Some(tabs) = state.get_mut(target) {
        tabs.push(kind);
    }
}

fn split_active_tab(state: &mut pane_grid::State<PaneTabs>, pane: pane_grid::Pane, target: Target) {
    let Some(kind) = state.get_mut(pane).and_then(PaneTabs::take_active) else {
        return;
    };
    match state.split(Axis::Horizontal, pane, PaneTabs::single(kind)) {
        Some((split_off, _)) => state.drop(split_off, target),
        None => {
            if let Some(tabs) = state.get_mut(pane) {
                tabs.push(kind);
            }
        }
    }
}

fn is_valid(node: &SavedNode) -> bool {
    let mut panes = Vec::new();
    if !collect(node, &mut panes) {
        return false;
    }
    let unique: BTreeSet<_> = panes.iter().copied().collect();
    panes.len() == 3
        && unique.len() == 3
        && unique.contains(&PodcastPane::Favorites)
        && unique.contains(&PodcastPane::Search)
        && unique.contains(&PodcastPane::Detail)
}

fn collect(node: &SavedNode, panes: &mut Vec<PodcastPane>) -> bool {
    match node {
        SavedNode::Pane(kind) => {
            panes.push(*kind);
            true
        }
        SavedNode::Tabs { tabs, active } => {
            if tabs.is_empty() || !tabs.contains(active) {
                return false;
            }
            panes.extend(tabs.iter().copied());
            true
        }
        SavedNode::Split { ratio, a, b, .. } => {
            ratio.is_finite()
                && (0.0..1.0).contains(ratio)
                && collect(a, panes)
                && collect(b, panes)
        }
    }
}

fn to_configuration(node: SavedNode) -> Configuration<PaneTabs> {
    match node {
        SavedNode::Pane(kind) => Configuration::Pane(PaneTabs::single(kind)),
        SavedNode::Tabs { tabs, active } => Configuration::Pane(PaneTabs { tabs, active }),
        SavedNode::Split { axis, ratio, a, b } => Configuration::Split {
            axis: match axis {
                SavedAxis::Horizontal => Axis::Horizontal,
                SavedAxis::Vertical => Axis::Vertical,
            },
            ratio,
            a: Box::new(to_configuration(*a)),
            b: Box::new(to_configuration(*b)),
        },
    }
}

fn save_to(path: &Path, node: &SavedNode) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(node).map_err(std::io::Error::other)?;
    fs::write(path, json)
}

#[cfg(test)]
mod tests {
    use iced::widget::pane_grid::{Edge, Pane, Region, Target};

    use super::*;

    #[test]
    fn default_layout_round_trips() {
        let state = default_panes();
        let saved = capture(&state).expect("default panes");
        assert_eq!(saved, default_saved());
        let again = capture(&pane_grid::State::with_configuration(to_configuration(
            saved.clone(),
        )))
        .expect("restored panes");
        assert_eq!(again, saved);
    }

    #[test]
    fn corrupt_layout_uses_the_default() {
        let state = panes_from_json("{not json");
        assert_eq!(capture(&state), Some(default_saved()));
        let duplicate = r#"{"Pane":"Favorites"}"#;
        let state = panes_from_json(duplicate);
        assert_eq!(capture(&state), Some(default_saved()));
    }

    #[test]
    fn center_drop_merges_a_single_tab_and_closes_its_pane() {
        let mut state = default_panes();
        let favorites = pane_holding(&state, PodcastPane::Favorites);
        let search = pane_holding(&state, PodcastPane::Search);
        drop_pane(&mut state, favorites, Target::Pane(search, Region::Center));
        assert_eq!(
            capture(&state),
            Some(SavedNode::Split {
                axis: SavedAxis::Vertical,
                ratio: 0.32,
                a: Box::new(SavedNode::Tabs {
                    tabs: vec![PodcastPane::Search, PodcastPane::Favorites],
                    active: PodcastPane::Favorites,
                }),
                b: Box::new(SavedNode::Pane(PodcastPane::Detail)),
            })
        );
    }

    #[test]
    fn center_drop_from_several_tabs_moves_only_the_active_one() {
        let mut state = merged_favorites_into_search();
        let tabbed = pane_holding(&state, PodcastPane::Favorites);
        let detail = pane_holding(&state, PodcastPane::Detail);
        drop_pane(&mut state, tabbed, Target::Pane(detail, Region::Center));
        assert_eq!(
            capture(&state),
            Some(SavedNode::Split {
                axis: SavedAxis::Vertical,
                ratio: 0.32,
                a: Box::new(SavedNode::Pane(PodcastPane::Search)),
                b: Box::new(SavedNode::Tabs {
                    tabs: vec![PodcastPane::Detail, PodcastPane::Favorites],
                    active: PodcastPane::Favorites,
                }),
            })
        );
    }

    #[test]
    fn edge_drop_from_several_tabs_splits_out_the_active_one() {
        let mut state = merged_favorites_into_search();
        let tabbed = pane_holding(&state, PodcastPane::Favorites);
        let detail = pane_holding(&state, PodcastPane::Detail);
        drop_pane(
            &mut state,
            tabbed,
            Target::Pane(detail, Region::Edge(Edge::Left)),
        );
        assert_eq!(
            capture(&state),
            Some(SavedNode::Split {
                axis: SavedAxis::Vertical,
                ratio: 0.32,
                a: Box::new(SavedNode::Pane(PodcastPane::Search)),
                b: Box::new(SavedNode::Split {
                    axis: SavedAxis::Vertical,
                    ratio: 0.5,
                    a: Box::new(SavedNode::Pane(PodcastPane::Favorites)),
                    b: Box::new(SavedNode::Pane(PodcastPane::Detail)),
                }),
            })
        );
    }

    #[test]
    fn tabs_round_trip_and_old_pane_json_still_loads() {
        let saved = capture(&merged_favorites_into_search()).expect("tabs");
        let again = capture(&pane_grid::State::with_configuration(to_configuration(
            saved.clone(),
        )))
        .expect("restored tabs");
        assert_eq!(again, saved);

        let old = serde_json::to_string(&default_saved()).expect("old json");
        assert!(old.contains("\"Pane\":\"Favorites\""));
        assert!(!old.contains("Tabs"));
        assert_eq!(capture(&panes_from_json(&old)), Some(default_saved()));
    }

    #[test]
    fn invalid_tabs_use_the_default() {
        let duplicated = r#"{"Split":{"axis":"Vertical","ratio":0.5,"a":{"Split":{"axis":"Horizontal","ratio":0.5,"a":{"Pane":"Favorites"},"b":{"Pane":"Search"}}},"b":{"Split":{"axis":"Horizontal","ratio":0.5,"a":{"Pane":"Detail"},"b":{"Pane":"Favorites"}}}}}"#;
        let empty = r#"{"Tabs":{"tabs":[],"active":"Favorites"}}"#;
        let missing_active = r#"{"Split":{"axis":"Vertical","ratio":0.5,"a":{"Tabs":{"tabs":["Favorites","Search"],"active":"Detail"}},"b":{"Pane":"Detail"}}}"#;
        for text in [duplicated, empty, missing_active] {
            assert_eq!(capture(&panes_from_json(text)), Some(default_saved()));
        }
    }

    fn pane_holding(state: &pane_grid::State<PaneTabs>, kind: PodcastPane) -> Pane {
        state
            .iter()
            .find(|(_, tabs)| tabs.tabs().contains(&kind))
            .map(|(pane, _)| *pane)
            .expect("pane")
    }

    fn merged_favorites_into_search() -> pane_grid::State<PaneTabs> {
        let mut state = default_panes();
        let favorites = pane_holding(&state, PodcastPane::Favorites);
        let search = pane_holding(&state, PodcastPane::Search);
        drop_pane(&mut state, favorites, Target::Pane(search, Region::Center));
        state
    }
}
