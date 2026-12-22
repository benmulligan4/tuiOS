//! Acts on taps and swipes.
//!
//! A tap moves the matching cursor and then replays the key that opens it, so everything
//! the keyboard path checks (the App Store's UI lock, confirmations) applies to touch too.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};

use crate::app_store::awesome_ratatui_manager::BrowserFocus;
use crate::app_store::state::{AppStoreFocus, LeftRowKind};
use crate::dashboards::installed_runner::InstalledDashboard;
use crate::settings;
use crate::settings::state::{SettingsCategory, SubPage};
use crate::task_manager::state::{actions_for, Focus as TmFocus, RowId, Tab, TmAction};
use crate::task_manager::{self, metrics, switcher};
use crate::touch::bar::BarButton;
use crate::touch::config::Arrows;
use crate::touch::gesture::Gesture;
use crate::touch::hits::{self, key, Hit, Scroll, StoreTap, Target, TmTap};
use crate::touch::{Confirm, Risky};
use crate::touchscreen::{self, state::TsTap};

use super::app::{
    action_key, apply_session_events, apps_in_category, close_nav_menus, forward_to_pty, is_nav_header, nav_options, show_session,
    ui_lock_popup, visible_children, NavContent, NavItem,
};
use super::models::{FocusTarget, TuiosState};
use super::sessions::{Phase, Sessions};

/// Extra rows per notch of a real mouse wheel. Termux sends one step per row swiped.
const WHEEL_ROWS: i32 = if cfg!(target_os = "android") { 1 } else { 3 };
/// A new app gets this long to turn on mouse support before the arrow keys appear.
const ARROWS_AFTER: Duration = Duration::from_millis(1200);

pub(super) struct Ctx<'a> {
    pub state: &'a mut TuiosState,
    pub sessions: &'a mut Sessions,
    pub nav_items: &'a [NavItem],
}

/// The next queued mouse event, if one is waiting right now. Anything else that turns up
/// goes to `pending` for the main loop.
pub(super) fn next_mouse(pending: &mut VecDeque<Event>) -> Option<MouseEvent> {
    if pending.is_empty() && event::poll(Duration::ZERO).unwrap_or(false) {
        pending.extend(event::read().ok());
    }
    match pending.front() {
        Some(Event::Mouse(m)) => {
            let m = *m;
            pending.pop_front();
            Some(m)
        }
        _ => None,
    }
}

/// Handle a mouse event and any more that `next` has waiting, so a fast swipe costs one
/// redraw instead of dozens. Returns the keys to replay.
pub(super) fn handle(first: MouseEvent, mut next: impl FnMut() -> Option<MouseEvent>, c: &mut Ctx) -> Vec<KeyEvent> {
    let mut scrolled: Option<(u16, u16, i32)> = None;
    let mut keys = Vec::new();
    let mut event = Some(first);
    while let Some(ev) = event {
        if !pass_to_app(&ev, c) {
            match c.state.touch.gestures.feed(&ev) {
                Some(Gesture::Scroll { x, y, rows, wheel }) => {
                    let rows = scaled(rows, wheel, c.state);
                    scrolled = Some((x, y, scrolled.map_or(0, |s| s.2) + rows));
                }
                Some(Gesture::Sideways { x, y, cols }) => {
                    if hits::scroll_at(x, y) == Some(Scroll::TsPages) {
                        c.state.touchscreen.flip((cols > 0) != c.state.touch.cfg.reversed);
                    }
                }
                // The screen has to be redrawn before another tap can be matched to it
                Some(Gesture::Tap { x, y }) => {
                    if let Some(hit) = hits::tap_at(x, y) {
                        keys = tap(hit, c);
                    }
                    break;
                }
                None => {}
            }
        }
        event = next();
    }
    if let Some((x, y, rows)) = scrolled.filter(|s| s.2 != 0) {
        scroll(x, y, rows, c);
    }
    keys
}

/// Apply the scroll speed and direction settings, carrying half rows over.
fn scaled(rows: i32, wheel: bool, state: &mut TuiosState) -> i32 {
    let cfg = &state.touch.cfg;
    let finger = !wheel || cfg!(target_os = "android");
    let rows = if wheel { rows * WHEEL_ROWS } else { rows };
    let rows = if finger && cfg.reversed { -rows } else { rows };
    let halves = rows * cfg.half_steps + state.touch.remainder;
    state.touch.remainder = halves % 2;
    halves / 2
}

// ── Embedded apps ────────────────────────────────────────────────────────────

/// The embedded app or dashboard on screen.
fn shown_pty<'a>(state: &TuiosState, sessions: &'a mut Sessions) -> Option<&'a mut InstalledDashboard> {
    if state.active_page.is_some() {
        None
    } else if state.active_app.is_some() {
        sessions.foreground_pty_mut()
    } else {
        sessions.dashboard_pty_mut(&state.active_dashboard)
    }
}

