//! The welcome shown on the very first boot and the guided tour it offers, which is also in
//! Settings › About tuiOS.
//!
//! The user tries each step on the real interface. A step is finished when tuiOS reaches
//! the state it asks for, however the user got there, so every key binding and tap works
//! without being listed here. [`steps`] holds the script and [`card`] draws it.

mod card;
mod steps;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{json, Value};

use crate::app_store::state::AppStoreFocus;
use crate::settings::persistence;
use crate::utilities::logging;

use super::app::apply_session_events;
use super::input_handler::map_key;
use super::models::{Action, FocusTarget, TuiosState};
use super::sessions::{InternalApp, SessionId};
use super::touch_input::Ctx;

pub(super) use card::render;
use steps::Step;

const NOTE_TIME: Duration = Duration::from_secs(4);
const OFF_TRACK: &str = "Let's finish this step first.";
const NO_INSTALLS: &str = "The buttons here are off during the tutorial.";

// ── First boot ───────────────────────────────────────────────────────────────

/// Kept apart from settings.json so that backups, Restore Defaults and saving the
/// defaults can neither bring the tutorial back nor hide it from someone new.
const FILE: &str = "tutorial.json";

fn config_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_default().join("config")
}

/// On a brand new install, remember that the tutorial is still to be shown. It stays that
/// way until it is finished or skipped, however often tuiOS closes before then. Call this
/// before anything loads the settings.
pub fn note_first_boot() {
    if persistence::is_new_install() {
        save_seen(&config_dir(), false);
    }
}

fn save_seen(dir: &Path, seen: bool) {
    let _ = fs::create_dir_all(dir);
    if let Err(e) = fs::write(dir.join(FILE), format!("{:#}\n", json!({ "seen": seen }))) {
        logging::warn(&format!("Tutorial: could not write {}: {}", FILE, e));
    }
}

/// Installs from before the tutorial existed have no file, and are not shown it.
fn is_due(dir: &Path) -> bool {
    fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|v| v.get("seen")?.as_bool())
        == Some(false)
}

fn mark_seen(dir: &Path) {
    if is_due(dir) {
        save_seen(dir, true);
    }
}

/// The tutorial, if it has not been seen on this new install yet.
pub fn on_boot() -> Option<Tutorial> {
    is_due(&config_dir()).then(Tutorial::new)
}

// ── State ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    Next,
    End,
}

#[derive(Debug, Clone)]
pub struct Tutorial {
    at: usize,
    /// Explain taps instead of keys. Settled by how the user answers the welcome card, as
    /// touch is on for every Raspberry Pi whether or not it has a touchscreen.
    touch: bool,
    /// "Keep going / skip / end" is open.
    options: bool,
    /// The highlighted button on a card.
    cursor: usize,
    /// Set by a key or a tap, for the next `tick` to carry out.
    request: Option<Request>,
    note: Option<(&'static str, Instant)>,
    /// The app being used as the example, and its name.
    app: Option<SessionId>,
    app_label: String,
    /// It is not one of tuiOS's own, so it is sent most keys itself.
    app_installed: bool,
    /// Started by the tutorial itself after a skipped step, so closed again at the end.
    started_app: Option<SessionId>,
    /// Something more important is on screen, such as a ringing alarm.
    paused: bool,
    started: Instant,
}

impl Tutorial {
    pub fn new() -> Self {
        Self {
            at: 0,
            touch: false,
            options: false,
            cursor: 0,
            request: None,
            note: None,
            app: None,
            app_label: String::new(),
            app_installed: false,
            started_app: None,
            paused: false,
            started: Instant::now(),
        }
    }

    /// The tour on its own, for someone who has just asked for it.
    pub fn without_welcome(touch: bool) -> Self {
        Self { touch, request: Some(Request::Next), ..Self::new() }
    }

    fn script(&self) -> &'static [Step] {
        steps::script(self.touch)
    }

    fn step(&self) -> Step {
        self.script()[self.at.min(self.script().len() - 1)]
    }

    /// A card that takes every key, rather than a hint beside the interface.
    fn is_modal(&self) -> bool {
        self.options || matches!(self.step(), Step::Welcome | Step::Finish)
    }

