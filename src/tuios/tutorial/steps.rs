//! The script: what each step says, where it starts and when it is finished.

use crate::app_store::state::{AppStoreFocus, LeftRowKind};
use crate::settings::persistence;
use crate::task_manager::config as tm;
use crate::task_manager::state::Focus as TmFocus;
use crate::task_manager::switcher;
use crate::touch::bar::BarButton;
use crate::touch::hits::{self, StoreTap, Target};
use crate::tuios::app::{
    apps_in_category, is_nav_header, nav_options, show_session, visible_children, NavContent, NavItem,
};
use crate::tuios::models::{FocusTarget, TuiosState};
use crate::tuios::registry;
use crate::tuios::sessions::{Kind, SessionId, Sessions};
use crate::tuios::touch_input::{self, Ctx};

use super::Tutorial;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Focus,
    Move,
    OpenMenu,
    OpenApp,
    Switcher,
    SwitchHome,
    SwitchBack,
    CloseApp,
    TaskManager,
    LeaveTaskManager,
    OpenStore,
    Browse,
    Details,
    Finish,
}

use Step::*;

const KEYBOARD: &[Step] = &[
    Welcome, Focus, Move, OpenMenu, OpenApp, Switcher, SwitchHome, SwitchBack, CloseApp, TaskManager,
    LeaveTaskManager, OpenStore, Browse, Details, Finish,
];

/// There is no focus to move around by touch.
const TOUCH: &[Step] = &[
    Welcome, OpenMenu, OpenApp, Switcher, SwitchHome, SwitchBack, CloseApp, TaskManager, LeaveTaskManager,
    OpenStore, Browse, Details, Finish,
];

pub fn script(touch: bool) -> &'static [Step] {
    if touch { TOUCH } else { KEYBOARD }
}

/// Built-in apps to suggest opening, best first.
const EXAMPLES: &[&str] = &["Clock", "Notes", "CharacterSet", "FileExplorer", "TextEditor"];

const TASK_MANAGER: &str = "page:taskmanager";
const APP_STORE: &str = "page:appstore";

// ── Reading and arranging the interface ──────────────────────────────────────

fn nav_index(nav: &[NavItem], label: &str) -> usize {
    nav.iter().position(|i| i.label == label).unwrap_or(0)
}

fn children<'a>(nav: &'a [NavItem], label: &str) -> &'a [(String, String)] {
    match nav.iter().find(|i| i.label == label).map(|i| &i.content) {
        Some(NavContent::Children(children)) => children,
        _ => &[],
    }
}

/// The first of `EXAMPLES` in the Apps menu: (label, action).
fn example(nav: &[NavItem]) -> Option<&(String, String)> {
    let apps = children(nav, "Apps");
    EXAMPLES.iter().find_map(|key| apps.iter().find(|(_, action)| action.strip_prefix("app:") == Some(*key)))
}

fn is_home(s: &TuiosState) -> bool {
    s.active_page.is_none() && s.active_app.is_none()
}

fn app_shown(s: &TuiosState) -> bool {
    s.active_page.is_none() && s.active_app.is_some()
}

fn in_task_manager(s: &TuiosState) -> bool {
    matches!(s.active_page.as_deref(), Some("taskmanager" | "system"))
}

fn in_store(s: &TuiosState) -> bool {
    s.active_page.as_deref() == Some("appstore")
}

pub(super) fn is_running(id: SessionId, sessions: &Sessions) -> bool {
    sessions.get(id).is_some_and(|s| s.kind == Kind::App && s.is_live() && !s.is_stopping() && !s.is_external())
}

fn clear_search(s: &mut TuiosState) {
    if !s.app_store.search_query.is_empty() {
        s.app_store.search_query.clear();
        s.app_store.recompute_app_list(&registry::load_registered_apps());
    }
}

/// The home screen with nothing open over it. Apps carry on in the background.
pub(super) fn go_home(c: &mut Ctx) {
    if in_store(c.state) {
        clear_search(c.state);
        c.state.app_store.focus = AppStoreFocus::LeftPane;
        c.state.app_store.in_right_actions = false;
    }
    touch_input::home(c.state);
}

