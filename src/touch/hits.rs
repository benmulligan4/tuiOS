//! What is on screen and where, so a tap can be matched to it.
//!
//! Renderers record their rows and buttons as they draw them; the event loop looks taps
//! up afterwards. Whatever is drawn last wins, exactly as it does on screen.

use std::cell::RefCell;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

use crate::task_manager::bar::TileKey;
use crate::tuios::sessions::SessionId;

use super::bar::BarButton;

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// Swallows the tap (the body of a dialog, for instance).
    Nothing,
    /// The same as pressing this key.
    Key(KeyEvent),
    Bar(BarButton),
    /// The main container: gives it focus.
    Main,
    /// An embedded app's screen.
    Pty,
    CloseMenus,
    DismissPopup,
    NavItem(usize),
    MenuRow(usize),
    SubMenuRow(usize),
    Tile(TileKey),
    /// A "more tiles" marker on the Task Manager bar; true scrolls right.
    TileScroll(bool),
    TileMenuRow(usize),
    SwitcherRow(usize),
    SwitcherClose(SessionId),
    ExitConfirm(usize),
    /// Answer to the "Are you sure?" shown for risky taps.
    Confirm(bool),
    RunSource(usize),
    SettingsCategory(usize),
    SettingsRow(usize),
    /// The ◄ (false) or ► (true) of the setting being changed.
    SettingsStep(bool),
    SettingsDialog(usize),
    /// A row of the import preview.
    ImportRow(usize),
    Store(StoreTap),
    Tm(TmTap),
    /// A button on the tutorial's card.
    Tutorial(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StoreTap {
    Search,
    BrowseButton,
    Filter(usize),
    SortOption(usize),
    ListRow(usize),
    Details,
    /// The compact view's Show/Hide row.
    DetailsToggle,
    Action(usize),
    Terminal,
    Queue,
    QueueRow(usize),
    QueueOption(usize),
    /// A queue-wide shortcut: p pause, x clear, m minimise.
    QueueKey(char),
    Confirm(usize),
    InstallMethod(usize),
    ReadmeButton(usize),
    BrowserSearch,
    BrowserRepo,
    BrowserReadmes,
    BrowserCollapse,
    BrowserDescriptions,
    BrowserRow(usize),
    BrowserAction(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TmTap {
    Tab(usize),
    Row(usize),
    Action(usize),
    Panel(usize),
    Interface(usize),
    StartupRow(usize),
    StartupMode(usize),
    Confirm(usize),
}

/// What a swipe or the mouse wheel moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scroll {
    /// A built-in app: sent as ↑ ↓.
    App,
    Pty,
    Menu(List),
    SubMenu(List),
    Switcher(List),
    /// The log viewer; holds how far back it can go.
    Logs(usize),
    SettingsOutput,
    /// A Developer dialog's text.
    SettingsDialog,
    /// The import preview; its rows are lines on screen.
    ImportPreview(List),
    Backups(List),
    /// A Developer list; its rows are lines on screen.
    Developer(List),
    StoreList(List),
    StoreDetails,
    StoreTerminal,
    StoreQueue,
    Browser(List),
    Readme,
    TmList(List),
    TmStartup(List),
    TmInterfaces(List),
    TmViewer,
}

/// The part of a list that is on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct List {
    pub first: usize,
    pub visible: usize,
    pub total: usize,
}

impl List {
    /// First row after moving `rows` down (or up when negative); None at that end already.
    pub fn scrolled(self, rows: i32) -> Option<usize> {
        let max = self.total.saturating_sub(self.visible) as i64;
        let next = (self.first as i64 + rows as i64).clamp(0, max) as usize;
        (next != self.first).then_some(next)
    }

    /// Most lists here follow their cursor, keeping it on the bottom row once they have
    /// scrolled. This is the cursor that puts the list `rows` further on.
    pub fn cursor_after(self, rows: i32) -> Option<usize> {
        let first = self.scrolled(rows)?;
        Some((first + self.visible).min(self.total).saturating_sub(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Style {
    /// One of many in a list: may need a second tap to open.
    Row,
    /// Small and on its own, so near misses count.
    Button,
    /// A pane or background.
    Area,
}

#[derive(Debug, Clone)]
enum Kind {
    Tap(Target, Style),
    Scroll(Scroll),
    /// Hides everything recorded so far under it.
    Barrier,
}

#[derive(Debug, Clone)]
struct Entry {
    rect: Rect,
    kind: Kind,
}

#[derive(Default)]
struct HitMap {
    on: bool,
    /// Record without touch, for the tutorial.
    recording: bool,
    entries: Vec<Entry>,
}

thread_local! {
    static HITS: RefCell<HitMap> = RefCell::new(HitMap::default());
}

/// Forget the last frame. Nothing is recorded while `on` is false.
pub fn begin(on: bool) {
    HITS.with_borrow_mut(|h| {
        h.on = on;
        h.recording = on;
        h.entries.clear();
    });
}

/// Record this frame even though touch may be off: the tutorial points at what it finds.
pub fn record() {
    HITS.with_borrow_mut(|h| h.recording = true);
}

/// The area covering everything recorded so far this frame that matches.
pub fn find_area(matching: impl Fn(&Target) -> bool) -> Option<Rect> {
    HITS.with_borrow(|h| {
        h.entries
            .iter()
            .filter(|e| matches!(&e.kind, Kind::Tap(target, _) if matching(target)))
            .map(|e| e.rect)
            .reduce(|a, b| a.union(b))
    })
}

/// Touch is on, so renderers may add touch-only controls.
pub fn active() -> bool {
    HITS.with_borrow(|h| h.on)
}

fn push(rect: Rect, kind: Kind) {
    if rect.is_empty() {
        return;
    }
    HITS.with_borrow_mut(|h| {
        if h.recording {
            h.entries.push(Entry { rect, kind });
        }
    });
}

pub fn area(rect: Rect, target: Target) {
    push(rect, Kind::Tap(target, Style::Area));
}

pub fn button(rect: Rect, target: Target) {
    push(rect, Kind::Tap(target, Style::Button));
}

pub fn row(rect: Rect, target: Target) {
    push(rect, Kind::Tap(target, Style::Row));
}

pub fn scroll(rect: Rect, scroll: Scroll) {
    push(rect, Kind::Scroll(scroll));
}

/// A menu over `under`: only what is recorded from here on can be tapped there, and a tap
/// beside it does `outside`.
pub fn overlay(under: Rect, outside: Target) {
    push(under, Kind::Barrier);
    area(under, outside);
}

/// A dialog in `rect` over `screen`. Tapping beside it closes it, like Esc.
pub fn dialog(screen: Rect, rect: Rect) {
    overlay(screen, Target::Key(key(KeyCode::Esc)));
    area(rect, Target::Nothing);
}

/// Line `index` of the text drawn in `text`, across its full width.
pub fn line(text: Rect, index: usize) -> Rect {
    if index >= text.height as usize {
        return Rect::ZERO;
    }
    Rect { y: text.y + index as u16, height: 1, ..text }
}

/// Make some of the spans on a left-aligned line into buttons.
pub fn spans(text: Rect, index: usize, spans: &[Span], target: impl Fn(usize) -> Option<Target>) {
    let line = line(text, index);
    let mut x = line.x;
    for (i, span) in spans.iter().enumerate() {
        let width = span.content.width() as u16;
        if let Some(target) = target(i) {
            button(Rect { x, width, ..line }.intersection(line), target);
        }
        x = x.saturating_add(width);
    }
}

pub fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// What a tap landed on.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub target: Target,
    pub rect: Rect,
    /// A list row, which may need a second tap to open.
    pub row: bool,
}

/// Everything at a point, topmost first, stopping at whatever hides the rest.
fn at(entries: &[Entry], x: u16, y: u16) -> impl Iterator<Item = &Entry> {
    entries
        .iter()
        .rev()
        .filter(move |e| e.rect.contains((x, y).into()))
        .take_while(|e| !matches!(e.kind, Kind::Barrier))
}

fn find(entries: &[Entry], x: u16, y: u16) -> Option<(Hit, Style)> {
    at(entries, x, y).find_map(|e| match &e.kind {
        Kind::Tap(target, style) => {
            Some((Hit { target: target.clone(), rect: e.rect, row: *style == Style::Row }, *style))
        }
        _ => None,
    })
}

/// What was drawn at this cell. Fingers are wider than a cell, so a tap that only hit a
/// background goes to a button right beside it when there is one.
pub fn tap_at(x: u16, y: u16) -> Option<Hit> {
    HITS.with_borrow(|h| {
        // A near miss on a menu or dialog never reaches what is behind it
        let hidden = |e: &Entry| matches!(e.kind, Kind::Barrier) && e.rect.contains((x, y).into());
        let entries = &h.entries[h.entries.iter().rposition(hidden).unwrap_or(0)..];
        let exact = find(entries, x, y);
        if let Some((hit, style)) = &exact {
            if *style != Style::Area || hit.target == Target::Pty {
                return exact.map(|(hit, _)| hit);
            }
        }
        for (dx, dy) in [(0, 1), (0, -1), (1, 0), (-1, 0), (2, 0), (-2, 0), (1, 1), (-1, 1), (1, -1), (-1, -1)] {
            let (Some(nx), Some(ny)) = (x.checked_add_signed(dx), y.checked_add_signed(dy)) else { continue };
            if let Some((hit, Style::Button)) = find(entries, nx, ny) {
                return Some(hit);
            }
        }
        exact.map(|(hit, _)| hit)
    })
}

pub fn scroll_at(x: u16, y: u16) -> Option<Scroll> {
    HITS.with_borrow(|h| {
        at(&h.entries, x, y).find_map(|e| match e.kind {
            Kind::Scroll(scroll) => Some(scroll),
            _ => None,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(x: u16, y: u16) -> Option<Target> {
        tap_at(x, y).map(|h| h.target)
    }

    #[test]
    fn the_topmost_target_wins_and_dialogs_hide_what_is_under_them() {
        begin(true);
        let screen = Rect::new(0, 0, 40, 20);
        area(screen, Target::Main);
        scroll(screen, Scroll::App);
        row(Rect::new(0, 5, 40, 1), Target::SettingsRow(1));
        assert_eq!(target(3, 5), Some(Target::SettingsRow(1)));
        assert_eq!(scroll_at(3, 5), Some(Scroll::App));

        dialog(screen, Rect::new(10, 3, 20, 6));
        assert_eq!(target(3, 5), Some(Target::Key(key(KeyCode::Esc))), "beside the dialog closes it");
        assert_eq!(target(15, 5), Some(Target::Nothing));
        assert_eq!(scroll_at(15, 5), None, "the page behind a dialog stays put");
    }

    #[test]
    fn near_misses_reach_buttons_but_not_rows() {
        begin(true);
        area(Rect::new(0, 0, 40, 20), Target::Main);
        button(Rect::new(10, 5, 6, 1), Target::Confirm(true));
        row(Rect::new(0, 10, 40, 1), Target::SettingsRow(0));
        assert_eq!(target(12, 6), Some(Target::Confirm(true)));
        assert_eq!(target(17, 5), Some(Target::Confirm(true)));
        assert_eq!(target(19, 5), Some(Target::Main));
        assert_eq!(target(12, 11), Some(Target::Main), "the gap under a list is not its last row");
    }

    #[test]
    fn a_near_miss_on_a_menu_does_not_reach_behind_it() {
        begin(true);
        button(Rect::new(0, 0, 20, 1), Target::NavItem(0));
        overlay(Rect::new(0, 1, 40, 19), Target::CloseMenus);
        area(Rect::new(0, 1, 20, 5), Target::Nothing);
        assert_eq!(target(5, 1), Some(Target::Nothing), "the menu's border, one row under the navbar");
        assert_eq!(target(5, 0), Some(Target::NavItem(0)));
    }

    #[test]
    fn nothing_is_recorded_while_touch_is_off() {
        begin(false);
        button(Rect::new(0, 0, 5, 1), Target::Main);
        assert_eq!(target(0, 0), None);
    }

    #[test]
    fn the_tutorial_can_find_things_while_touch_is_off() {
        begin(false);
        record();
        row(Rect::new(2, 3, 10, 1), Target::MenuRow(0));
        row(Rect::new(2, 4, 10, 1), Target::MenuRow(1));
        assert!(!active(), "touch-only controls stay hidden");
        assert_eq!(find_area(|t| matches!(t, Target::MenuRow(_))), Some(Rect::new(2, 3, 10, 2)));
        assert_eq!(find_area(|t| *t == Target::MenuRow(7)), None);
    }

    #[test]
    fn scrolling_a_cursor_list_moves_the_view_straight_away() {
        let list = List { first: 0, visible: 10, total: 30 };
        assert_eq!(list.cursor_after(3), Some(12));
        assert_eq!(list.cursor_after(-1), None, "already at the top");
        let end = List { first: 20, ..list };
        assert_eq!(end.cursor_after(5), None, "already at the bottom");
        assert_eq!(end.cursor_after(-5), Some(24));
        assert_eq!(List { first: 0, visible: 10, total: 4 }.scrolled(1), None, "it all fits");
    }
}
