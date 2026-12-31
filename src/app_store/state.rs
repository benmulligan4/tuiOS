/// App Store state — enums and structs for the App Store UI.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use serde_json::Value;
use unicode_width::UnicodeWidthChar;

/// Split a log line into the rows it takes in a terminal pane `width` columns wide.
/// Continuation rows are indented further so they read as part of the same line.
fn wrap_log_line(line: &str, width: usize) -> Vec<String> {
    // Tabs would otherwise be dropped when drawn, along with any other control character
    let text: String = line.replace('\t', "    ").chars().filter(|c| !c.is_control()).collect();
    let mut rest = text.as_str();
    let mut indent = "  ";
    let mut rows = Vec::new();
    loop {
        let room = width.saturating_sub(indent.len()).max(1);
        let mut used = 0;
        let overflow = rest.char_indices().find(|(_, c)| {
            used += c.width().unwrap_or(0);
            used > room
        });
        let Some((mut cut, next)) = overflow else {
            rows.push(format!("{indent}{rest}"));
            return rows;
        };
        // Break between words where possible; a longer word is split at the edge
        let end = if next == ' ' { cut + 1 } else { cut };
        match rest[..end].rfind(' ') {
            Some(space) if !rest[..space].trim().is_empty() => cut = space,
            _ => cut = cut.max(rest.chars().next().map_or(0, char::len_utf8)),
        }
        rows.push(format!("{indent}{}", rest[..cut].trim_end()));
        rest = rest[cut..].trim_start();
        if rest.is_empty() {
            return rows;
        }
        indent = "    ";
    }
}

/// True for the two categories reserved for apps/dashboards that ship with tuiOS.
pub fn is_builtin_category(category: &str) -> bool {
    category == crate::tuios::registry::BUILTIN_APP_CATEGORY
        || category == crate::tuios::registry::BUILTIN_DASHBOARD_CATEGORY
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    AtoZ,
    Author,
    RecentlyInstalled,
    Favourites,
}