/// Apps that support a mouse get the raw events. True when the event was theirs.
fn pass_to_app(ev: &MouseEvent, c: &mut Ctx) -> bool {
    let starts = matches!(ev.kind, MouseEventKind::Down(_) | MouseEventKind::ScrollUp | MouseEventKind::ScrollDown);
    let area = if starts {
        c.state.touch.app_press = None;
        hits::tap_at(ev.column, ev.row).filter(|h| h.target == Target::Pty).map(|h| h.rect)
    } else {
        c.state.touch.app_press
    };
    let Some(area) = area else { return false };
    let Some(pty) = shown_pty(c.state, c.sessions).filter(|p| p.wants_mouse()) else {
        c.state.touch.app_press = None;
        return false;
    };
    let col = ev.column.clamp(area.x, area.right() - 1) - area.x;
    let row = ev.row.clamp(area.y, area.bottom() - 1) - area.y;
    if pty.is_scrolled() {
        pty.scroll_to_live();
    }
    pty.send_mouse(ev, col, row);
    match ev.kind {
        MouseEventKind::Down(_) => {
            c.state.touch.app_press = Some(area);
            c.state.focus = FocusTarget::Main;
        }
        MouseEventKind::Up(_) => c.state.touch.app_press = None,
        _ => {}
    }
    true
}

/// Whether the bar should offer arrow keys: for apps that cannot be tapped.
pub(super) fn needs_arrows(state: &TuiosState, sessions: &mut Sessions) -> bool {
    match state.touch.cfg.arrows {
        Arrows::Always => return true,
        Arrows::Never => return false,
        Arrows::Auto => {}
    }
    if state.active_page.is_some() {
        return false;
    }
    if state.active_app.is_some() && sessions.foreground_internal_mut().is_some() {
        return true;
    }
    let started = match (state.active_app.is_some(), sessions.foreground) {
        (true, Some(id)) => sessions.get(id),
        (true, None) => None,
        (false, _) => sessions.dashboard(&state.active_dashboard),
    }
    .is_some_and(|s| s.uptime() >= ARROWS_AFTER);
    started && shown_pty(state, sessions).is_some_and(|p| !p.wants_mouse())
}

// ── The bar ──────────────────────────────────────────────────────────────────

fn store_locked(state: &TuiosState) -> bool {
    state.active_page.as_deref() == Some("appstore") && state.app_store.ui_locked()
}

fn close_menus(state: &mut TuiosState) {
    if state.nav_expanded || state.focus == FocusTarget::Navbar {
        state.focus = FocusTarget::Main;
    }
    close_nav_menus(state);
    state.task_bar.menu = None;
    state.task_bar.focused = false;
}

fn press(button: BarButton, c: &mut Ctx) -> Vec<KeyEvent> {
    c.state.touch.press(button);
    match button {
        BarButton::Back => return back(c),
        BarButton::Home => home(c.state),
        BarButton::Apps => apps(c),
        BarButton::Keyboard => open_keyboard(c.state, "Tap the screen to open the keyboard"),
        _ => return button.key().into_iter().collect(),
    }
    Vec::new()
}

fn open_keyboard(state: &mut TuiosState, note: &str) {
    state.touch.open_keyboard();
    state.popup = Some((note.to_string(), Instant::now()));
}

/// Up one level: out of a dialog, a menu, a sub-page, then the page itself. Never leaves
/// tuiOS, unlike Esc.
fn back(c: &mut Ctx) -> Vec<KeyEvent> {
    let state = &mut *c.state;
    let esc = || vec![key(KeyCode::Esc)];
    let up = || vec![key(KeyCode::Backspace)];
    if state.touch.confirm.take().is_some() {
        return Vec::new();
    }
    if state.exit_confirm.is_some() || state.switcher.is_some() || state.run_source_dialog.is_some() {
        return esc();
    }
    if state.nav_submenu.take().is_some() {
        state.submenu_cursor = 0;
        return Vec::new();
    }
    if state.nav_expanded || state.task_bar.menu.is_some() {
        close_menus(state);
        return Vec::new();
    }
    close_menus(state);
    state.focus = FocusTarget::Main;

    match state.active_page.as_deref() {
        Some("appstore") => {
            let ss = &mut state.app_store;
            if ss.focus == AppStoreFocus::Queue && ss.queue.item_focused {
                ss.queue.item_focused = false;
                return Vec::new();
            }
            let inside = ss.confirm_dialog.is_some()
                || ss.install_location_dialog
                || ss.readme_focused()
                || ss.browser.active
                || ss.filter_panel_open
                || (ss.focus == AppStoreFocus::SearchBar && !ss.search_query.is_empty());
            // Every pane is on screen at once, so stepping between them would look like
            // Back had done nothing
            if !inside {
                ss.snap_terminal_to_bottom();
                ss.focus = AppStoreFocus::LeftPane;
                ss.in_right_actions = false;
            }
            esc()
        }
        Some("settings") => {
            let ss = &mut state.settings;
            if std::mem::take(&mut ss.awaiting_key) || std::mem::take(&mut ss.editing_setting) {
                return Vec::new();
            }
            ss.terminal_focused = false;
            if ss.dialog_open() {
                return esc();
            }
            if ss.subpage.is_none() {
                ss.in_right_pane = false;
            }
            up()
        }
        Some("taskmanager" | "system") => {
            let tm = &mut state.task_manager;
            let inside = tm.confirm.is_some() || tm.viewer.is_some() || tm.perf_zoom;
            if !inside {
                tm.focus = TmFocus::Tabs;
            }
            up()
        }
        Some(_) => up(),
        None if state.active_app.is_some() => {
            if let Some(app) = c.sessions.foreground_internal_mut() {
                return vec![key(app.back_key())];
            }
            if c.sessions.foreground_pty_mut().is_some() { esc() } else { up() }
        }
        None => {
            // On the home screen Esc would shut tuiOS down, so it goes straight to the app
            if let Some(pty) = shown_pty(state, c.sessions) {
                forward_to_pty(pty, key(KeyCode::Esc));
            }
            Vec::new()
        }
    }
}

