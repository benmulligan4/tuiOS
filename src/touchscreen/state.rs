//! What the Touchscreen page is showing, and what taps and keys do to it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use ratatui::layout::Rect;
use serde_json::Value;

use crate::touch::hits::{self, Target};
use crate::tuios::sessions::SessionId;

use super::library::{self, Library, Tile};

/// How often the tiles are checked for apps installed or renamed in the meantime.
const RELOAD_EVERY: Duration = Duration::from_secs(1);
/// Rows a finger has to move before the page turns.
const FLIP_ROWS: i32 = 3;
/// A pause this long ends a swipe. Terminals do not say when a finger is lifted.
const SWIPE_GAP: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Screen {
    #[default]
    Apps,
    Running,
    System,
}

impl Screen {
    pub const ALL: [Screen; 3] = [Screen::Apps, Screen::Running, Screen::System];
}

/// Which apps the Apps screen lists.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Favourites,
    Category(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum TsTap {
    Screen(Screen),
    /// A tile's action.
    Open(String),
    /// The same from the dock, where an app has a second tile.
    Dock(String),
    /// Next (true) or previous page.
    Flip(bool),
    /// Open or close the category picker.
    Picker,
    Filter(Filter),
    /// All the favourites, from the dock.
    Favourites,
    /// Start or finish arranging tiles.
    Edit,
    /// Arranging: pick this tile up, or put the one in hand here.
    Pick(String),
    /// Arranging: move the tile in hand one place on (true) or back.
    Move(bool),
    Pin,
    Hide,
    Reset,
    Show(SessionId),
    /// Suspend a running app, or wake it.
    Pause(SessionId),
    Quit(SessionId),
    QuitAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// Adds up a swipe's rows so that one swipe turns one page, however long it is.
#[derive(Debug, Clone, Default)]
struct Swipe {
    rows: i32,
    turned: bool,
    last: Option<Instant>,
}

impl Swipe {
    /// Some(true) when the page should turn forwards, Some(false) for backwards.
    fn feed(&mut self, rows: i32, now: Instant) -> Option<bool> {
        if self.last.is_none_or(|t| now.duration_since(t) > SWIPE_GAP) {
            *self = Swipe::default();
        }
        self.last = Some(now);
        self.rows += rows;
        if self.turned || self.rows.abs() < FLIP_ROWS {
            return None;
        }
        self.turned = true;
        Some(self.rows > 0)
    }
}

#[derive(Debug, Clone, Default)]
pub struct TouchscreenState {
    pub screen: Screen,
    pub filter: Filter,
    /// The category picker is open in place of the apps.
    pub picker: bool,
    pub editing: bool,
    /// The tile in hand while arranging.
    pub picked: Option<String>,
    /// Come back to this page once whatever was opened over it is closed.
    pub return_here: bool,
    pub library: Library,
    loaded: Option<Instant>,
    page: usize,
    /// Pages and tiles per page, as last drawn.
    pages: usize,
    per_page: usize,
    swipe: Swipe,
    /// Everything on the page that can be tapped, as last drawn, for the arrow keys.
    controls: Vec<(Rect, TsTap)>,
    focus: Option<TsTap>,
    /// Arrow keys are in use, so show what they are on.
    keys: bool,
}

impl TouchscreenState {
    pub fn refresh(
        &mut self,
        apps: &HashMap<String, Value>,
        dashboards: &HashMap<String, Value>,
        registered: &HashMap<String, Value>,
    ) {
        if self.loaded.is_some_and(|t| t.elapsed() < RELOAD_EVERY) {
            return;
        }
        self.library = Library::load(apps, dashboards, registered);
        self.loaded = Some(Instant::now());
    }

    pub fn reload(&mut self) {
        self.loaded = None;
    }

    /// The first page of apps, as if the page had just been opened.
    pub fn go_home(&mut self) {
        self.show(Screen::Apps);
        self.filter = Filter::All;
        self.return_here = false;
    }

    fn show(&mut self, screen: Screen) {
        self.screen = screen;
        self.picker = false;
        self.editing = false;
        self.picked = None;
        self.page = 0;
        self.focus = None;
    }

    /// Up one level within the page. False when there is nothing left to close.
    pub fn close_layer(&mut self) -> bool {
        if self.picker {
            self.picker = false;
        } else if self.picked.is_some() {
            self.picked = None;
            return true;
        } else if self.editing {
            self.editing = false;
        } else if self.screen == Screen::Apps && self.filter != Filter::All {
            self.filter = Filter::All;
        } else {
            return false;
        }
        self.page = 0;
        true
    }

    /// The tiles on the current screen, across all of its pages.
    pub fn tiles(&self) -> Vec<Tile> {
        let all = if self.screen == Screen::System { &self.library.system } else { &self.library.apps };
        all.iter()
            .filter(|t| self.editing || !t.hidden)
            .filter(|t| match &self.filter {
                _ if self.screen == Screen::System => true,
                Filter::All => true,
                Filter::Favourites => t.favourite,
                Filter::Category(c) => t.category == *c,
            })
            .cloned()
            .collect()
    }

    /// Taps that only change the page itself; `touch_input` handles the rest.
    pub fn tap(&mut self, tap: TsTap) {
        match tap {
            TsTap::Screen(screen) => {
                self.show(screen);
                self.filter = Filter::All;
            }
            TsTap::Flip(next) => self.flip(next),
            TsTap::Picker => {
                self.picker = !self.picker;
                self.page = 0;
            }
            TsTap::Filter(filter) => {
                self.show(Screen::Apps);
                self.filter = filter;
            }
            TsTap::Favourites => {
                self.show(Screen::Apps);
                self.filter = Filter::Favourites;
            }
            TsTap::Edit => {
                self.editing = !self.editing;
                self.picked = None;
            }
            TsTap::Pick(action) => match self.picked.take() {
                None => self.picked = Some(action),
                Some(held) if held != action => {
                    self.library.move_to(&held, &action);
                    self.reload();
                }
                Some(_) => {}
            },
            TsTap::Move(next) => self.nudge(next),
            TsTap::Hide => {
                if let Some(held) = &self.picked {
                    library::toggle_hidden(held);
                    self.reload();
                }
            }
            _ => {}
        }
    }

    fn nudge(&mut self, next: bool) {
        let Some(held) = self.picked.clone() else { return };
        let tiles = self.tiles();
        let Some(at) = tiles.iter().position(|t| t.action == held) else { return };
        let to = if next { at + 1 } else { at.wrapping_sub(1) };
        if let Some(neighbour) = tiles.get(to) {
            self.library.move_to(&held, &neighbour.action);
            self.reload();
            // Stay on the page the tile is on
            self.page = to / self.per_page.max(1);
        }
    }

    // ── Pages ────────────────────────────────────────────────────────────

    pub fn flip(&mut self, next: bool) {
        self.page = if next { (self.page + 1).min(self.pages.saturating_sub(1)) } else { self.page.saturating_sub(1) };
        self.focus = None;
    }

    pub fn swipe(&mut self, rows: i32) {
        if let Some(next) = self.swipe.feed(rows, Instant::now()) {
            self.flip(next);
        }
    }

    /// Settle on a page now it is known how many tiles fit on one. Returns (page, pages).
    pub(super) fn paginate(&mut self, tiles: usize, per_page: usize) -> (usize, usize) {
        self.per_page = per_page.max(1);
        self.pages = tiles.div_ceil(self.per_page).max(1);
        self.page = self.page.min(self.pages - 1);
        (self.page, self.pages)
    }

    // ── Arrow keys ───────────────────────────────────────────────────────

    pub(super) fn begin_frame(&mut self) {
        self.controls.clear();
        self.keys |= !hits::active();
    }

    /// Make `rect` do `tap`, for fingers and for the arrow keys.
    pub(super) fn control(&mut self, rect: Rect, tap: TsTap) {
        if !rect.is_empty() {
            hits::button(rect, Target::Ts(tap.clone()));
            self.controls.push((rect, tap));
        }
    }

    /// Let the last control be tapped anywhere in `rect`, which is around it.
    pub(super) fn enlarge_last(&mut self, rect: Rect) {
        if let Some((_, tap)) = self.controls.pop() {
            self.control(rect, tap);
        }
    }

    pub(super) fn end_frame(&mut self) {
        let lost = !self.controls.iter().any(|(_, tap)| Some(tap) == self.focus.as_ref());
        if self.keys && lost {
            self.focus = self.first_control();
        }
    }

    /// Whether the arrow keys are on this.
    pub(super) fn focused(&self, tap: &TsTap) -> bool {
        self.keys && self.focus.as_ref() == Some(tap)
    }

    /// The first tile, or failing that whatever there is.
    fn first_control(&self) -> Option<TsTap> {
        let tile = |t: &&(Rect, TsTap)| {
            matches!(t.1, TsTap::Open(_) | TsTap::Pick(_) | TsTap::Show(_) | TsTap::Filter(_))
        };
        self.controls.iter().find(tile).or(self.controls.first()).map(|(_, tap)| tap.clone())
    }

    /// A finger was used, so stop showing where the arrow keys are.
    pub fn touched(&mut self) {
        self.keys = false;
        self.focus = None;
    }

    pub fn move_focus(&mut self, dir: Dir) {
        self.keys = true;
        let Some(from) = self.controls.iter().find(|(_, t)| Some(t) == self.focus.as_ref()).map(|(r, _)| *r) else {
            self.focus = self.first_control();
            return;
        };
        match nearest(&self.controls, from, dir) {
            Some(tap) => self.focus = Some(tap),
            None if dir == Dir::Right => self.flip(true),
            None => {}
        }
    }

    pub fn focus(&self) -> Option<TsTap> {
        self.focus.clone()
    }

    #[cfg(test)]
    pub(super) fn controls(&self) -> &[(Rect, TsTap)] {
        &self.controls
    }
}

/// The closest control in a direction, preferring ones straight ahead.
fn nearest(controls: &[(Rect, TsTap)], from: Rect, dir: Dir) -> Option<TsTap> {
    // Cells are about twice as tall as they are wide
    let span = |r: &Rect, across: bool| {
        if across { (r.x as i32, r.right() as i32) } else { (r.y as i32 * 2, r.bottom() as i32 * 2) }
    };
    let across = matches!(dir, Dir::Left | Dir::Right);
    let back = matches!(dir, Dir::Left | Dir::Up);
    let (start, end) = span(&from, across);
    let (side_a, side_b) = span(&from, !across);
    controls
        .iter()
        .filter_map(|(rect, tap)| {
            let (a, b) = span(rect, across);
            let ahead = if back { start - b } else { a - end };
            if ahead < 0 {
                return None;
            }
            let (c, d) = span(rect, !across);
            let aside = (c - side_b).max(side_a - d).max(0);
            let off_centre = ((c + d) - (side_a + side_b)).abs() / 2;
            // Side by side counts as aside too, or Down would slip diagonally
            let missed = if c >= side_b || d <= side_a { 20 } else { 0 };
            Some((ahead + aside * 3 + missed + off_centre / 4, tap))
        })
        .min_by_key(|(score, _)| *score)
        .map(|(_, tap)| tap.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_swipe_turns_one_page() {
        let mut swipe = Swipe::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        assert_eq!(swipe.feed(2, at(0)), None);
        assert_eq!(swipe.feed(2, at(50)), Some(true));
        assert_eq!(swipe.feed(9, at(100)), None, "the rest of the same swipe");
        assert_eq!(swipe.feed(-3, at(900)), Some(false), "a new swipe");
        assert_eq!(swipe.feed(-1, at(2000)), None, "a nudge");
    }

    #[test]
    fn pages_stop_at_both_ends_and_survive_tiles_going_away() {
        let mut ts = TouchscreenState::default();
        assert_eq!(ts.paginate(25, 10), (0, 3));
        ts.flip(false);
        for _ in 0..5 {
            ts.flip(true);
        }
        assert_eq!(ts.paginate(25, 10), (2, 3));
        assert_eq!(ts.paginate(8, 10), (0, 1));
        assert_eq!(ts.paginate(0, 10), (0, 1));
    }

    #[test]
    fn back_closes_one_layer_at_a_time() {
        let mut ts = TouchscreenState {
            filter: Filter::Category("Games".into()),
            editing: true,
            picked: Some("app:x".into()),
            ..Default::default()
        };
        assert!(ts.close_layer() && ts.picked.is_none() && ts.editing);
        assert!(ts.close_layer() && !ts.editing);
        assert!(ts.close_layer() && ts.filter == Filter::All);
        assert!(!ts.close_layer());
    }

    #[test]
    fn arrow_keys_go_straight_across_a_grid_and_reach_the_side() {
        let open = |name: &str| TsTap::Open(name.into());
        let controls = vec![
            (Rect::new(0, 0, 14, 7), TsTap::Screen(Screen::Apps)),
            (Rect::new(0, 7, 14, 7), TsTap::Screen(Screen::Running)),
            (Rect::new(15, 0, 16, 7), open("a")),
            (Rect::new(32, 0, 16, 7), open("b")),
            (Rect::new(15, 7, 16, 7), open("c")),
            (Rect::new(32, 7, 16, 7), open("d")),
        ];
        let go = |i: usize, dir| nearest(&controls, controls[i].0, dir);
        assert_eq!(go(2, Dir::Right), Some(open("b")));
        assert_eq!(go(3, Dir::Down), Some(open("d")));
        assert_eq!(go(5, Dir::Left), Some(open("c")));
        assert_eq!(go(4, Dir::Left), Some(TsTap::Screen(Screen::Running)));
        assert_eq!(go(3, Dir::Right), None);
        assert_eq!(go(2, Dir::Up), None);
    }
}