impl SortMode {
    #[allow(dead_code)]
    pub const ALL: &'static [SortMode] = &[
        SortMode::AtoZ,
        SortMode::Author,
        SortMode::RecentlyInstalled,
        SortMode::Favourites,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            SortMode::AtoZ => "A to Z",
            SortMode::Author => "Author",
            SortMode::RecentlyInstalled => "Recently Installed",
            SortMode::Favourites => "Favourites First",
        }
    }

    #[allow(dead_code)]
    pub fn next(&self) -> SortMode {
        match self {
            SortMode::AtoZ => SortMode::Author,
            SortMode::Author => SortMode::RecentlyInstalled,
            SortMode::RecentlyInstalled => SortMode::Favourites,
            SortMode::Favourites => SortMode::AtoZ,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallLocation {
    Global,
    Local,
    Git,
}

impl InstallLocation {
    pub fn label(&self) -> &'static str {
        match self {
            InstallLocation::Global => "PATH (cargo install)",
            InstallLocation::Git => "PATH from Git (cargo install --git)",
            InstallLocation::Local => "Downloads (git clone + build)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallStatus {
    NotInstalled,
    Global(String),
    Local(String),
    Both(String, String),
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ConfirmAction {
    UninstallGlobal(String),
    UninstallLocal(String),
    UninstallChoose(String),
    ClearQueue,
    /// "Open in md-tui" was chosen but md-tui isn't installed
    InstallMdTui,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum AppStoreFocus {
    LeftPane,
    RightPane,
    SearchBar,
    FilterPanel,
    ConfirmDialog,
    InstallLocationDialog,
    BrowserButton,
    Terminal,
    Queue,
}

/// How much vertical space one of the three right-hand panes is taking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSize {
    /// Collapsed to a single line that can still be focused
    Minimised,
    Normal,
    /// Terminal only — also takes over the Details pane's space
    Expanded,
}

#[derive(Debug, Clone)]
pub enum LeftRowKind {
    CategoryHeader(String),
    App(String),
    Spacer,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct AppStoreState {
    pub focus: AppStoreFocus,
    pub left_cursor: usize,
    /// First visible app-list row; the renderer moves it to keep the cursor on screen
    pub left_scroll: std::cell::Cell<usize>,
    pub right_scroll: usize,
    pub sort_mode: SortMode,
    /// Group the app list under collapsible category headers, with the active
    /// sort applied inside each group.
    pub group_by_category: bool,
    pub filter_panel_open: bool,
    pub filter_panel_cursor: usize,
    pub sort_dropdown_open: bool,
    pub sort_dropdown_cursor: usize,
    pub filter_show_installed: bool,
    pub filter_show_uninstalled: bool,
    pub filter_favourites_only: bool,
    pub filter_categories: HashSet<String>,
    pub search_query: String,
    pub search_active: bool,
    pub terminal_scroll: usize,
    /// Follow the tail of the log instead of holding the manual scroll position
    pub terminal_follow: bool,
    /// Viewport size recorded by the renderer, so key handling can clamp scrolling
    pub terminal_view_height: std::cell::Cell<usize>,
    pub terminal_view_width: std::cell::Cell<usize>,
    /// Queue item whose log the terminal is showing; None follows the running job
    pub viewing_item: Option<u64>,
    pub queue: super::queue::InstallQueue,
    pub confirm_dialog: Option<ConfirmAction>,
    pub confirm_cursor: usize,
    pub install_location_dialog: bool,
    pub install_location_cursor: usize,
    /// Context line shown inside the install dialog, e.g. after adding from the browser
    pub install_dialog_note: Option<String>,
    /// Methods the dialog should flag red as having failed before
    pub install_dialog_failed: Vec<InstallLocation>,
    /// Failed or cancelled queue row being retried; removed once a new job is queued
    pub retry_item_id: Option<u64>,
    pub available_install_methods: Vec<InstallLocation>,
    pub computed_app_list: Vec<String>,
    pub left_visible_rows: Vec<LeftRowKind>,
    pub collapsed_store_categories: HashSet<String>,
    pub install_statuses: HashMap<String, InstallStatus>,
    pub right_action_cursor: usize,
    pub in_right_actions: bool,
    /// App whose details are unfolded while the compact view is on
    pub details_expanded: Option<String>,
    /// The cursor is on the compact view's Show/Hide row, which sits above the actions
    pub details_toggle_focused: bool,
    /// Line of that row, recorded by the renderer; None when the compact view is off
    pub details_toggle_line: std::cell::Cell<Option<usize>>,
    /// Details pane geometry recorded by the renderer, so key handling can keep
    /// the focused action button on screen.
    pub right_action_lines: std::cell::RefCell<Vec<usize>>,
    pub right_view_height: std::cell::Cell<usize>,
    pub right_total_lines: std::cell::Cell<usize>,
    /// Collapse/expand state of the Details, Terminal and Install Queue panes
    pub details_size: PaneSize,
    pub terminal_size: PaneSize,
    pub queue_size: PaneSize,
    /// Shared output buffer for background install/uninstall thread
    pub thread_output: Arc<Mutex<Vec<String>>>,
    /// Signals that the background operation has completed
    pub thread_done: Arc<AtomicBool>,
    /// Signals whether the operation succeeded
    pub thread_success: Arc<AtomicBool>,
    /// Warning raised by the background operation, e.g. files left behind because
    /// they were still in use. Shown as a popup when the operation finishes.
    pub thread_warning: Arc<Mutex<Option<String>>>,
    /// App queued for installation from the browser, independent of the left-pane cursor
    pub pending_install_key: Option<String>,
    /// Cargo bin directory contents captured before the running install started
    pub pre_install_bins: HashSet<String>,
    pub failed_installs: HashSet<String>,
    /// Awesome Ratatui browser state
    pub browser: super::awesome_ratatui_manager::BrowserState,
    /// README viewer open in the Details pane or the browser's detail view
    pub readme: Option<super::readme_manager::ReadmeView>,
    /// Progress of the running "Download READMEs" job, shown on the browser button
    pub readme_progress: Option<super::readme_manager::ReadmeProgress>,
    /// Cached README for the main loop to open in md-tui: (file, slug)
    pub pending_readme_launch: Option<(std::path::PathBuf, String)>,
    /// md-tui session opened from the viewer; closing it returns to the App Store
    pub readme_return: Option<u64>,
}

impl AppStoreState {
    pub fn new() -> Self {
        Self {
            focus: AppStoreFocus::LeftPane,
            left_cursor: 0,
            left_scroll: std::cell::Cell::new(0),
            right_scroll: 0,
            sort_mode: SortMode::AtoZ,
            group_by_category: true,
            filter_panel_open: false,
            filter_panel_cursor: 0,
            sort_dropdown_open: false,
            sort_dropdown_cursor: 0,
            filter_show_installed: true,
            filter_show_uninstalled: true,
            filter_favourites_only: false,
            filter_categories: HashSet::new(),
            search_query: String::new(),
            search_active: false,
            terminal_scroll: 0,
            terminal_follow: true,
            terminal_view_height: std::cell::Cell::new(10),
            terminal_view_width: std::cell::Cell::new(80),
            viewing_item: None,
            queue: super::queue::InstallQueue::new(),
            confirm_dialog: None,
            confirm_cursor: 0,
            install_location_dialog: false,
            install_location_cursor: 0,
            install_dialog_note: None,
            install_dialog_failed: Vec::new(),
            retry_item_id: None,
            available_install_methods: Vec::new(),
            computed_app_list: Vec::new(),
            left_visible_rows: Vec::new(),
            collapsed_store_categories: HashSet::new(),
            install_statuses: HashMap::new(),
            right_action_cursor: 0,
            in_right_actions: false,
            details_expanded: None,
            details_toggle_focused: false,
            details_toggle_line: std::cell::Cell::new(None),
            right_action_lines: std::cell::RefCell::new(Vec::new()),
            right_view_height: std::cell::Cell::new(20),
            right_total_lines: std::cell::Cell::new(0),
            details_size: PaneSize::Normal,
            terminal_size: PaneSize::Normal,
            queue_size: PaneSize::Normal,
            thread_output: Arc::new(Mutex::new(Vec::new())),
            thread_done: Arc::new(AtomicBool::new(false)),
            thread_success: Arc::new(AtomicBool::new(false)),
            thread_warning: Arc::new(Mutex::new(None)),
            pending_install_key: None,
            pre_install_bins: HashSet::new(),
            failed_installs: HashSet::new(),
            browser: super::awesome_ratatui_manager::BrowserState::new(),
            readme: None,
            readme_progress: None,
            pending_readme_launch: None,
            readme_return: None,
        }
    }

    /// Filter-panel cursor index of the first per-category checkbox. Rows 1..6 are
    /// Sort, Organise by Category, Show Installed, Show Uninstalled,
    /// Favourites Only, Clear All Filters.
    pub const CATEGORY_FILTER_BASE: usize = 7;

    pub fn filters_active(&self) -> bool {
        !self.filter_show_installed
            || !self.filter_show_uninstalled
            || self.filter_favourites_only
            || !self.filter_categories.is_empty()
            || self.sort_mode != SortMode::AtoZ
    }

    /// Reset every filter and the sort mode to their defaults.
    pub fn clear_filters(&mut self) {
        self.filter_show_installed = true;
        self.filter_show_uninstalled = true;
        self.filter_favourites_only = false;
        self.filter_categories.clear();
        self.sort_mode = SortMode::AtoZ;
        self.sort_dropdown_open = false;
        self.left_cursor = 0;
    }

    /// Get the cursor index for the refresh button (always after panel items).
    pub fn refresh_cursor_idx(&self, registered: &HashMap<String, Value>) -> usize {
        if self.filter_panel_open {
            let cats = Self::all_categories(registered);
            Self::CATEGORY_FILTER_BASE + cats.len()
        } else {
            1
        }
    }

    /// Max cursor value for the filter panel area (including refresh).
    pub fn filter_max_cursor(&self, registered: &HashMap<String, Value>) -> usize {
        self.refresh_cursor_idx(registered)
    }

    /// Fold the Filters & Sort panel away — called whenever focus leaves it.
    pub fn collapse_filter_panel(&mut self) {
        self.filter_panel_open = false;
        self.sort_dropdown_open = false;
        self.filter_panel_cursor = 0;
    }

    /// Sync output from the background thread into the running item's log.
    /// Returns true if the operation just completed.
    pub fn poll_operation(&mut self) -> bool {
        if self.queue.running_index().is_none() {
            return false;
        }
        let mut drained: Vec<String> = Vec::new();
        if let Ok(mut buf) = self.thread_output.try_lock() {
            drained.append(&mut *buf);
        }
        let finished = self.thread_done.load(Ordering::Relaxed);
        if finished {
            // Final sync — the thread may have written more between the two locks
            if let Ok(mut buf) = self.thread_output.try_lock() {
                drained.append(&mut *buf);
            }
        }
        if !drained.is_empty() {
            if let Some(item) = self.queue.running_mut() {
                item.extend_log(drained);
            }
        }
        if finished {
            return true;
        }
        false
    }

    /// Prepare the shared channel for the next job and mark it running.
    /// Returns the id of the job that was started.
    pub fn start_next_job(&mut self) -> Option<u64> {
        let id = self.queue.start_next()?;
        let is_install = self
            .queue
            .item_by_id(id)
            .map(|i| i.op.is_install())
            .unwrap_or(false);
        self.pre_install_bins = if is_install {
            super::actions::snapshot_cargo_bin()
        } else {
            HashSet::new()
        };
        self.thread_output = Arc::new(Mutex::new(Vec::new()));
        self.thread_done = Arc::new(AtomicBool::new(false));
        self.thread_success = Arc::new(AtomicBool::new(false));
        self.thread_warning = Arc::new(Mutex::new(None));
        // Snap the terminal back onto whatever is actually running
        self.viewing_item = None;
        self.terminal_follow = true;
        self.terminal_scroll = 0;
        Some(id)
    }

    /// Stop a running install before tuiOS exits, giving it time to clean up. It runs in its
    /// own session, so closing the terminal would not end it.
    pub fn stop_install_and_wait(&self) {
        let Some(item) = self.queue.running().filter(|i| i.op.is_install()) else { return };
        item.cancel.store(true, Ordering::Relaxed);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !self.thread_done.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// True while a job is running or waiting to run — drives the UI lock.
    pub fn ui_locked(&self) -> bool {
        self.queue.is_active()
    }

    /// True when keys should go to the open README viewer.
    pub fn readme_focused(&self) -> bool {
        use super::awesome_ratatui_manager::BrowserFocus;
        use super::readme_manager::ReadmeOrigin;
        let Some(view) = &self.readme else { return false };
        if self.confirm_dialog.is_some() || self.install_location_dialog {
            return false;
        }
        match view.origin {
            ReadmeOrigin::Browser => self.browser.active && self.browser.focus == BrowserFocus::Actions,
            ReadmeOrigin::Details => {
                !self.browser.active && self.focus == AppStoreFocus::RightPane && !self.details_minimised()
            }
        }
    }

    /// Per-tick upkeep: pick up finished fetches and close a viewer whose app is no
    /// longer the one selected.
    pub fn pump_readme(&mut self) {
        use super::awesome_ratatui_manager::BrowserFocus;
        use super::readme_manager::ReadmeOrigin;
        match self.readme.as_mut() {
            Some(view) => {
                view.poll();
            }
            None => return,
        }
        let Some(view) = &self.readme else { return };
        let keep = match view.origin {
            ReadmeOrigin::Details => {
                !self.browser.active && self.selected_app_key().is_some_and(|k| *k == view.key)
            }
            ReadmeOrigin::Browser => {
                self.browser.active
                    && self.browser.focus == BrowserFocus::Actions
                    && self.browser.selected_app().is_some_and(|a| a.repo_url == view.key)
            }
        };
        if !keep {
            crate::utilities::logging::info(&format!("README: closed viewer for {}", view.label));
            self.readme = None;
        }
    }

    /// The terminal and queue panes appear together, and only when there is
    /// something in the queue to show.
    pub fn queue_visible(&self) -> bool {
        !self.queue.is_empty()
    }

    pub fn terminal_visible(&self) -> bool {
        self.queue_visible()
    }

    /// The queue item the terminal pane is currently showing.
    pub fn viewed_item(&self) -> Option<&super::queue::QueueItem> {
        match self.viewing_item {
            Some(id) => self.queue.item_by_id(id).or_else(|| self.queue.running()),
            None => self.queue.running().or_else(|| self.queue.items.last()),
        }
    }

    pub fn visible_log(&self) -> &[String] {
        self.viewed_item().map(|i| i.log.as_slice()).unwrap_or(&[])
    }

    /// Scroll positions count log lines, however many rows each one wraps to.
    pub fn terminal_max_scroll(&self) -> usize {
        let height = self.terminal_view_height.get().max(1);
        let width = self.terminal_view_width.get();
        let log = self.visible_log();
        let mut rows = 0;
        let fitting = log
            .iter()
            .rev()
            .take_while(|line| {
                rows += wrap_log_line(line, width).len();
                rows <= height
            })
            .count();
        // A last line taller than the pane still needs a position of its own
        (log.len() - fitting).min(log.len().saturating_sub(1))
    }

    /// Rows to draw in the terminal pane, each with the log line it came from.
    /// At the bottom they are filled from the end, so the newest output stays in view.
    pub fn terminal_rows(&self) -> Vec<(String, &str)> {
        fn wrapped(line: &str, width: usize) -> impl DoubleEndedIterator<Item = (String, &str)> {
            wrap_log_line(line, width).into_iter().map(move |row| (row, line))
        }
        let height = self.terminal_view_height.get().max(1);
        let width = self.terminal_view_width.get();
        let log = self.visible_log();
        let scroll = self.effective_terminal_scroll();
        if scroll < self.terminal_max_scroll() {
            log[scroll..].iter().flat_map(|l| wrapped(l, width)).take(height).collect()
        } else {
            let mut rows: Vec<_> = log
                .iter()
                .rev()
                .flat_map(|l| wrapped(l, width).rev())
                .take(height)
                .collect();
            rows.reverse();
            rows
        }
    }

    /// Scroll offset actually used for drawing — follow mode pins it to the tail.
    pub fn effective_terminal_scroll(&self) -> usize {
        let max = self.terminal_max_scroll();
        if self.terminal_follow {
            max
        } else {
            self.terminal_scroll.min(max)
        }
    }

    /// Snap the terminal back to the tail so new output is visible next time it
    /// is focused. Called whenever focus leaves the terminal pane.
    pub fn snap_terminal_to_bottom(&mut self) {
        self.terminal_follow = true;
        self.terminal_scroll = self.terminal_max_scroll();
    }

    /// Move into the queue, starting in the list rather than inside whichever job was open
    /// when it was left.
    pub fn focus_queue(&mut self) {
        if self.focus != AppStoreFocus::Queue {
            self.queue.item_focused = false;
        }
        self.focus = AppStoreFocus::Queue;
        self.queue.clamp_cursor();
    }

    pub fn reset_right_pane(&mut self) {
        self.right_scroll = 0;
        self.focus_action(0);
        self.in_right_actions = false;
        self.details_expanded = None;
    }

    /// Put the Details cursor on an action button.
    pub fn focus_action(&mut self, index: usize) {
        self.right_action_cursor = index;
        self.details_toggle_focused = false;
    }

    /// True when the Details cursor is on the compact view's Show/Hide row.
    pub fn on_details_toggle(&self) -> bool {
        self.details_toggle_focused && self.details_toggle_line.get().is_some()
    }

    /// Fold or unfold the selected app's details in the compact view.
    pub fn toggle_details(&mut self) {
        let key = self.selected_app_key().cloned();
        self.details_expanded = if self.details_expanded == key { None } else { key };
        self.right_scroll = 0;
        self.ensure_action_visible();
    }

    /// ↑ in the Details pane. Above the top action is the Show/Hide row in the compact view;
    /// anything else up there is only scrolled to, so it can still be read.
    pub fn details_up(&mut self) {
        let on_toggle = self.on_details_toggle();
        if !on_toggle && self.right_action_cursor > 0 {
            self.right_action_cursor -= 1;
            self.ensure_action_visible();
        } else if !on_toggle && self.details_toggle_line.get().is_some_and(|l| l >= self.right_scroll) {
            self.details_toggle_focused = true;
        } else if self.right_scroll > 0 {
            self.right_scroll -= 1;
        }
    }

    /// ↓ in the Details pane, which has `count` actions. Returns false at the last one.
    pub fn details_down(&mut self, count: usize) -> bool {
        if self.on_details_toggle() {
            // Scroll through unfolded details before moving on to the actions below them
            let bottom = self.right_scroll + self.right_view_height.get();
            let below = self.right_action_lines.borrow().first().is_some_and(|&l| l >= bottom);
            if below {
                self.right_scroll += 1;
            } else {
                self.focus_action(0);
            }
        } else if self.right_action_cursor + 1 < count {
            self.right_action_cursor += 1;
            self.ensure_action_visible();
        } else {
            return false;
        }
        true
    }

    pub fn details_minimised(&self) -> bool {
        self.details_size == PaneSize::Minimised
    }

    pub fn terminal_minimised(&self) -> bool {
        self.terminal_size == PaneSize::Minimised
    }

    pub fn terminal_expanded(&self) -> bool {
        self.terminal_size == PaneSize::Expanded
    }

    pub fn queue_minimised(&self) -> bool {
        self.queue_size == PaneSize::Minimised
    }

    /// Back to the default 55/45 split with the terminal and queue side by side.
    pub fn reset_pane_sizes(&mut self) {
        self.details_size = PaneSize::Normal;
        self.terminal_size = PaneSize::Normal;
        self.queue_size = PaneSize::Normal;
    }

    /// Enter on the terminal swaps between its normal size and taking over the
    /// Details pane's space.
    pub fn toggle_terminal_expand(&mut self) {
        if self.terminal_size == PaneSize::Expanded {
            self.terminal_size = PaneSize::Normal;
            self.details_size = PaneSize::Normal;
        } else {
            self.terminal_size = PaneSize::Expanded;
            self.details_size = PaneSize::Minimised;
        }
    }

    fn minimise_details(&mut self) {
        self.details_size = PaneSize::Minimised;
        // Something has to take the freed space, so a collapsed terminal comes back
        if self.terminal_size == PaneSize::Minimised {
            self.terminal_size = PaneSize::Normal;
        }
    }

    pub fn restore_details(&mut self) {
        self.details_size = PaneSize::Normal;
        // Expanded only ever existed because Details was collapsed for it
        if self.terminal_size == PaneSize::Expanded {
            self.terminal_size = PaneSize::Normal;
        }
    }

    fn minimise_terminal(&mut self) {
        self.terminal_size = PaneSize::Minimised;
        self.details_size = PaneSize::Normal;
        self.terminal_follow = true;
    }

    pub fn restore_terminal(&mut self) {
        self.terminal_size = PaneSize::Normal;
        self.terminal_follow = true;
    }

    pub fn restore_queue(&mut self) {
        self.queue_size = PaneSize::Normal;
    }

    /// `M` collapses the focused right-hand pane to one line, or restores it.
    pub fn toggle_minimise_focused(&mut self) -> bool {
        match self.focus {
            AppStoreFocus::RightPane => {
                if self.details_minimised() {
                    self.restore_details();
                } else {
                    self.minimise_details();
                }
                true
            }
            AppStoreFocus::Terminal => {
                if self.terminal_minimised() {
                    self.restore_terminal();
                } else {
                    self.minimise_terminal();
                }
                true
            }
            AppStoreFocus::Queue => {
                if self.queue.item_focused {
                    return false;
                }
                if self.queue_minimised() {
                    self.restore_queue();
                } else {
                    self.queue_size = PaneSize::Minimised;
                }
                true
            }
            _ => false,
        }
    }

    /// Scroll the details pane just enough to bring the focused action or row into view.
    pub fn ensure_action_visible(&mut self) {
        let target = if self.on_details_toggle() {
            self.details_toggle_line.get()
        } else {
            self.right_action_lines.borrow().get(self.right_action_cursor).copied()
        };
        let Some(target) = target else { return };
        let height = self.right_view_height.get().max(1);
        let max_scroll = self.right_total_lines.get().saturating_sub(height);
        if target < self.right_scroll {
            self.right_scroll = target;
        } else if target >= self.right_scroll + height {
            self.right_scroll = target + 1 - height;
        }
        self.right_scroll = self.right_scroll.min(max_scroll);
    }

    /// Build filtered and sorted list from registered apps.
    pub fn recompute_app_list(&mut self, registered: &HashMap<String, Value>) {
        let favourites = if self.filter_favourites_only || self.sort_mode == SortMode::Favourites {
            super::actions::favourites()
        } else {
            HashSet::new()
        };
        let mut keys: Vec<String> = registered
            .keys()
            .filter(|key| {
                let meta = &registered[key.as_str()];

                // Search filter (name only)
                if !self.search_query.is_empty() {
                    let label = meta.get("label").and_then(|v| v.as_str()).unwrap_or(key);
                    let query_lower = self.search_query.to_lowercase();
                    if !label.to_lowercase().contains(&query_lower)
                        && !key.to_lowercase().contains(&query_lower)
                    {
                        return false;
                    }
                }

                // Installed / uninstalled filter — built-ins always count as installed
                let is_installed = super::actions::is_builtin(meta)
                    || matches!(
                        self.install_statuses.get(key.as_str()),
                        Some(InstallStatus::Global(_))
                            | Some(InstallStatus::Local(_))
                            | Some(InstallStatus::Both(_, _))
                    );
                if is_installed && !self.filter_show_installed {
                    return false;
                }
                if !is_installed && !self.filter_show_uninstalled {
                    return false;
                }

                if self.filter_favourites_only && !favourites.contains(key.as_str()) {
                    return false;
                }

                // Category filter (set contains hidden categories)
                if !self.filter_categories.is_empty() {
                    let cat = meta
                        .get("category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Other")
                        .to_string();
                    if self.filter_categories.contains(&cat) {
                        return false;
                    }
                }

                true
            })
            .cloned()
            .collect();

        // Sort
        let install_times = if self.sort_mode == SortMode::RecentlyInstalled {
            super::actions::load_install_times()
        } else {
            HashMap::new()
        };
        keys.sort_by(|a, b| {
            let ma = &registered[a.as_str()];
            let mb = &registered[b.as_str()];
            let la = ma.get("label").and_then(|v| v.as_str()).unwrap_or(a);
            let lb = mb.get("label").and_then(|v| v.as_str()).unwrap_or(b);
            let by_name = || la.to_lowercase().cmp(&lb.to_lowercase());
            match self.sort_mode {
                SortMode::AtoZ => by_name(),
                SortMode::Author => {
                    let aa = ma.get("author").and_then(|v| v.as_str()).unwrap_or("");
                    let ab = mb.get("author").and_then(|v| v.as_str()).unwrap_or("");
                    aa.to_lowercase().cmp(&ab.to_lowercase()).then_with(by_name)
                }
                SortMode::RecentlyInstalled => {
                    // Newest first; never-installed apps (no stamp) fall to the bottom.
                    let ta = install_times.get(a.as_str()).copied().unwrap_or(0);
                    let tb = install_times.get(b.as_str()).copied().unwrap_or(0);
                    tb.cmp(&ta).then_with(by_name)
                }
                SortMode::Favourites => favourites
                    .contains(b.as_str())
                    .cmp(&favourites.contains(a.as_str()))
                    .then_with(by_name),
            }
        });

        // Build visible rows, optionally grouped under category headers.
        self.left_visible_rows.clear();
        if self.group_by_category {
            let category_of = |key: &str| -> String {
                registered
                    .get(key)
                    .and_then(|m| m.get("category"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Other")
                    .to_string()
            };

            let mut categories: Vec<String> = keys
                .iter()
                .map(|k| category_of(k))
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            // The two native categories sit above the third-party ones
            categories.sort_by_key(|c| (!is_builtin_category(c), c.to_lowercase()));

            let mut ordered: Vec<String> = Vec::with_capacity(keys.len());
            for (ci, cat) in categories.iter().enumerate() {
                if ci > 0 {
                    self.left_visible_rows.push(LeftRowKind::Spacer);
                }
                self.left_visible_rows.push(LeftRowKind::CategoryHeader(cat.clone()));
                let collapsed = self.collapsed_store_categories.contains(cat);
                for key in keys.iter().filter(|k| category_of(k) == *cat) {
                    ordered.push(key.clone());
                    if !collapsed {
                        self.left_visible_rows.push(LeftRowKind::App(key.clone()));
                    }
                }
            }
            self.computed_app_list = ordered;
        } else {
            for key in &keys {
                self.left_visible_rows.push(LeftRowKind::App(key.clone()));
            }
            self.computed_app_list = keys;
        }

        // Clamp cursor
        if !self.left_visible_rows.is_empty() {
            self.left_cursor = self.left_cursor.min(self.left_visible_rows.len() - 1);
        } else {
            self.left_cursor = 0;
        }
    }

    /// Rebuild the list but keep the cursor on the app it was already on, so a
    /// re-sort (e.g. "Recently Installed" after an uninstall) cannot swap the
    /// details pane out from under the user.
    pub fn recompute_app_list_keeping_selection(&mut self, registered: &HashMap<String, Value>) {
        let selected = self.selected_app_key().cloned();
        self.recompute_app_list(registered);
        if let Some(key) = selected {
            self.focus_app(&key);
        }
    }

    /// Move the left cursor onto `key`. Returns false if it is no longer visible.
    pub fn focus_app(&mut self, key: &str) -> bool {
        match self
            .left_visible_rows
            .iter()
            .position(|row| matches!(row, LeftRowKind::App(k) if k == key))
        {
            Some(idx) => {
                self.left_cursor = idx;
                true
            }
            None => false,
        }
    }

    /// Shift+Up/Down in the app list: hop between category headers when grouped,
    /// otherwise jump to the first/last row.
    pub fn jump_left_cursor(&mut self, forward: bool) {
        let len = self.left_visible_rows.len();
        if len == 0 {
            return;
        }
        let cursor = self.left_cursor.min(len - 1);
        let target = if self.group_by_category {
            let is_header = |r: &LeftRowKind| matches!(r, LeftRowKind::CategoryHeader(_));
            if forward {
                self.left_visible_rows
                    .iter()
                    .enumerate()
                    .skip(cursor + 1)
                    .find(|(_, r)| is_header(r))
                    .map(|(i, _)| i)
            } else {
                self.left_visible_rows[..cursor]
                    .iter()
                    .rposition(is_header)
            }
        } else if forward {
            Some(len - 1)
        } else {
            Some(0)
        };

        if let Some(idx) = target {
            if idx != self.left_cursor {
                self.left_cursor = idx;
                self.reset_right_pane();
            }
        }
    }

    /// Get the app key at the current left cursor position.
    pub fn selected_app_key(&self) -> Option<&String> {
        match self.left_visible_rows.get(self.left_cursor) {
            Some(LeftRowKind::App(key)) => Some(key),
            _ => None,
        }
    }

    /// Collect all unique categories from registered apps.
    pub fn all_categories(registered: &HashMap<String, Value>) -> Vec<String> {
        let mut cats: Vec<String> = registered
            .values()
            .filter_map(|v| v.get("category").and_then(|c| c.as_str()))
            .map(|s| s.to_string())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        cats.sort();
        cats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(k: &str) -> LeftRowKind {
        LeftRowKind::App(k.to_string())
    }
    fn header(c: &str) -> LeftRowKind {
        LeftRowKind::CategoryHeader(c.to_string())
    }

    #[test]
    fn shift_jump_moves_between_category_headers_when_grouped() {
        let mut s = AppStoreState::new();
        s.group_by_category = true;
        s.left_visible_rows = vec![
            header("A"), app("a1"), app("a2"),
            LeftRowKind::Spacer, header("B"), app("b1"),
            LeftRowKind::Spacer, header("C"), app("c1"),
        ];
        s.left_cursor = 1;

        s.jump_left_cursor(true);
        assert_eq!(s.left_cursor, 4);
        s.jump_left_cursor(true);
        assert_eq!(s.left_cursor, 7);
        // No later category: stay put
        s.jump_left_cursor(true);
        assert_eq!(s.left_cursor, 7);

        s.left_cursor = 5;
        s.jump_left_cursor(false);
        assert_eq!(s.left_cursor, 4);
        s.jump_left_cursor(false);
        assert_eq!(s.left_cursor, 0);
    }

    #[test]
    fn long_log_lines_wrap_without_losing_text() {
        assert_eq!(wrap_log_line("   Compiling a", 20), ["     Compiling a"]);
        assert_eq!(
            wrap_log_line("   Compiling serde v1.0.0", 20),
            ["     Compiling serde", "    v1.0.0"]
        );
        // No space to break at: split at the edge
        assert_eq!(wrap_log_line("abcdefghijkl", 8), ["  abcdef", "    ghij", "    kl"]);
    }

    #[test]
    fn a_wrapped_line_scrolls_as_one_line() {
        let mut s = AppStoreState::new();
        s.queue.enqueue("a", "A", crate::app_store::queue::QueueOp::DownloadReadmes).unwrap();
        s.queue.items[0].extend_log(["one", "two", "aaaa bbbb cccc", "end"].map(String::from));
        s.terminal_view_width.set(8);
        s.terminal_view_height.set(3);
        let rows = |s: &AppStoreState| s.terminal_rows().into_iter().map(|r| r.0).collect::<Vec<_>>();

        // At the bottom the newest rows show, even part way through a wrapped line
        assert_eq!(s.terminal_max_scroll(), 3);
        assert_eq!(rows(&s), ["    bbbb", "    cccc", "  end"]);

        // One step up lands on the start of the wrapped line, the next on the line before it
        s.terminal_follow = false;
        s.terminal_scroll = 2;
        assert_eq!(rows(&s), ["  aaaa", "    bbbb", "    cccc"]);
        s.terminal_scroll = 1;
        assert_eq!(rows(&s), ["  two", "  aaaa", "    bbbb"]);
    }

    #[test]
    fn shift_jump_goes_to_ends_when_ungrouped() {
        let mut s = AppStoreState::new();
        s.group_by_category = false;
        s.left_visible_rows = vec![app("a"), app("b"), app("c"), app("d")];
        s.left_cursor = 1;

        s.jump_left_cursor(true);
        assert_eq!(s.left_cursor, 3);
        s.jump_left_cursor(false);
        assert_eq!(s.left_cursor, 0);
    }
}