/// The home dashboard, or the Touchscreen page if Home is set to that. Whatever was open
/// keeps running in the background.
fn home(state: &mut TuiosState) {
    if store_locked(state) {
        ui_lock_popup(state);
        return;
    }
    state.touch.confirm = None;
    state.exit_confirm = None;
    state.switcher = None;
    state.run_source_dialog = None;
    state.settings.awaiting_key = false;
    close_menus(state);
    if state.active_page.as_deref() == Some("appstore") {
        state.app_store.reset_pane_sizes();
    }
    state.touchscreen.go_home();
    state.active_page = state.touch.cfg.home_is_page.then(|| "touchscreen".to_string());
    state.active_app = None;
    state.page_return = None;
    state.focus = FocusTarget::Main;
}

fn apps(c: &mut Ctx) {
    let state = &mut *c.state;
    if state.exit_confirm.is_some() || state.touch.confirm.is_some() {
        return;
    }
    if store_locked(state) {
        ui_lock_popup(state);
        return;
    }
    if !state.touch.cfg.apps_menu {
        if state.switcher.take().is_none() {
            close_menus(state);
            switcher::open(state, c.sessions);
        }
        return;
    }
    let Some(index) = c.nav_items.iter().position(|i| i.label == "Apps") else { return };
    let open = state.nav_expanded && state.nav_cursor == index;
    close_menus(state);
    if !open {
        state.nav_cursor = index;
        state.nav_expanded = true;
        state.focus = FocusTarget::Navbar;
    }
}

// ── Risky taps ───────────────────────────────────────────────────────────────

/// Do `action`, asking first unless that is switched off.
fn risky(question: String, yes: &str, action: Risky, c: &mut Ctx) -> Vec<KeyEvent> {
    if !c.state.touch.cfg.confirm_risky {
        return run_risky(action, c);
    }
    c.state.touch.confirm = Some(Confirm { question, yes: yes.to_string(), action, cursor: 0 });
    Vec::new()
}

fn run_risky(action: Risky, c: &mut Ctx) -> Vec<KeyEvent> {
    match action {
        Risky::Press(key) => return vec![key],
        Risky::Nav(action) => {
            close_menus(c.state);
            c.state.pending_nav_action = Some(action);
        }
        Risky::Close(id) => {
            let events = c.sessions.close(id);
            apply_session_events(c.state, c.sessions, events);
            switcher::reload(c.state, c.sessions);
        }
        Risky::CloseAll => {
            let ids: Vec<_> = c.sessions.iter().filter(|s| s.is_live() && !s.is_stopping()).map(|s| s.id).collect();
            for id in ids {
                let events = c.sessions.close(id);
                apply_session_events(c.state, c.sessions, events);
            }
        }
        Risky::ResetTiles => {
            touchscreen::library::reset();
            c.state.touchscreen.picked = None;
            c.state.touchscreen.reload();
        }
        Risky::Session(action, id) => {
            close_menus(c.state);
            let events = task_manager::keys::run_action(action, id, c.state, c.sessions);
            apply_session_events(c.state, c.sessions, events);
        }
    }
    Vec::new()
}

fn answer(yes: bool, c: &mut Ctx) -> Vec<KeyEvent> {
    match c.state.touch.confirm.take() {
        Some(confirm) if yes => run_risky(confirm.action, c),
        _ => Vec::new(),
    }
}

/// Keys while "Are you sure?" is open.
pub(super) fn confirm_key(ev: KeyEvent, c: &mut Ctx) -> Vec<KeyEvent> {
    let Some(confirm) = c.state.touch.confirm.as_mut() else { return Vec::new() };
    match ev.code {
        KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down | KeyCode::Tab => {
            confirm.cursor = 1 - confirm.cursor.min(1);
        }
        KeyCode::Enter => {
            let yes = confirm.cursor == 1;
            return answer(yes, c);
        }
        KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') => c.state.touch.confirm = None,
        _ => {}
    }
    Vec::new()
}