    fn buttons(&self) -> &'static [&'static str] {
        if self.options {
            return &["Keep Going", "Skip Step", "End Tutorial"];
        }
        match self.step() {
            Step::Welcome => &["Yes", "No Thanks"],
            Step::Finish => &["Finish"],
            step if self.touch && step.is_reading() => &["Options", "Next"],
            _ if self.touch => &["Options"],
            _ => &[],
        }
    }

    fn choose(&mut self, button: usize) {
        match (self.options, self.step(), button) {
            (true, _, 0) => self.options = false,
            (true, _, 1) => self.request = Some(Request::Next),
            (true, _, _) => self.request = Some(Request::End),
            (_, Step::Welcome, 0) => self.request = Some(Request::Next),
            (_, Step::Welcome | Step::Finish, _) => self.request = Some(Request::End),
            (_, _, 0) => self.open_options(),
            _ => self.request = Some(Request::Next),
        }
    }

    fn open_options(&mut self) {
        self.options = true;
        self.cursor = 0;
    }

    fn card_key(&mut self, key: KeyEvent) {
        let count = self.buttons().len();
        let action = match key.code {
            KeyCode::Char('8' | '4') | KeyCode::BackTab => Some(Action::Left),
            KeyCode::Char('2' | '6') | KeyCode::Tab => Some(Action::Right),
            KeyCode::Char('9') => Some(Action::Enter),
            KeyCode::Char('7') => Some(Action::Back),
            _ => map_key(key),
        };
        match action {
            Some(Action::Left | Action::Up) => self.cursor = (self.cursor + count - 1) % count,
            Some(Action::Right | Action::Down) => self.cursor = (self.cursor + 1) % count,
            Some(Action::Enter) => {
                if self.step() == Step::Welcome {
                    self.touch = false;
                }
                self.choose(self.cursor);
            }
            Some(Action::Quit | Action::Back) if self.options => self.options = false,
            // Only points at No Thanks: the key may have been meant for the boot animation
            Some(Action::Quit) if self.step() == Step::Welcome => self.cursor = count - 1,
            Some(Action::Quit) => self.choose(0),
            _ => {}
        }
    }

    pub fn tapped(&mut self, button: usize) {
        if self.step() == Step::Welcome {
            self.touch = true;
        }
        self.choose(button);
    }

    fn say(&mut self, note: &'static str) {
        self.note = Some((note, Instant::now()));
    }

    fn note(&self) -> Option<&'static str> {
        self.note.filter(|(_, at)| at.elapsed() < NOTE_TIME).map(|(text, _)| text)
    }

    fn next(&mut self, c: &mut Ctx) {
        self.at = (self.at + 1).min(self.script().len() - 1);
        self.options = false;
        self.cursor = 0;
        self.note = None;
        self.step().begin(self, c);
    }

    /// Returns false once the tutorial is over.
    fn advance(&mut self, c: &mut Ctx) -> bool {
        let was_paused = std::mem::replace(&mut self.paused, is_interrupted(c));
        if self.paused {
            return true;
        }
        match self.request.take() {
            Some(Request::Next) => {
                self.next(c);
                return true;
            }
            Some(Request::End) => {
                self.end(c);
                return false;
            }
            None => {}
        }
        if self.is_modal() {
            return true;
        }
        self.follow_app(c);
        let step = self.step();
        if step.is_done(self, c) {
            self.next(c);
        } else if !step.is_on_track(self, c) {
            step.begin(self, c);
            if !was_paused {
                self.say(OFF_TRACK);
            }
        }
        true
    }

    /// The example is whichever app the user last had on screen.
    fn follow_app(&mut self, c: &Ctx) {
        if c.state.active_app.is_none() || c.state.active_page.is_some() {
            return;
        }
        if let Some(s) = c.sessions.foreground.and_then(|id| c.sessions.get(id)) {
            self.app = Some(s.id);
            self.app_label = s.label.clone();
            self.app_installed = s.is_pty();
        }
    }

    fn end(&mut self, c: &mut Ctx) {
        let finished = self.step() == Step::Finish;
        if let Some(id) = self.started_app.filter(|id| steps::is_running(*id, c.sessions)) {
            let events = c.sessions.close(id);
            apply_session_events(c.state, c.sessions, events);
        }
        steps::go_home(c);
        c.state.focus = FocusTarget::Navbar;
        c.state.nav_cursor = 0;
        mark_seen(&config_dir());
        logging::info(if finished { "Tutorial finished" } else { "Tutorial skipped" });
        if !finished {
            let msg = "You can find the tutorial in Settings › About tuiOS.";
            c.state.popup = Some((msg.to_string(), Instant::now()));
        }
    }
}

/// Dialogs and ringing alarms come first; the tutorial hides until they are dealt with.
fn is_interrupted(c: &mut Ctx) -> bool {
    c.state.touch.confirm.is_some()
        || c.state.exit_confirm.is_some()
        || c.state.run_source_dialog.is_some()
        || matches!(c.sessions.foreground_internal_mut(), Some(InternalApp::Clock(clock)) if clock.is_ringing())
}

// ── Hooks for the main loop ──────────────────────────────────────────────────

/// Move the tutorial on. Call once per frame, before drawing. Returns true when a page has
/// to be opened before there is anything worth drawing.
pub(super) fn tick(c: &mut Ctx) -> bool {
    let Some(mut tutorial) = c.state.tutorial.take() else { return false };
    if tutorial.advance(c) {
        c.state.tutorial = Some(tutorial);
    }
    c.state.pending_nav_action.is_some()
}

/// First look at a key. True when it was meant for the tutorial. `typed` is false for keys
/// that stand for a tap: the touch bar's Back sends Esc to some apps.
pub(super) fn handle_key(key: KeyEvent, typed: bool, state: &mut TuiosState) -> bool {
    let presses_button = presses_store_button(key, state);
    let Some(tutorial) = state.tutorial.as_mut().filter(|t| !t.paused) else { return false };
    if tutorial.is_modal() {
        tutorial.card_key(key);
    } else if typed && key.code == KeyCode::Esc {
        tutorial.open_options();
    } else if presses_button {
        tutorial.say(NO_INSTALLS);
    } else {
        return false;
    }
    true
}

/// Enter on one of these App Store buttons would really install, uninstall or retry.
fn presses_store_button(key: KeyEvent, state: &TuiosState) -> bool {
    let store = &state.app_store;
    state.focus == FocusTarget::Main
        && state.active_page.as_deref() == Some("appstore")
        && state.switcher.is_none()
        && matches!(store.focus, AppStoreFocus::RightPane | AppStoreFocus::Terminal | AppStoreFocus::Queue)
        && !store.on_details_toggle()
        && (map_key(key) == Some(Action::Enter) || key.code == KeyCode::Char('9'))
}
