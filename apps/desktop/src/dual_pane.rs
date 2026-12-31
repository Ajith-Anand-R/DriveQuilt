//! Secondary pane state for Dual-Pane Explorer browsing.
//!
//! Keeps an independent tab list, back/forward history, selection set, sorting,
//! and virtualized scroll offset so single-pane behavior stays completely untouched.

use std::collections::BTreeSet;

use crate::backend::ExplorerEntry;
use crate::state::{ExplorerTab, SortColumn, SortDir};

/// Complete independent state for the right-hand pane in Dual-Pane Explorer mode.
#[derive(Debug, Clone)]
pub(crate) struct SecondaryPaneState {
    pub(crate) tabs: Vec<ExplorerTab>,
    pub(crate) active_tab: usize,
    pub(crate) current_path: String,
    pub(crate) nav_back: Vec<String>,
    pub(crate) nav_forward: Vec<String>,
    pub(crate) entries: Vec<ExplorerEntry>,
    pub(crate) loading: bool,
    pub(crate) offline: bool,
    pub(crate) selected_paths: BTreeSet<String>,
    pub(crate) sort_col: SortColumn,
    pub(crate) sort_dir: SortDir,
    pub(crate) scroll_y: f32,
}

impl Default for SecondaryPaneState {
    fn default() -> Self {
        Self {
            tabs: vec![ExplorerTab {
                path: "/".to_owned(),
                back: Vec::new(),
                forward: Vec::new(),
            }],
            active_tab: 0,
            current_path: "/".to_owned(),
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            entries: Vec::new(),
            loading: false,
            offline: false,
            selected_paths: BTreeSet::new(),
            sort_col: SortColumn::Name,
            sort_dir: SortDir::Asc,
            scroll_y: 0.0,
        }
    }
}

impl SecondaryPaneState {
    /// Opens a new tab initialized at the current path and preserves the previous tab's history.
    pub(crate) fn new_tab(&mut self) {
        if let Some(cur) = self.tabs.get_mut(self.active_tab) {
            cur.path.clone_from(&self.current_path);
            cur.back.clone_from(&self.nav_back);
            cur.forward.clone_from(&self.nav_forward);
        }
        self.nav_back.clear();
        self.nav_forward.clear();
        self.tabs.push(ExplorerTab {
            path: self.current_path.clone(),
            back: Vec::new(),
            forward: Vec::new(),
        });
        self.active_tab = self.tabs.len() - 1;
    }

    /// Switches to `idx`, saving the outgoing tab's path and history. Returns target path to load.
    pub(crate) fn switch_tab(&mut self, idx: usize) -> Option<String> {
        if idx >= self.tabs.len() || idx == self.active_tab {
            return None;
        }
        if let Some(cur) = self.tabs.get_mut(self.active_tab) {
            cur.path.clone_from(&self.current_path);
            cur.back.clone_from(&self.nav_back);
            cur.forward.clone_from(&self.nav_forward);
        }
        self.active_tab = idx;
        let next = self.tabs[idx].clone();
        self.nav_back = next.back;
        self.nav_forward = next.forward;
        self.current_path.clone_from(&next.path);
        self.selected_paths.clear();
        self.loading = true;
        Some(next.path)
    }

    /// Closes tab `idx` while keeping the active tab index accurate.
    /// Returns `Some(path)` only if the active tab itself was closed and a replacement must load.
    pub(crate) fn close_tab(&mut self, idx: usize) -> Option<String> {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return None;
        }
        self.tabs.remove(idx);
        if idx < self.active_tab {
            self.active_tab -= 1;
            return None;
        }
        if idx > self.active_tab {
            return None;
        }
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
        let next = self.tabs[self.active_tab].clone();
        self.nav_back = next.back;
        self.nav_forward = next.forward;
        self.current_path.clone_from(&next.path);
        self.selected_paths.clear();
        self.loading = true;
        Some(next.path)
    }

    /// Prepares navigation to `path`, pushing the outgoing path onto `nav_back`.
    pub(crate) fn begin_navigate(&mut self, path: &str) {
        if path != self.current_path {
            self.nav_back.push(self.current_path.clone());
            self.nav_forward.clear();
        }
        self.set_active_path(path);
    }

    /// Updates active path and active tab record without mutating history.
    pub(crate) fn set_active_path(&mut self, path: &str) {
        self.current_path.clear();
        self.current_path.push_str(path);
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.path.clear();
            tab.path.push_str(path);
        }
        self.selected_paths.clear();
        self.loading = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_pane_tabs_history_and_close_behave_independently() {
        let mut p = SecondaryPaneState::default();
        p.begin_navigate("/docs");
        p.begin_navigate("/docs/work");
        assert_eq!(p.current_path, "/docs/work");
        assert_eq!(p.nav_back, vec!["/", "/docs"]);

        p.new_tab();
        assert_eq!(p.tabs.len(), 2);
        assert_eq!(p.active_tab, 1);
        assert_eq!(p.nav_back, Vec::<String>::new());

        p.begin_navigate("/media");
        assert_eq!(p.close_tab(0), None);
        assert_eq!(p.tabs.len(), 1);
        assert_eq!(p.active_tab, 0);
        assert_eq!(p.current_path, "/media");
        assert_eq!(p.close_tab(0), None);
        assert_eq!(p.tabs.len(), 1);
    }
}