/// Shut down or restart. tuiOS already asks when apps are running; ask here otherwise.
fn leave(action: &str, c: &mut Ctx) -> Vec<KeyEvent> {
    let asks_anyway = task_manager::config::load().warn_on_exit && !c.sessions.ending_with_tuios().is_empty();
    if asks_anyway {
        return run_risky(Risky::Nav(action.to_string()), c);
    }
    let (question, yes) = match action {
        "system:restart" => ("Restart tuiOS?", "Restart"),
        _ => ("Shut down tuiOS?", "Shut Down"),
    };
    risky(question.to_string(), yes, Risky::Nav(action.to_string()), c)
}

// ── Taps ─────────────────────────────────────────────────────────────────────

fn tap(hit: Hit, c: &mut Ctx) -> Vec<KeyEvent> {
    // "Press a key…" gives up when something else is tapped
    if hit.target != Target::Bar(BarButton::Back) {
        c.state.settings.awaiting_key = false;
    }
    let one_tap = !hit.row || !c.state.touch.cfg.select_first;
    let enter = vec![key(KeyCode::Enter)];
    // A list row opens on the first tap, or on the second when it has to be selected first
    let open = |was_selected: bool| if one_tap || was_selected { enter.clone() } else { Vec::new() };

    match hit.target {
        Target::Nothing => Vec::new(),
        Target::Key(key) => vec![key],
        Target::Bar(button) => press(button, c),
        Target::Main | Target::Pty | Target::CloseMenus => {
            close_menus(c.state);
            c.state.focus = FocusTarget::Main;
            Vec::new()
        }
        Target::DismissPopup => {
            c.state.popup = None;
            Vec::new()
        }
        Target::Confirm(yes) => answer(yes, c),
        Target::ExitConfirm(i) => {
            if let Some(confirm) = c.state.exit_confirm.as_mut() {
                confirm.cursor = i;
            }
            enter
        }
        Target::RunSource(i) => {
            let was = c.state.run_source_dialog.as_mut().is_some_and(|d| std::mem::replace(&mut d.3, i) == i);
            open(was)
        }
        Target::SwitcherRow(i) => {
            let was = c.state.switcher.as_mut().is_some_and(|sw| std::mem::replace(&mut sw.cursor, i) == i);
            open(was)
        }
        Target::SwitcherClose(id) => {
            let Some(label) = c.sessions.get(id).map(|s| s.label.clone()) else { return Vec::new() };
            risky(format!("Quit {}?", label), "Quit", Risky::Close(id), c)
        }
        Target::NavItem(i) => tap_nav_item(i, c),
        Target::MenuRow(i) => tap_menu_row(i, false, one_tap, c),
        Target::SubMenuRow(i) => tap_menu_row(i, true, one_tap, c),
        Target::Tile(ident) => {
            if store_locked(c.state) {
                ui_lock_popup(c.state);
                return Vec::new();
            }
            close_nav_menus(c.state);
            if let Some(id) = task_manager::bar::tap_tile(&ident, c.state, c.sessions) {
                show_session(c.state, c.sessions, id);
            }
            Vec::new()
        }
        Target::TileScroll(right) => {
            let bar = &mut c.state.task_bar;
            // Focus would pull the bar straight back to the selected tile
            bar.focused = false;
            bar.menu = None;
            bar.scroll = if right { bar.scroll + 1 } else { bar.scroll.saturating_sub(1) };
            Vec::new()
        }
        Target::TileMenuRow(i) => {
            let was = task_manager::bar::select_menu_row(i, c.state);
            if !one_tap && !was {
                return Vec::new();
            }
            match task_manager::bar::menu_row_quits(i, c.state, c.sessions) {
                Some(what) => risky(format!("Quit {}?", what), "Quit", Risky::Press(key(KeyCode::Enter)), c),
                None => enter,
            }
        }
        Target::SettingsCategory(_)
        | Target::SettingsRow(_)
        | Target::SettingsStep(_)
        | Target::SettingsDialog(_)
        | Target::ImportRow(_) => tap_settings(hit.target, one_tap, c),
        Target::Store(target) => tap_store(target, one_tap, c),
        Target::Tm(target) => tap_task_manager(target, one_tap, c),
        Target::Ts(target) => {
            c.state.touchscreen.touched();
            tap_touchscreen(target, c)
        }
    }
}

fn tap_nav_item(i: usize, c: &mut Ctx) -> Vec<KeyEvent> {
    let state = &mut *c.state;
    if store_locked(state) {
        ui_lock_popup(state);
        return Vec::new();
    }
    let was_open = state.nav_expanded && state.nav_cursor == i;
    close_menus(state);
    if was_open {
        return Vec::new();
    }
    state.focus = FocusTarget::Navbar;
    state.nav_cursor = i;
    vec![key(KeyCode::Enter)]
}

