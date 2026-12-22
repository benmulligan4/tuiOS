/// tuiOS — shared enums, structs, and state containers.

use chrono::{DateTime, Utc};
use std::time::Instant;

use crate::app_store::state::AppStoreState;
use crate::settings::state::SettingsState;
use crate::task_manager::bar::TaskBarState;
use crate::task_manager::state::TaskManagerState;
use crate::task_manager::switcher::SwitcherState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Back,  // Q / Backspace
    Tab,
    Quit,  // Esc
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    Navbar,
    Main,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum AppStatus {
    Running,
    Idle,
    Stopped,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct RunningApp {
    pub name: String,
    pub pid: Option<u32>,
    pub status: AppStatus,
    pub start_time: DateTime<Utc>,
    pub log_path: String,
}

/// "Apps are still running — quit them?" before a shutdown or restart.
#[derive(Debug, Clone)]
pub struct ExitConfirm {
    pub restart: bool,
    /// Labels of the apps that would be closed.
    pub apps: Vec<String>,
    /// 0 = Cancel, 1 = Quit All.
    pub cursor: usize,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct TuiosState {
    pub focus: FocusTarget,
    pub active_dashboard: String,
    /// "settings" | "touchscreen" | "system" | None
    pub active_page: Option<String>,
    /// name of an active internal app, or None
    pub active_app: Option<String>,
    pub running_apps: Vec<RunningApp>,
    /// Custom navbar state
    pub nav_cursor: usize,
    pub nav_expanded: bool,
    pub dropdown_cursor: usize,
    /// Scroll offset for the log viewer — reverse offset from the bottom.
    /// 0 = show the most recent (bottom) entries. N = scroll N lines toward the top.
    pub log_scroll: usize,
    /// Settings page UI state.
    pub settings: SettingsState,
    /// App Store page UI state.
    pub app_store: AppStoreState,
    /// Temporary popup message (text, when it was set).
    pub popup: Option<(String, Instant)>,
    /// Run-source chooser dialog: (app_name, global_cmd, local_cmd, cursor)
    pub run_source_dialog: Option<(String, Vec<String>, Vec<String>, usize)>,
    /// Flag: main loop should re-sync installed apps and refresh nav
    pub needs_sync: bool,
    /// Command the main loop should launch outside the tuiOS container
    /// (new OS window, or by handing over the current terminal).
    pub pending_foreground: Option<Vec<String>>,
    /// Navbar action ("app:X" / "dashboard:X") the main loop should run next,
    /// used by the App Store to launch built-ins through the normal path.
    pub pending_nav_action: Option<String>,
    /// Flag: rebuild the navbar dropdowns without a full install sync
    pub needs_nav_rebuild: bool,
    /// Flag: re-read the app lists after an app's name or approval changed
    pub needs_app_reload: bool,
    /// Category headings collapsed in the Apps dropdown.
    pub nav_collapsed: std::collections::HashSet<String>,
    /// Category whose submenu is open beside the Apps dropdown.
    pub nav_submenu: Option<String>,
    pub submenu_cursor: usize,
    /// Task Manager page UI state.
    pub task_manager: TaskManagerState,
    /// Quick app switcher overlay, when open.
    pub switcher: Option<SwitcherState>,
    /// Shutdown / restart waiting on the user to confirm closing running apps.
    pub exit_confirm: Option<ExitConfirm>,
    /// Confirmed exit (true = restart) for the main loop to act on.
    pub exit_now: Option<bool>,
    /// Session to bring back when the open page is closed.
    pub page_return: Option<u64>,
    /// Task Manager bar beside the navbar.
    pub task_bar: TaskBarState,
    /// Touchscreen: settings, the gesture in progress, a risky tap waiting on an answer.
    pub touch: crate::touch::TouchState,
    /// Touchscreen page UI state.
    pub touchscreen: crate::touchscreen::state::TouchscreenState,
}

impl TuiosState {
    pub fn new(default_dashboard: String) -> Self {
        Self {
            focus: FocusTarget::Navbar,
            active_dashboard: default_dashboard,
            active_page: None,
            active_app: None,
            running_apps: Vec::new(),
            nav_cursor: 0,
            nav_expanded: false,
            dropdown_cursor: 0,
            log_scroll: 0,
            settings: SettingsState::new(),
            app_store: AppStoreState::new(),
            popup: None,
            run_source_dialog: None,
            needs_sync: false,
            pending_foreground: None,
            pending_nav_action: None,
            needs_nav_rebuild: false,
            needs_app_reload: false,
            nav_collapsed: std::collections::HashSet::new(),
            nav_submenu: None,
            submenu_cursor: 0,
            task_manager: TaskManagerState::new(),
            switcher: None,
            exit_confirm: None,
            exit_now: None,
            page_return: None,
            task_bar: TaskBarState::default(),
            touch: Default::default(),
            touchscreen: Default::default(),
        }
    }
}