/// The example app, started in the background if it is not running.
fn ensure_app(t: &mut Tutorial, c: &mut Ctx) -> SessionId {
    if let Some(id) = t.app.filter(|id| is_running(*id, c.sessions)) {
        return id;
    }
    let (label, key) = match example(c.nav_items) {
        Some((label, action)) => (label.clone(), action.trim_start_matches("app:").to_string()),
        None => ("Clock".to_string(), "Clock".to_string()),
    };
    let running = c.sessions.find_live(&key, Kind::App).filter(|id| is_running(*id, c.sessions));
    let id = running.unwrap_or_else(|| {
        let id = c.sessions.launch_internal(&key, &label);
        t.started_app = Some(id);
        id
    });
    t.app = Some(id);
    t.app_label = label;
    t.app_installed = false;
    id
}

fn show_app(t: &mut Tutorial, c: &mut Ctx) {
    let id = ensure_app(t, c);
    go_home(c);
    show_session(c.state, c.sessions, id);
}

fn open_page(page: &str, c: &mut Ctx) {
    go_home(c);
    c.state.pending_nav_action = Some(page.to_string());
}

/// The App Store with nothing open over its list.
fn show_store(c: &mut Ctx) {
    if !in_store(c.state) {
        open_page(APP_STORE, c);
    }
    c.state.switcher = None;
    c.state.focus = FocusTarget::Main;
    let ss = &mut c.state.app_store;
    ss.browser.active = false;
    ss.browser.search_query.clear();
    ss.collapse_filter_panel();
    ss.focus = AppStoreFocus::LeftPane;
    ss.in_right_actions = false;
}

impl Step {
    /// Only explains something, so touch needs a Next button.
    pub fn is_reading(self) -> bool {
        self == Details
    }

    /// Put the interface where this step starts. Changes nothing when it is there already.
    pub(super) fn begin(self, t: &mut Tutorial, c: &mut Ctx) {
        match self {
            Welcome => {}
            Focus | TaskManager | OpenStore | Finish => go_home(c),
            Move => {
                go_home(c);
                c.state.focus = FocusTarget::Navbar;
                c.state.nav_cursor = 0;
            }
            OpenMenu | OpenApp => {
                go_home(c);
                c.state.nav_cursor = nav_index(c.nav_items, "Apps");
                c.state.nav_expanded = self == OpenApp;
                if self == OpenApp || !t.touch {
                    c.state.focus = FocusTarget::Navbar;
                }
            }
            Switcher | CloseApp => show_app(t, c),
            SwitchHome => {
                show_app(t, c);
                switcher::open(c.state, c.sessions);
            }
            SwitchBack => {
                ensure_app(t, c);
                go_home(c);
            }
            LeaveTaskManager => {
                if in_task_manager(c.state) {
                    c.state.switcher = None;
                } else {
                    open_page(TASK_MANAGER, c);
                }
            }
            Browse => show_store(c),
            Details => {
                show_store(c);
                let ss = &mut c.state.app_store;
                if ss.selected_app_key().is_none() {
                    let first = ss.left_visible_rows.iter().position(|r| matches!(r, LeftRowKind::App(_)));
                    ss.left_cursor = first.unwrap_or(0);
                    ss.reset_right_pane();
                }
                ss.focus = AppStoreFocus::RightPane;
                ss.in_right_actions = true;
            }
        }
    }

    /// The user has done what the step asks.
    pub(super) fn is_done(self, t: &Tutorial, c: &Ctx) -> bool {
        let s = &*c.state;
        let on_apps = s.nav_cursor == nav_index(c.nav_items, "Apps");
        let settled = s.switcher.is_none() && s.pending_nav_action.is_none();
        match self {
            Welcome | Finish => false,
            Focus => s.focus == FocusTarget::Navbar,
            Move => s.focus == FocusTarget::Navbar && on_apps,
            OpenMenu => s.nav_expanded && on_apps,
            OpenApp => app_shown(s),
            Switcher => s.switcher.is_some(),
            SwitchHome => is_home(s) && settled,
            SwitchBack => app_shown(s) && settled,
            CloseApp => !t.app.is_some_and(|id| is_running(id, c.sessions)),
            TaskManager => in_task_manager(s),
            LeaveTaskManager => is_home(s) && settled,
            OpenStore => in_store(s),
            Browse => {
                in_store(s)
                    && !s.app_store.browser.active
                    && s.app_store.focus == AppStoreFocus::RightPane
                    && s.app_store.selected_app_key().is_some()
            }
            Details => !t.touch && in_store(s) && s.app_store.focus == AppStoreFocus::LeftPane,
        }
    }