fn tap_menu_row(i: usize, submenu: bool, one_tap: bool, c: &mut Ctx) -> Vec<KeyEvent> {
    let state = &mut *c.state;
    let Some(NavContent::Children(children)) = c.nav_items.get(state.nav_cursor).map(|n| &n.content) else {
        return Vec::new();
    };
    let (row, was) = if submenu {
        let Some(category) = &state.nav_submenu else { return Vec::new() };
        let row = apps_in_category(children, category).into_iter().nth(i);
        (row, std::mem::replace(&mut state.submenu_cursor, i) == i)
    } else {
        let row = visible_children(children, &state.nav_collapsed, nav_options().submenu).into_iter().nth(i);
        let was = state.nav_submenu.is_none() && state.dropdown_cursor == i;
        state.dropdown_cursor = i;
        state.nav_submenu = None;
        state.submenu_cursor = 0;
        (row, was)
    };
    let Some((_, action)) = row else { return Vec::new() };
    if !one_tap && !was && !is_nav_header(&action) {
        return Vec::new();
    }
    match action.as_str() {
        "system:shutdown" | "system:restart" => leave(&action, c),
        _ => vec![key(KeyCode::Enter)],
    }
}

fn tap_settings(target: Target, one_tap: bool, c: &mut Ctx) -> Vec<KeyEvent> {
    close_menus(c.state);
    c.state.focus = FocusTarget::Main;
    let ss = &mut c.state.settings;
    ss.terminal_focused = false;
    let enter = vec![key(KeyCode::Enter)];
    match target {
        Target::SettingsCategory(i) => {
            let was = !ss.in_right_pane && ss.category_cursor == i;
            ss.in_right_pane = false;
            ss.reset_right_pane();
            ss.category_cursor = i;
            if one_tap || was { enter } else { Vec::new() }
        }
        Target::SettingsStep(forward) => {
            c.state.needs_nav_rebuild |= settings::page::handle_setting_cycle(ss, forward);
            Vec::new()
        }
        Target::SettingsDialog(i) => {
            settings::page::select_dialog_button(ss, i);
            if ss.dialog_open() { enter } else { Vec::new() }
        }
        Target::ImportRow(i) => {
            let was = settings::pages::backup::select_import_row(ss, i);
            if one_tap || was { enter } else { Vec::new() }
        }
        Target::SettingsRow(i) => {
            if ss.editing_setting && settings::page::uses_vertical_cycle(ss) && ss.right_cursor != i {
                // A category has been picked up: put it where the tap was
                while ss.right_cursor != i {
                    let before = ss.right_cursor;
                    settings::page::handle_setting_cycle(ss, i > before);
                    if ss.right_cursor == before {
                        break;
                    }
                }
                ss.editing_setting = false;
                c.state.needs_nav_rebuild = true;
                return Vec::new();
            }
            let was = ss.in_right_pane && ss.right_cursor == i;
            if !was {
                ss.editing_setting = false;
            }
            ss.in_right_pane = true;
            ss.right_cursor = i;
            if !one_tap && !was {
                return Vec::new();
            }
            match (ss.selected_category(), ss.subpage, i) {
                (SettingsCategory::Power, _, 0) => leave("system:shutdown", c),
                (SettingsCategory::Power, _, 1) => leave("system:restart", c),
                (SettingsCategory::BackupRestore, None, i) if settings::pages::backup::resets_everything(i) => risky(
                    "Reset every setting to its default?".into(),
                    "Reset",
                    Risky::Press(key(KeyCode::Enter)),
                    c,
                ),
                _ => enter,
            }
        }
        _ => Vec::new(),
    }
}

fn text_field(state: &mut TuiosState) {
    if state.touch.cfg.auto_keyboard {
        open_keyboard(state, "Tap again to type");
    }
}

fn tap_store(target: StoreTap, one_tap: bool, c: &mut Ctx) -> Vec<KeyEvent> {
    close_menus(c.state);
    c.state.focus = FocusTarget::Main;
    let ss = &mut c.state.app_store;
    let enter = vec![key(KeyCode::Enter)];

    // The left pane stays visible beside the browser; using it leaves the browser
    let left = matches!(
        target,
        StoreTap::Search | StoreTap::Filter(_) | StoreTap::SortOption(_) | StoreTap::ListRow(_)
    );
    if left && ss.browser.active {
        ss.browser.active = false;
        ss.browser.search_query.clear();
    }
    if ss.focus == AppStoreFocus::Terminal && target != StoreTap::Terminal {
        ss.snap_terminal_to_bottom();
    }

    match target {
        StoreTap::Search => {
            ss.collapse_filter_panel();
            ss.focus = AppStoreFocus::SearchBar;
            text_field(c.state);
            Vec::new()
        }
        StoreTap::BrowseButton => {
            if ss.browser.active {
                return Vec::new();
            }
            ss.collapse_filter_panel();
            ss.focus = AppStoreFocus::BrowserButton;
            enter
        }
        StoreTap::Filter(i) => {
            ss.focus = AppStoreFocus::FilterPanel;
            ss.filter_panel_cursor = i;
            // Its own row toggles the dropdown; any other row closes it first
            if ss.sort_dropdown_open {
                ss.sort_dropdown_open = false;
                if i == 1 {
                    return Vec::new();
                }
            }
            enter
        }
        StoreTap::SortOption(i) => {
            ss.focus = AppStoreFocus::FilterPanel;
            ss.sort_dropdown_cursor = i;
            enter
        }
        StoreTap::ListRow(i) => {
            let was = ss.left_cursor == i && ss.focus == AppStoreFocus::LeftPane;
            if ss.left_cursor != i {
                ss.left_cursor = i;
                ss.reset_right_pane();
            }
            ss.focus = AppStoreFocus::LeftPane;
            let header = matches!(ss.left_visible_rows.get(i), Some(LeftRowKind::CategoryHeader(_)));
            if one_tap || was || header { enter } else { Vec::new() }
        }
        StoreTap::Details => {
            // A minimised pane is one line, and tapping it brings the pane back
            ss.focus = AppStoreFocus::RightPane;
            if ss.details_minimised() {
                return enter;
            }
            ss.in_right_actions = true;
            Vec::new()
        }
        StoreTap::Action(i) => {
            ss.focus = AppStoreFocus::RightPane;
            ss.in_right_actions = true;
            ss.right_action_cursor = i;
            enter
        }
        StoreTap::Terminal => {
            // A second tap expands or shrinks it, as Enter does
            let was = ss.focus == AppStoreFocus::Terminal;
            ss.focus = AppStoreFocus::Terminal;
            if was || ss.terminal_minimised() { enter } else { Vec::new() }
        }
        StoreTap::Queue => {
            ss.focus = AppStoreFocus::Queue;
            ss.queue.clamp_cursor();
            if ss.queue_minimised() { enter } else { Vec::new() }
        }
        StoreTap::QueueRow(i) => {
            let close = ss.focus == AppStoreFocus::Queue && ss.queue.cursor == i && ss.queue.item_focused;
            ss.focus = AppStoreFocus::Queue;
            ss.queue.cursor = i;
            ss.queue.item_focused = false;
            if close { Vec::new() } else { enter }
        }
        StoreTap::QueueOption(i) => {
            ss.queue.option_cursor = i;
            enter
        }
        StoreTap::QueueKey(ch) => {
            ss.focus = AppStoreFocus::Queue;
            ss.queue.clamp_cursor();
            vec![key(KeyCode::Char(ch))]
        }
        StoreTap::Confirm(i) => {
            ss.confirm_cursor = i;
            enter
        }
        StoreTap::InstallMethod(i) => {
            let was = std::mem::replace(&mut ss.install_location_cursor, i) == i;
            if one_tap || was { enter } else { Vec::new() }
        }
        StoreTap::ReadmeButton(i) => {
            if !ss.browser.active {
                ss.focus = AppStoreFocus::RightPane;
            }
            if let Some(view) = ss.readme.as_mut() {
                view.button_cursor = i;
            }
            enter
        }
        StoreTap::BrowserSearch => {
            ss.browser.focus = BrowserFocus::SearchBar;
            text_field(c.state);
            Vec::new()
        }
        StoreTap::BrowserRepo => {
            ss.browser.focus = BrowserFocus::RepoButton;
            enter
        }
        StoreTap::BrowserReadmes => {
            ss.browser.focus = BrowserFocus::ReadmeButton;
            enter
        }
        StoreTap::BrowserCollapse => {
            ss.browser.focus = BrowserFocus::CollapseToggle;
            enter
        }
        StoreTap::BrowserDescriptions => {
            ss.browser.focus = BrowserFocus::DescriptionToggle;
            enter
        }
        StoreTap::BrowserRow(i) => {
            let was = ss.browser.focus == BrowserFocus::List && ss.browser.cursor == i;
            let header = !matches!(
                ss.browser.visible_rows.get(i),
                Some(crate::app_store::awesome_ratatui_manager::RowKind::App(_))
            );
            ss.browser.focus = BrowserFocus::List;
            ss.browser.cursor = i;
            ss.browser.probe_selected();
            if one_tap || was || header { enter } else { Vec::new() }
        }
        StoreTap::BrowserAction(i) => {
            ss.browser.action_cursor = i;
            enter
        }
    }
}