    /// False once the user has gone somewhere this step can't be finished from.
    pub(super) fn is_on_track(self, t: &Tutorial, c: &Ctx) -> bool {
        let s = &*c.state;
        let on_apps = s.nav_cursor == nav_index(c.nav_items, "Apps");
        let in_navbar = s.focus == FocusTarget::Navbar;
        let home_only = is_home(s) && s.switcher.is_none();
        match self {
            Welcome | Finish => true,
            Focus => home_only,
            Move => home_only && in_navbar && !s.nav_expanded,
            OpenMenu => home_only && (t.touch || in_navbar && on_apps),
            OpenApp => home_only && in_navbar && on_apps && s.nav_expanded,
            Switcher => app_shown(s),
            SwitchHome => s.switcher.is_some(),
            SwitchBack => is_home(s) && t.app.is_some_and(|id| is_running(id, c.sessions)),
            CloseApp => app_shown(s) || s.active_page.is_none() && s.switcher.is_some(),
            TaskManager | OpenStore => is_home(s),
            LeaveTaskManager => in_task_manager(s) && s.switcher.is_none(),
            Browse | Details => in_store(s) && s.switcher.is_none() && !s.app_store.browser.active,
        }
    }
}

// ── What it says ─────────────────────────────────────────────────────────────

// Keys that do the same job. The number pad works too, but isn't mentioned to keep this short.
const OPEN: &[&str] = &["Enter", "E"];
const BACK: &[&str] = &["Backspace", "Q"];
const RIGHT: &[&str] = &["→", "D"];
const LEFT_RIGHT: &[&str] = &["←/→", "A/D"];
const UP_DOWN: &[&str] = &["↑/↓", "W/S"];
const MOVE: &[&str] = &["the arrow keys", "WASD"];
const MOVE_SHORT: &[&str] = &["Arrows", "WASD"];

/// "Enter or E", without any the user has given another job in Button Mapping.
fn any_of(keys: &[&str], taken: &[&str]) -> String {
    let is = |key: &str, binding: &str| {
        let name = match key {
            "↑" => "Up",
            "↓" => "Down",
            "←" => "Left",
            "→" => "Right",
            _ => key,
        };
        name.eq_ignore_ascii_case(binding) || key == "WASD" && binding.len() == 1 && key.contains(binding)
    };
    let is_free = |keys: &&str| !keys.split('/').any(|key| taken.iter().any(|binding| is(key, binding)));
    keys.iter().copied().filter(is_free).collect::<Vec<_>>().join(" or ")
}

#[derive(Default)]
pub struct Text {
    pub title: &'static str,
    pub byline: &'static str,
    pub body: String,
    /// What to do now, or the question being asked. Follows the user through steps that take
    /// several presses.
    pub task: String,
    /// How to answer the question.
    pub hint: String,
    /// (key or gesture, what it does)
    pub recap: Vec<(String, &'static str)>,
}

/// Everything the words depend on.
pub struct View<'a> {
    t: &'a Tutorial,
    state: &'a TuiosState,
    nav: &'a [NavItem],
    toggle: String,
    switcher: String,
    task_manager: String,
}

impl<'a> View<'a> {
    pub fn new(t: &'a Tutorial, state: &'a TuiosState, nav: &'a [NavItem]) -> Self {
        let s = persistence::load();
        Self {
            t,
            state,
            nav,
            toggle: persistence::get_str(&s, "button_mapping.focus_toggle_key", "Tab"),
            switcher: tm::switcher_key(&s),
            task_manager: tm::task_manager_key(&s),
        }
    }

    fn keys(&self, keys: &[&str]) -> String {
        any_of(keys, &[&self.toggle, &self.switcher, &self.task_manager])
    }

    fn choose(&self, what: &str) -> String {
        format!("Highlight {} with {}, then press {}", what, self.keys(UP_DOWN), self.keys(OPEN))
    }