fn tap_task_manager(target: TmTap, one_tap: bool, c: &mut Ctx) -> Vec<KeyEvent> {
    close_menus(c.state);
    c.state.focus = FocusTarget::Main;
    let enter = vec![key(KeyCode::Enter)];
    let rows = {
        let m = metrics::read();
        task_manager::state::rows(c.sessions, &c.state.task_manager, &m)
    };
    let tm = &mut c.state.task_manager;
    match target {
        TmTap::Tab(i) => {
            tm.tab = Tab::ALL[i.min(Tab::ALL.len() - 1)];
            tm.focus = TmFocus::Content;
            tm.viewer = None;
            tm.confirm = None;
            tm.perf_zoom = false;
            Vec::new()
        }
        TmTap::Row(i) => {
            let Some(row) = rows.get(i).copied() else { return Vec::new() };
            let was = tm.selected == row;
            tm.selected = row;
            tm.last_index = i;
            tm.focus = TmFocus::Content;
            if one_tap || was { enter } else { Vec::new() }
        }
        TmTap::Action(i) => {
            tm.focus = TmFocus::Actions;
            tm.action_cursor = i;
            let RowId::Session(id) = tm.selected else { return Vec::new() };
            let Some(s) = c.sessions.get(id) else { return Vec::new() };
            let label = s.label.clone();
            match actions_for(s).get(i).copied() {
                Some(action @ TmAction::Quit) => risky(format!("Quit {}?", label), "Quit", Risky::Session(action, id), c),
                Some(action @ TmAction::ForceKill) => {
                    risky(format!("Force kill {}?", label), "Force Kill", Risky::Session(action, id), c)
                }
                _ => enter,
            }
        }
        TmTap::Panel(i) => {
            tm.focus = TmFocus::Content;
            tm.perf_cursor = i;
            enter
        }
        TmTap::Interface(i) => {
            tm.focus = TmFocus::Content;
            tm.net_cursor = i;
            Vec::new()
        }
        TmTap::StartupRow(i) | TmTap::StartupMode(i) => {
            let was = tm.focus == TmFocus::Content && tm.startup_cursor == i;
            tm.focus = TmFocus::Content;
            tm.startup_cursor = i;
            if matches!(target, TmTap::StartupMode(_)) {
                return vec![key(KeyCode::Right)];
            }
            if one_tap || was { enter } else { Vec::new() }
        }
        TmTap::Confirm(i) => {
            tm.confirm_cursor = i;
            enter
        }
    }
}

/// Enter on whatever the arrow keys are on.
pub(super) fn touchscreen_enter(state: &mut TuiosState, sessions: &mut Sessions) {
    if let Some(tap) = state.touchscreen.focus() {
        tap_touchscreen(tap, &mut Ctx { state, sessions, nav_items: &[] });
    }
}

fn tap_touchscreen(tap: TsTap, c: &mut Ctx) -> Vec<KeyEvent> {
    close_menus(c.state);
    c.state.focus = FocusTarget::Main;
    let label = |c: &Ctx, id| c.sessions.get(id).map(|s| s.label.clone());
    match tap {
        TsTap::Open(action) | TsTap::Dock(action) => {
            if matches!(action.as_str(), "system:shutdown" | "system:restart") {
                return leave(&action, c);
            }
            c.state.pending_nav_action = Some(action);
        }
        TsTap::Show(id) => {
            let events = switcher::activate(switcher::Target::Session(id), c.state, c.sessions);
            apply_session_events(c.state, c.sessions, events);
        }
        TsTap::Pause(id) => {
            let suspended = c.sessions.get(id).is_some_and(|s| s.phase == Phase::Suspended);
            let action = if suspended { TmAction::Resume } else { TmAction::Suspend };
            let events = task_manager::keys::run_action(action, id, c.state, c.sessions);
            apply_session_events(c.state, c.sessions, events);
        }
        TsTap::Quit(id) => {
            let Some(label) = label(c, id) else { return Vec::new() };
            return risky(format!("Quit {}?", label), "Quit", Risky::Session(TmAction::Quit, id), c);
        }
        TsTap::QuitAll => {
            let question = format!("Quit all {} running apps?", c.sessions.live_count());
            return risky(question, "Quit All", Risky::CloseAll, c);
        }
        TsTap::Reset => {
            let question = "Put every tile back where it was, and show hidden ones?".to_string();
            return risky(question, "Reset", Risky::ResetTiles, c);
        }
        TsTap::Pin => {
            if let Some(held) = &c.state.touchscreen.picked {
                crate::app_store::actions::toggle_favourite(action_key(held));
                c.state.touchscreen.reload();
                c.state.needs_nav_rebuild = true;
            }
        }
        tap => c.state.touchscreen.tap(tap),
    }
    Vec::new()
}

// ── Swipes ───────────────────────────────────────────────────────────────────

/// Move whatever is under the finger by `rows` (positive = further down).
fn scroll(x: u16, y: u16, rows: i32, c: &mut Ctx) {
    let Some(target) = hits::scroll_at(x, y) else { return };
    let state = &mut *c.state;
    let by = rows as isize;
    let shifted = |value: usize, max: usize| (value.min(max) as isize + by).clamp(0, max as isize) as usize;
    match target {
        Scroll::App => {
            let name = if rows > 0 { "Down" } else { "Up" };
            if let Some(app) = c.sessions.foreground_internal_mut() {
                for _ in 0..rows.unsigned_abs() {
                    app.handle_key(name);
                }
            }
        }
        Scroll::Pty => {
            if let Some(pty) = shown_pty(state, c.sessions) {
                pty.scroll_rows(rows);
            }
        }
        Scroll::Menu(list) => {
            if let Some(cursor) = list.cursor_after(rows) {
                state.dropdown_cursor = cursor;
            }
        }
        Scroll::SubMenu(list) => {
            if let Some(cursor) = list.cursor_after(rows) {
                state.submenu_cursor = cursor;
            }
        }
        Scroll::Switcher(list) => {
            if let (Some(cursor), Some(sw)) = (list.cursor_after(rows), state.switcher.as_mut()) {
                sw.cursor = cursor;
            }
        }
        // Counted back from the newest line
        Scroll::Logs(max) => state.log_scroll = max - shifted(max - state.log_scroll.min(max), max),
        Scroll::SettingsOutput => {
            let max = state.settings.terminal_output.len().saturating_sub(1);
            state.settings.terminal_scroll = shifted(state.settings.terminal_scroll, max);
        }
        Scroll::SettingsDialog => settings::pages::developer::scroll_dialog(&mut state.settings, by),
        Scroll::ImportPreview(list) => settings::pages::backup::scroll_preview(&mut state.settings, list, rows),
        Scroll::Developer(list) => {
            if let Some(line) = list.cursor_after(rows) {
                settings::pages::developer::select_line(&mut state.settings, line);
            }
        }
        Scroll::Backups(list) => {
            if let Some(cursor) = list.cursor_after(rows) {
                if state.settings.subpage == Some(SubPage::Backups) {
                    state.settings.right_cursor = cursor;
                }
            }
        }
        Scroll::StoreList(list) => {
            let ss = &mut state.app_store;
            let Some(first) = list.scrolled(rows) else { return };
            ss.left_scroll.set(first);
            // The selection only follows once it would scroll out of sight
            let last = (first + list.visible).min(list.total).saturating_sub(1);
            let mut cursor = ss.left_cursor.clamp(first, last);
            while cursor < last && matches!(ss.left_visible_rows.get(cursor), Some(LeftRowKind::Spacer)) {
                cursor += 1;
            }
            if cursor != ss.left_cursor {
                ss.left_cursor = cursor;
                ss.reset_right_pane();
            }
        }
        Scroll::StoreDetails => {
            let ss = &mut state.app_store;
            let max = ss.right_total_lines.get().saturating_sub(ss.right_view_height.get());
            ss.right_scroll = shifted(ss.right_scroll, max);
        }
        Scroll::StoreTerminal => {
            let ss = &mut state.app_store;
            let max = ss.terminal_max_scroll();
            ss.terminal_scroll = shifted(ss.effective_terminal_scroll(), max);
            ss.terminal_follow = ss.terminal_scroll >= max;
        }
        Scroll::StoreQueue => {
            let queue = &mut state.app_store.queue;
            queue.item_focused = false;
            queue.cursor = shifted(queue.cursor, queue.items.len().saturating_sub(1));
        }
        Scroll::Browser(list) => {
            let browser = &mut state.app_store.browser;
            let Some(first) = list.scrolled(rows) else { return };
            browser.scroll = first;
            browser.cursor = browser.cursor.clamp(first, (first + list.visible).min(list.total).saturating_sub(1));
        }
        Scroll::Readme => {
            if let Some(view) = state.app_store.readme.as_mut() {
                view.scroll_by(by);
            }
        }
        Scroll::TmList(list) => {
            if let Some(cursor) = list.cursor_after(rows) {
                let m = metrics::read();
                let ids = task_manager::state::rows(c.sessions, &state.task_manager, &m);
                if let Some(row) = ids.get(cursor) {
                    state.task_manager.selected = *row;
                    state.task_manager.last_index = cursor;
                    state.task_manager.focus = TmFocus::Content;
                }
            }
        }
        Scroll::TmStartup(list) => {
            if let Some(cursor) = list.cursor_after(rows) {
                state.task_manager.startup_cursor = cursor;
            }
        }
        Scroll::TmInterfaces(list) => {
            if let Some(cursor) = list.cursor_after(rows) {
                state.task_manager.net_cursor = cursor;
            }
        }
        Scroll::TmViewer => {
            if let Some(pty) = state.task_manager.viewer.and_then(|id| c.sessions.pty_mut(id)) {
                pty.scroll_by(-by);
            }
        }
        Scroll::TsPages => state.touchscreen.swipe(rows),
    }
}

/// A key press or a tap, for skipping the boot animation.
pub fn is_press(ev: &Event) -> bool {
    match ev {
        Event::Key(k) => k.kind == KeyEventKind::Press,
        Event::Mouse(m) => m.kind == MouseEventKind::Down(MouseButton::Left),
        _ => false,
    }
}