    /// The touch bar's Apps button is there and opens the switcher.
    fn has_apps_button(&self) -> bool {
        self.t.touch
            && !self.state.touch.cfg.apps_menu
            && hits::find_area(|t| *t == Target::Bar(BarButton::Apps)).is_some()
    }

    fn open_switcher(&self) -> String {
        if self.has_apps_button() {
            "Tap ≡ Apps on the touch bar".into()
        } else {
            format!("Press {}", self.switcher)
        }
    }

    fn menu_open(&self, label: &str) -> bool {
        self.state.nav_expanded && self.state.nav_cursor == nav_index(self.nav, label)
    }

    /// The next thing to do on the way to a row of a navbar menu.
    fn route(&self, menu: &str, row: &str) -> String {
        let s = self.state;
        let open = self.menu_open(menu);
        if self.t.touch {
            return if open { format!("Tap {}", row) } else { format!("Tap {} in the navbar", menu) };
        }
        if s.focus != FocusTarget::Navbar {
            format!("Press {} to move to the navbar", self.toggle)
        } else if open {
            self.choose(row)
        } else if s.nav_expanded {
            format!("Press {} to close this menu", self.keys(BACK))
        } else if s.nav_cursor == nav_index(self.nav, menu) && !s.task_bar.focused {
            format!("Press {} to open the {} menu", self.keys(OPEN), menu)
        } else {
            format!("Press {} until {} is highlighted", self.keys(LEFT_RIGHT), menu)
        }
    }

    fn route_target(&self, menu: &str, action: &str) -> Target {
        let row = children(self.nav, menu).iter().position(|(_, a)| a == action);
        match row {
            Some(row) if self.menu_open(menu) => Target::MenuRow(row),
            _ => Target::NavItem(nav_index(self.nav, menu)),
        }
    }

    /// Where the suggested app is in the open Apps menu, and what to do about it.
    fn suggestion(&self) -> Option<(Target, String)> {
        let (label, action) = example(self.nav)?;
        let apps = children(self.nav, "Apps");
        let open = |what: &str| if self.t.touch { format!("Tap {}", what) } else { self.choose(what) };
        if let Some(category) = &self.state.nav_submenu {
            return match apps_in_category(apps, category).iter().position(|(_, a)| a == action) {
                Some(row) => Some((Target::SubMenuRow(row), open(label))),
                None => Some((Target::Nothing, open("any app"))),
            };
        }
        let rows = visible_children(apps, &self.state.nav_collapsed, nav_options().submenu);
        if let Some(row) = rows.iter().position(|(_, a)| a == action) {
            return Some((Target::MenuRow(row), open(label)));
        }
        let holds_it = |(name, a): &(String, String)| {
            is_nav_header(a) && apps_in_category(apps, name).iter().any(|(_, a)| a == action)
        };
        let row = rows.iter().position(holds_it)?;
        Some((Target::MenuRow(row), open(&rows[row].0)))
    }

    fn app_row(&self) -> Option<usize> {
        let id = self.t.app?;
        self.state.switcher.as_ref()?.entries.iter().position(|e| e.target == switcher::Target::Session(id))
    }

    /// What to point at.
    pub fn targets(&self) -> Vec<Target> {
        let touch = self.t.touch;
        let apps_button =
            || if self.has_apps_button() { vec![Target::Bar(BarButton::Apps)] } else { Vec::new() };
        match self.t.step() {
            Focus => (0..self.nav.len()).map(Target::NavItem).collect(),
            Move | OpenMenu => vec![Target::NavItem(nav_index(self.nav, "Apps"))],
            OpenApp => self.suggestion().map(|(target, _)| target).filter(|t| *t != Target::Nothing).into_iter().collect(),
            Switcher => apps_button(),
            SwitchHome => vec![Target::SwitcherRow(0)],
            CloseApp if touch => match (self.t.app, self.app_row()) {
                (Some(id), Some(_)) => vec![Target::SwitcherClose(id)],
                _ => apps_button(),
            },
            SwitchBack => self.app_row().map_or_else(apps_button, |row| vec![Target::SwitcherRow(row)]),
            TaskManager if touch => vec![self.route_target("System", TASK_MANAGER)],
            LeaveTaskManager if touch => vec![Target::Bar(BarButton::Back)],
            OpenStore => vec![self.route_target("System", APP_STORE)],
            _ => Vec::new(),
        }
    }

    /// Being chosen from, so the card must not cover it.
    pub fn in_use(&self, target: &Target) -> bool {
        matches!(target, Target::MenuRow(_) | Target::SubMenuRow(_) | Target::SwitcherRow(_))
    }

    /// Being talked about, so the card goes somewhere else if it can.
    pub fn worth_seeing(&self, target: &Target) -> bool {
        match target {
            Target::Store(StoreTap::ListRow(_)) => self.t.step() == Browse,
            Target::Store(StoreTap::Action(_)) => self.t.step() == Details,
            _ => false,
        }
    }

    pub fn text(&self) -> Text {
        let touch = self.t.touch;
        let app = &self.t.app_label;
        let pick = |keys: &str, taps: &str| if touch { taps.to_string() } else { keys.to_string() };
        let close = if self.t.app_installed { "Backspace".to_string() } else { self.keys(BACK) };
        let mut recap = Vec::new();
        let (title, body, task) = match self.t.step() {
            Welcome => {
                return Text {
                    title: "Welcome to tuiOS",
                    byline: "Made by Ben Mulligan",
                    body: "tuiOS is like a desktop for your terminal. Open apps, keep several running at once, \
                           and find new ones in the App Store."
                        .into(),
                    task: "Would you like to do the tutorial?".into(),
                    hint: format!(
                        "{} with {}, then press {}",
                        if self.state.touch.cfg.on { "Tap an answer. On a keyboard, choose" } else { "Choose" },
                        self.keys(LEFT_RIGHT),
                        self.keys(OPEN)
                    ),
                    ..Text::default()
                }
            }
            Focus => (
                "The navbar and the main area",
                "tuiOS has a navbar for getting around and a main area that shows what you've opened. \
                 Your keys go to one of them at a time."
                    .into(),
                format!("Press {} to move to the navbar", self.toggle),
            ),
            Move => (
                "Moving around",
                format!("Move the highlight with {}. They do the same thing throughout tuiOS.", self.keys(MOVE)),
                format!("Press {} until Apps is highlighted", self.keys(RIGHT)),
            ),
            OpenMenu => (
                "Opening things",
                pick(
                    &format!(
                        "Press {} to open whatever is highlighted, and {} to go back.",
                        self.keys(OPEN),
                        self.keys(BACK)
                    ),
                    "Everything in tuiOS starts from the navbar. Tap an item to open it.",
                ),
                pick(&format!("Press {} to open the Apps menu", self.keys(OPEN)), "Tap Apps in the navbar"),
            ),
            OpenApp => (
                "Opening an app",
                match example(self.nav) {
                    Some((label, _)) => {
                        format!("These are your apps. Open any one you like; {} is a good one to try.", label)
                    }
                    None => "These are your apps. Open any one you like.".into(),
                },
                self.suggestion()
                    .map(|(_, task)| task)
                    .unwrap_or_else(|| pick(&self.choose("an app"), "Tap an app")),
            ),
            Switcher => (
                "Apps keep running",
                format!(
                    "{} is open. You don't have to close it to do something else: apps keep running in the background.{}",
                    app,
                    if self.has_apps_button() { "" } else { fn_hint(&self.switcher) }
                ),
                format!("{} to see what's running", self.open_switcher()),
            ),
            SwitchHome => (
                "Switching apps",
                format!(
                    "Everything that's running is listed here, along with Home and the Task Manager.{}",
                    if touch { String::new() } else { format!(" Tab and {} move down the list too.", self.switcher) }
                ),
                pick(&self.choose("Home"), "Tap Home"),
            ),
            SwitchBack => (
                "Going back to an app",
                format!("{} is still running, just as you left it. Running apps have a ● in the Apps menu.", app),
                match (self.state.switcher.is_some(), touch) {
                    (true, true) => format!("Tap {}", app),
                    (true, false) => self.choose(app),
                    (false, _) => format!("{}, then choose {}", self.open_switcher(), app),
                },
            ),
            CloseApp => (
                "Closing an app",
                format!(
                    "Close an app when you've finished with it, so it stops using memory.{}",
                    if touch || !self.t.app_installed {
                        String::new()
                    } else {
                        format!(" Q won't close {}, because apps you install use that key themselves.", app)
                    }
                ),
                if touch && self.state.switcher.is_some() {
                    format!("Tap ✕ beside {}", app)
                } else if touch {
                    format!("{}, then tap ✕ beside {}", self.open_switcher(), app)
                } else if self.state.focus == FocusTarget::Navbar {
                    format!("Press {} to go back to {}, then {}", self.toggle, app, close)
                } else {
                    format!("Press {} to close {}", close, app)
                },
            ),
            TaskManager => (
                "The Task Manager",
                if touch {
                    "It shows your running apps with live CPU, memory and network use.".into()
                } else {
                    format!(
                        "It shows your running apps with live CPU, memory and network use. It's in the System menu \
                         too, but this key opens it from anywhere.{}",
                        fn_hint(&self.task_manager)
                    )
                },
                if touch { self.route("System", "Task Manager") } else { format!("Press {}", self.task_manager) },
            ),
            LeaveTaskManager => (
                "Inside the Task Manager",
                "The tabs cover running apps, performance, the network and what starts with tuiOS. \
                 Select an app to quit it, restart it and more."
                    .into(),
                match (touch, self.state.task_manager.focus) {
                    (true, _) => "Tap ‹ Back to leave".into(),
                    (_, TmFocus::Tabs) => format!("Press {} to leave", self.keys(BACK)),
                    _ => format!("Press {} to go up to the tabs, then again to leave", self.keys(BACK)),
                },
            ),
            OpenStore => (
                "Getting more apps",
                "New apps come from the App Store, which is in the System menu.".into(),
                self.route("System", "App Store"),
            ),
            Browse => (
                "The App Store",
                "Apps are listed on the left by category. The selected app's details are on the right.".into(),
                pick(&self.choose("an app"), "Swipe to scroll the list, then tap an app"),
            ),
            Details => (
                "Installing an app",
                "Apps you don't have yet show an Install button here. Installing builds the app on this device, \
                 so it can take a few minutes. It then appears in your Apps menu."
                    .into(),
                pick(&format!("Press {} to go back", self.keys(BACK)), "Tap Next when you're ready"),
            ),
            Finish => {
                recap = if touch {
                    vec![
                        ("Tap".into(), "Open"),
                        ("Swipe".into(), "Scroll"),
                        ("‹ Back".into(), "Go up one level"),
                        ("⌂ Home".into(), "Go home; apps keep running"),
                        ("≡ Apps".into(), "Switch or quit apps"),
                    ]
                } else {
                    vec![
                        (self.keys(MOVE_SHORT), "Move"),
                        (self.keys(OPEN), "Open"),
                        (self.keys(BACK), "Go back, or close an app"),
                        (self.toggle.clone(), "Navbar or main area"),
                        (self.switcher.clone(), "Switch apps"),
                        (self.task_manager.clone(), "Task Manager"),
                        ("Esc".into(), "Quit tuiOS, from most screens"),
                    ]
                };
                (
                    "You're all set",
                    "To see this again, go to Settings › About tuiOS › View Tutorial.".into(),
                    String::new(),
                )
            }
        };
        Text { title, body, task, recap, ..Text::default() }
    }
}

/// Laptops often give the function keys another job, such as changing the volume.
fn fn_hint(binding: &str) -> &'static str {
    let key = binding.rsplit('+').next().unwrap_or(binding);
    if key.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok()) {
        " On some laptops you need to hold Fn as well."
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_given_another_job_are_left_out() {
        let defaults = ["Tab", "Shift+Tab", "F12"];
        assert_eq!(any_of(OPEN, &defaults), "Enter or E");
        assert_eq!(any_of(UP_DOWN, &defaults), "↑/↓ or W/S");
        assert_eq!(any_of(OPEN, &["Tab", "E", "None"]), "Enter");
        assert_eq!(any_of(UP_DOWN, &["Down", ""]), "W/S");
        assert_eq!(any_of(MOVE, &["W"]), "the arrow keys");
    }
}
