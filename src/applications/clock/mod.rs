//! Clock — a world clock, alarms, stopwatch, timers and a Pomodoro focus timer.
//!
//! Tabs: Clock (four faces plus sun, moon and calendar cards), World (day/night
//! map, city list and meeting planner), Alarms, Stopwatch, Timers, Focus and
//! Settings. Everything is saved to config/clock.json as it changes.
//!
//! Alarms and timers keep working in the background: the shell calls [`ClockApp::tick`]
//! every frame for a running Clock, and a [`Watcher`] starts Clock when something is
//! due while it is closed.

pub mod alarm;
pub mod astro;
pub mod bigfont;
pub mod cities;
pub mod faces;
pub mod model;
mod overlays;
mod tab_alarms;
mod tab_clock;
mod tab_focus;
mod tab_settings;
mod tab_stopwatch;
mod tab_timers;
mod tab_world;
pub mod timing;
pub mod widgets;

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Local, TimeZone, Timelike};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::utilities::onscreen_keyboard::OnScreenKeyboard;
use model::{now_ms, ClockData, Store, GRACE_MS};
use timing::{Phase, TimerState};
use widgets::{Palette, DIM};

const STATUS_TTL: Duration = Duration::from_secs(3);
const BELL_EVERY: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockKeyResult {
    /// The key was consumed by the app.
    Handled,
    /// The app does not use this key; the shell may handle it.
    Ignored,
    /// The user asked to close the app.
    Close,
}

/// Something the shell should tell the user about (e.g. as a toast).
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    /// True when something is ringing right now and Clock wants to be seen.
    pub attention: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Clock,
    World,
    Alarms,
    Stopwatch,
    Timers,
    Focus,
    Settings,
}

pub const TABS: [Tab; 7] = [Tab::Clock, Tab::World, Tab::Alarms, Tab::Stopwatch, Tab::Timers, Tab::Focus, Tab::Settings];

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Tab::Clock => "Clock",
            Tab::World => "World",
            Tab::Alarms => "Alarms",
            Tab::Stopwatch => "Stopwatch",
            Tab::Timers => "Timers",
            Tab::Focus => "Focus",
            Tab::Settings => "Settings",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Tab::Clock => "◷",
            Tab::World => "◍",
            Tab::Alarms => "♪",
            Tab::Stopwatch => "◔",
            Tab::Timers => "◒",
            Tab::Focus => "●",
            Tab::Settings => "≡",
        }
    }

    fn index(self) -> usize {
        TABS.iter().position(|t| *t == self).unwrap_or(0)
    }
}

/// Navigation intent shared by arrows, WASD and numpad keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Nav {
    Up,
    Down,
    Left,
    Right,
    Select,
    Back,
}

pub(crate) fn nav_of(key: &KeyEvent) -> Option<Nav> {
    if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
        return None;
    }
    Some(match key.code {
        KeyCode::Up | KeyCode::Char('w') | KeyCode::Char('8') => Nav::Up,
        KeyCode::Down | KeyCode::Char('s') | KeyCode::Char('2') => Nav::Down,
        KeyCode::Left | KeyCode::Char('a') | KeyCode::Char('4') => Nav::Left,
        KeyCode::Right | KeyCode::Char('d') | KeyCode::Char('6') => Nav::Right,
        KeyCode::Enter | KeyCode::Char('e') | KeyCode::Char('9') => Nav::Select,
        KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Char('7') => Nav::Back,
        _ => return None,
    })
}

// ── Ringing ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RingKind {
    Alarm(u64),
    Timer(u64),
    Focus,
}

/// A multiple-choice sum that must be solved to stop a "math puzzle" alarm.
pub(crate) struct Math {
    pub question: String,
    pub options: [i64; 4],
    pub answer: usize,
    pub cursor: usize,
}

impl Math {
    fn new(seed: &mut u64) -> Self {
        let mut rnd = |n: u64| {
            *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (*seed >> 33) % n
        };
        let (a, b, c) = (3 + rnd(7) as i64, 4 + rnd(9) as i64, 11 + rnd(49) as i64);
        let value = a * b + c;
        let mut options = [value; 4];
        let mut deltas = vec![-10i64, -2, -1, 1, 2, 10, a, -a, b, -b];
        deltas.retain(|d| *d != 0);
        for slot in options.iter_mut().skip(1) {
            let idx = rnd(deltas.len() as u64) as usize;
            let delta = deltas.remove(idx);
            deltas.retain(|d| *d != delta);
            *slot = value + delta;
        }
        let answer = rnd(4) as usize;
        options.swap(0, answer);
        Self { question: format!("{} × {} + {} = ?", a, b, c), options, answer, cursor: 0 }
    }
}

pub(crate) struct Ring {
    pub kind: RingKind,
    pub title: String,
    pub detail: String,
    /// Epoch ms when it started ringing.
    pub started: i64,
    pub cursor: usize,
    pub math: Option<Math>,
    pub wrong: u32,
}

impl Ring {
    fn new(kind: RingKind, title: impl Into<String>, detail: impl Into<String>, now: i64) -> Self {
        Self { kind, title: title.into(), detail: detail.into(), started: now, cursor: 0, math: None, wrong: 0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RingBtn {
    Snooze,
    Stop,
    AddMinute,
    Restart,
    EndLoop,
    StartNext,
    Later,
}

/// The "make it stop" button among `buttons`.
fn stop_button(buttons: &[RingBtn]) -> RingBtn {
    buttons.iter().copied().find(|b| matches!(b, RingBtn::Stop | RingBtn::Later)).unwrap_or(buttons[0])
}

// ── Overlays and actions ─────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Act {
    // Clock
    NextFace,
    NextDigits,
    NextTheme,
    Toggle24h,
    ToggleSeconds,
    NextCard,
    // World
    AddCity,
    SetHome(String),
    MoveCity(usize, i32),
    RemoveCity(usize),
    Planner,
    // Alarms
    NewAlarm,
    EditAlarm(u64),
    ToggleAlarm(u64),
    SkipAlarm(u64),
    DuplicateAlarm(u64),
    DeleteAlarm(u64),
    // Stopwatch
    StopwatchToggle,
    StopwatchLap,
    StopwatchReset,
    ExportLaps,
    // Timers
    NewTimer,
    TimerToggle(u64),
    TimerReset(u64),
    TimerAdd(u64, i64),
    EditTimer(u64),
    DuplicateTimer(u64),
    DeleteTimer(u64),
    // Focus
    FocusToggle,
    FocusSkip,
    FocusReset,
    FocusTask,
    // Anywhere
    Help,
}

pub(crate) enum Pick {
    AddCity,
    Home,
}

pub(crate) enum InputPurpose {
    FocusTask,
}

pub(crate) enum ConfirmPurpose {
    DeleteAlarm(u64),
    DeleteTimer(u64),
    ResetStats,
}

pub(crate) enum Overlay {
    None,
    Menu { title: String, items: Vec<(Act, String)>, cursor: usize },
    AlarmEditor(overlays::AlarmEditor),
    TimerEditor(overlays::TimerEditor),
    Picker { purpose: Pick, query: String, cursor: usize },
    Input { purpose: InputPurpose, text: String },
    Confirm { purpose: ConfirmPurpose, message: String, yes: bool },
    Help,
}

// ── The app ──────────────────────────────────────────────────────────────────

pub struct ClockApp {
    store: Store,
    tab: Tab,
    overlay: Overlay,
    status: Option<(String, Instant)>,
    rings: Vec<Ring>,
    last_bell: Option<Instant>,
    last_reload: Instant,
    pub osk: OnScreenKeyboard,
    osk_enabled: bool,
    alarm_cursor: usize,
    timer_cursor: usize,
    world_cursor: usize,
    /// Some(hours from now) while the meeting planner is open.
    planner: Option<i32>,
    lap_scroll: usize,
    settings_cursor: usize,
    settings_editing: bool,
    info_page: usize,
    rng: u64,
    /// Fixed "now" for tests.
    fake_now: Option<i64>,
}

impl Default for ClockApp {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockApp {
    pub fn new() -> Self {
        Self::with_store(Store::load())
    }

    fn with_store(store: Store) -> Self {
        Self {
            store,
            tab: Tab::Clock,
            overlay: Overlay::None,
            status: None,
            rings: Vec::new(),
            last_bell: None,
            last_reload: Instant::now(),
            osk: OnScreenKeyboard::new(),
            osk_enabled: false,
            alarm_cursor: 0,
            timer_cursor: 0,
            world_cursor: 0,
            planner: None,
            lap_scroll: 0,
            settings_cursor: 0,
            settings_editing: false,
            info_page: 0,
            rng: now_ms() as u64 | 1,
            fake_now: None,
        }
    }

    pub fn start(&mut self) {
        let settings = crate::settings::persistence::load();
        self.osk_enabled =
            crate::settings::persistence::get_bool(&settings, "utilities.onscreen_keyboard_enabled", false);
        if let Some(err) = self.store.load_error.take() {
            self.set_status(err);
        }
        // Alarms from an older or hand-edited file may not have a schedule yet
        let now_s = self.now_ms().div_euclid(1000);
        let mut changed = false;
        for a in &mut self.store.data.alarms {
            if a.enabled && a.next_ring.is_none() && a.snoozed_until.is_none() {
                a.arm(now_s);
                changed = true;
            }
        }
        if changed {
            self.save();
        }
    }

    pub fn stop(&mut self) {
        self.osk.hide();
    }

    /// True while the app is consuming free text, so letters/Enter must not be
    /// treated as shell navigation shortcuts.
    pub fn captures_text(&self) -> bool {
        self.osk.visible
            || matches!(self.overlay, Overlay::Input { .. } | Overlay::Picker { .. })
            || matches!(&self.overlay, Overlay::AlarmEditor(ed) if ed.editing_label)
            || matches!(&self.overlay, Overlay::TimerEditor(ed) if ed.editing_label)
    }

    /// Whether something is ringing right now.
    pub fn is_ringing(&self) -> bool {
        !self.rings.is_empty()
    }

    pub(crate) fn now_ms(&self) -> i64 {
        self.fake_now.unwrap_or_else(now_ms)
    }

    pub(crate) fn now_local(&self) -> DateTime<Local> {
        Local.timestamp_millis_opt(self.now_ms()).single().unwrap_or_else(Local::now)
    }

    pub(crate) fn palette(&self) -> Palette {
        Palette::new(self.store.data.settings.theme, self.now_ms())
    }

    pub(crate) fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    pub(crate) fn save(&mut self) {
        if let Err(e) = self.store.save() {
            self.set_status(format!("Could not save clock.json: {}", e));
        }
    }

    pub(crate) fn home_city(&self) -> &'static cities::City {
        self.store.data.settings.home_city.as_deref().and_then(cities::find).unwrap_or_else(cities::local_city)
    }

    pub(crate) fn fmt_local(&self, unix_secs: i64) -> String {
        match Local.timestamp_opt(unix_secs, 0).single() {
            Some(t) => widgets::fmt_time(&t, self.store.data.settings.use_24h),
            None => "--:--".into(),
        }
    }

    fn today_key(&self) -> String {
        self.now_local().format("%Y-%m-%d").to_string()
    }

    fn reload_if_changed(&mut self) {
        if self.last_reload.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_reload = Instant::now();
        if self.store.reload_if_changed() {
            self.clamp_cursors();
        }
    }

    fn clamp_cursors(&mut self) {
        let d = &self.store.data;
        self.alarm_cursor = self.alarm_cursor.min(d.alarms.len());
        self.timer_cursor = self.timer_cursor.min(d.timers.len());
        self.world_cursor = self.world_cursor.min(d.cities.len());
    }

    // ── Background work ──────────────────────────────────────────────────────

    /// Ring anything that has come due. Called by the shell every frame, whether
    /// or not Clock is on screen. Returns what the user should be told about.
    pub fn tick(&mut self) -> Vec<Notice> {
        self.reload_if_changed();
        let now = self.now_ms();
        let now_s = now.div_euclid(1000);
        let mut notices = Vec::new();
        let mut rings = Vec::new();
        let mut changed = false;

        let alarms_due: Vec<usize> = (0..self.store.data.alarms.len())
            .filter(|&i| self.store.data.alarms[i].effective_ring().is_some_and(|at| at <= now_s))
            .collect();
        for i in alarms_due {
            let at = self.store.data.alarms[i].effective_ring().unwrap_or(now_s);
            let when = self.fmt_local(at);
            let a = &mut self.store.data.alarms[i];
            if now - at * 1000 <= GRACE_MS {
                rings.push(Ring::new(RingKind::Alarm(a.id), a.title(), format!("{} · {}", when, a.repeat_label()), now));
                notices.push(Notice { text: format!("♪ {} — {}", a.title(), when), attention: true });
            } else {
                notices.push(Notice { text: format!("Missed alarm: {} ({})", a.title(), when), attention: false });
            }
            a.fired(now_s);
            changed = true;
        }

        for t in &mut self.store.data.timers {
            let Some(end) = t.state.ends_at() else { continue };
            if end > now {
                continue;
            }
            let title = t.title();
            if now - end <= GRACE_MS {
                let detail = format!("{} is up", widgets::fmt_duration_words(t.total()));
                rings.push(Ring::new(RingKind::Timer(t.id), title.clone(), detail, now));
                notices.push(Notice { text: format!("◒ Time's up: {}", title), attention: true });
            } else {
                notices.push(Notice { text: format!("Timer finished while you were away: {}", title), attention: false });
            }
            t.finish(now);
            changed = true;
        }

        if let TimerState::Running { ends_at } = self.store.data.focus.state {
            if ends_at <= now {
                let today = self.today_key();
                let focus = &mut self.store.data.focus;
                let finished = focus.phase;
                focus.advance(now, true, &today);
                let next = focus.phase.label().to_lowercase();
                if now - ends_at <= GRACE_MS {
                    let (title, detail) = match finished {
                        Phase::Focus => ("Focus session complete".to_string(), format!("Nice work! Time for a {}.", next)),
                        _ => ("Break's over".to_string(), "Ready for another focus session?".to_string()),
                    };
                    notices.push(Notice { text: format!("● {}", title), attention: true });
                    rings.push(Ring::new(RingKind::Focus, title, detail, now));
                }
                changed = true;
            }
        }

        for ring in rings {
            self.rings.retain(|r| r.kind != ring.kind);
            self.rings.push(ring);
        }
        let limit = self.store.data.settings.ring_minutes.max(1) as i64 * 60_000;
        let before = self.rings.len();
        self.rings.retain(|r| now - r.started < limit);
        if self.rings.len() < before {
            self.set_status("Stopped ringing automatically");
        }
        if changed {
            self.save();
        }
        if !self.rings.is_empty()
            && self.store.data.settings.bell
            && self.last_bell.is_none_or(|t| t.elapsed() >= BELL_EVERY)
        {
            self.last_bell = Some(Instant::now());
            bell();
        }
        notices
    }

    pub(crate) fn ring_buttons(&self, ring: &Ring) -> Vec<RingBtn> {
        let d = &self.store.data;
        match ring.kind {
            RingKind::Alarm(_) => vec![RingBtn::Snooze, RingBtn::Stop],
            RingKind::Timer(id) if d.timers.iter().any(|t| t.id == id && t.repeat && t.state.is_running()) => {
                vec![RingBtn::Stop, RingBtn::EndLoop]
            }
            RingKind::Timer(_) => vec![RingBtn::Stop, RingBtn::AddMinute, RingBtn::Restart],
            RingKind::Focus if d.focus.state.is_running() => vec![RingBtn::Stop],
            RingKind::Focus => vec![RingBtn::StartNext, RingBtn::Later],
        }
    }

    pub(crate) fn ring_button_label(&self, ring: &Ring, btn: RingBtn) -> String {
        match btn {
            RingBtn::Snooze => {
                let mins = match ring.kind {
                    RingKind::Alarm(id) => self.store.data.alarms.iter().find(|a| a.id == id).map(|a| a.snooze_minutes),
                    _ => None,
                };
                format!("Snooze {} min", mins.unwrap_or(9))
            }
            RingBtn::Stop if ring.kind == RingKind::Focus => "OK".into(),
            RingBtn::Stop => "Stop".into(),
            RingBtn::AddMinute => "+1 min".into(),
            RingBtn::Restart => "Restart".into(),
            RingBtn::EndLoop => "End loop".into(),
            RingBtn::StartNext => format!("Start {}", self.store.data.focus.phase.label().to_lowercase()),
            RingBtn::Later => "Later".into(),
        }
    }

    fn press_ring_button(&mut self, btn: RingBtn) {
        let Some(ring) = self.rings.first() else { return };
        let kind = ring.kind;
        let now = self.now_ms();
        let math_needed = matches!(kind, RingKind::Alarm(id)
            if self.store.data.alarms.iter().any(|a| a.id == id && a.challenge == alarm::Challenge::Math));
        match (btn, kind) {
            (RingBtn::Stop, RingKind::Alarm(_)) if math_needed => {
                let math = Math::new(&mut self.rng);
                self.rings[0].math = Some(math);
                return;
            }
            (RingBtn::Snooze, RingKind::Alarm(id)) => {
                let mut until = None;
                if let Some(a) = self.store.data.alarms.iter_mut().find(|a| a.id == id) {
                    a.snooze(now.div_euclid(1000));
                    until = a.snoozed_until;
                }
                if let Some(until) = until {
                    let msg = format!("Snoozed — rings again at {}", self.fmt_local(until));
                    self.set_status(msg);
                }
                self.save();
            }
            (RingBtn::Stop, RingKind::Timer(id)) => {
                if let Some(t) = self.store.data.timers.iter_mut().find(|t| t.id == id) {
                    if !t.repeat {
                        t.reset();
                    }
                }
                self.save();
            }
            (RingBtn::AddMinute, RingKind::Timer(id)) => {
                if let Some(t) = self.store.data.timers.iter_mut().find(|t| t.id == id) {
                    t.add(60_000, now);
                }
                self.save();
            }
            (RingBtn::Restart, RingKind::Timer(id)) => {
                if let Some(t) = self.store.data.timers.iter_mut().find(|t| t.id == id) {
                    t.reset();
                    t.start(now);
                }
                self.save();
            }
            (RingBtn::EndLoop, RingKind::Timer(id)) => {
                if let Some(t) = self.store.data.timers.iter_mut().find(|t| t.id == id) {
                    t.reset();
                }
                self.save();
            }
            (RingBtn::StartNext, RingKind::Focus) => {
                self.store.data.focus.toggle(now);
                self.save();
            }
            _ => {}
        }
        self.rings.remove(0);
    }

    fn handle_ring_key(&mut self, key: KeyEvent) -> ClockKeyResult {
        let buttons = self.ring_buttons(&self.rings[0]);
        let is_alarm = matches!(self.rings[0].kind, RingKind::Alarm(_));
        let nav = nav_of(&key);
        if let Some(math) = self.rings[0].math.as_mut() {
            match nav {
                Some(Nav::Left) | Some(Nav::Up) => math.cursor = (math.cursor + 3) % 4,
                Some(Nav::Right) | Some(Nav::Down) => math.cursor = (math.cursor + 1) % 4,
                Some(Nav::Select) => {
                    if math.cursor == math.answer {
                        self.rings.remove(0);
                        self.set_status("Correct — alarm stopped. Good morning!");
                    } else {
                        let fresh = Math::new(&mut self.rng);
                        self.rings[0].math = Some(fresh);
                        self.rings[0].wrong += 1;
                    }
                }
                Some(Nav::Back) => self.rings[0].math = None,
                None => {}
            }
            return ClockKeyResult::Handled;
        }
        let cursor = self.rings[0].cursor.min(buttons.len() - 1);
        match (key.code, nav) {
            (KeyCode::Char('z'), _) if is_alarm => self.press_ring_button(RingBtn::Snooze),
            (KeyCode::Char('x'), _) => self.press_ring_button(stop_button(&buttons)),
            (_, Some(Nav::Left)) | (_, Some(Nav::Up)) => {
                self.rings[0].cursor = (cursor + buttons.len() - 1) % buttons.len();
            }
            (_, Some(Nav::Right)) | (_, Some(Nav::Down)) => self.rings[0].cursor = (cursor + 1) % buttons.len(),
            (KeyCode::Char(' '), _) | (_, Some(Nav::Select)) => self.press_ring_button(buttons[cursor]),
            (_, Some(Nav::Back)) => self.press_ring_button(if is_alarm { RingBtn::Snooze } else { stop_button(&buttons) }),
            _ => {}
        }
        ClockKeyResult::Handled
    }

    // ── Keys ─────────────────────────────────────────────────────────────────

    /// Entry point for keys forwarded as abstract names by the shell
    /// (numpad / mapped navigation fallback).
    pub fn handle_key(&mut self, code: &str) -> ClockKeyResult {
        let key = match code {
            "Up" => KeyCode::Up,
            "Down" => KeyCode::Down,
            "Left" => KeyCode::Left,
            "Right" => KeyCode::Right,
            "Enter" => KeyCode::Enter,
            "q" => KeyCode::Char('q'),
            _ => return ClockKeyResult::Ignored,
        };
        self.handle_key_event(KeyEvent::new(key, KeyModifiers::NONE))
    }

    pub fn handle_key_event(&mut self, key: KeyEvent) -> ClockKeyResult {
        if !self.rings.is_empty() {
            return self.handle_ring_key(key);
        }
        match std::mem::replace(&mut self.overlay, Overlay::None) {
            Overlay::None => {}
            Overlay::Help => return ClockKeyResult::Handled,
            Overlay::Menu { title, items, cursor } => return self.handle_menu_key(key, title, items, cursor),
            Overlay::AlarmEditor(ed) => return self.handle_alarm_editor_key(key, ed),
            Overlay::TimerEditor(ed) => return self.handle_timer_editor_key(key, ed),
            Overlay::Picker { purpose, query, cursor } => return self.handle_picker_key(key, purpose, query, cursor),
            Overlay::Input { purpose, text } => return self.handle_input_key(key, purpose, text),
            Overlay::Confirm { purpose, message, yes } => return self.handle_confirm_key(key, purpose, message, yes),
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return ClockKeyResult::Ignored;
        }
        match key.code {
            KeyCode::Char('?') => {
                self.overlay = Overlay::Help;
                return ClockKeyResult::Handled;
            }
            KeyCode::Char('[') => {
                self.switch_tab(-1);
                return ClockKeyResult::Handled;
            }
            KeyCode::Char(']') => {
                self.switch_tab(1);
                return ClockKeyResult::Handled;
            }
            _ => {}
        }
        let res = match self.tab {
            Tab::Clock => self.clock_key(key),
            Tab::World => self.world_key(key),
            Tab::Alarms => self.alarms_key(key),
            Tab::Stopwatch => self.stopwatch_key(key),
            Tab::Timers => self.timers_key(key),
            Tab::Focus => self.focus_key(key),
            Tab::Settings => self.settings_key(key),
        };
        if res != ClockKeyResult::Ignored {
            return res;
        }
        match nav_of(&key) {
            Some(Nav::Left) => self.switch_tab(-1),
            Some(Nav::Right) => self.switch_tab(1),
            Some(Nav::Back) => return ClockKeyResult::Close,
            _ => return ClockKeyResult::Ignored,
        }
        ClockKeyResult::Handled
    }

    fn switch_tab(&mut self, delta: i32) {
        let i = (self.tab.index() as i32 + delta).rem_euclid(TABS.len() as i32);
        self.tab = TABS[i as usize];
        self.planner = None;
        self.settings_editing = false;
    }

    pub(crate) fn open_menu(&mut self, title: impl Into<String>, items: Vec<(Act, String)>) {
        self.overlay = Overlay::Menu { title: title.into(), items, cursor: 0 };
    }

    /// Carry out a menu choice or shortcut.
    pub(crate) fn run(&mut self, act: Act) {
        let now = self.now_ms();
        let now_s = now.div_euclid(1000);
        let d = &mut self.store.data;
        match act {
            Act::NextFace => {
                d.settings.face = d.settings.face.next();
                let msg = format!("Face: {}", d.settings.face.label());
                self.set_status(msg);
            }
            Act::NextDigits => {
                d.settings.digits = d.settings.digits.next();
                let msg = format!("Digits: {}", d.settings.digits.label());
                self.set_status(msg);
            }
            Act::NextTheme => {
                d.settings.theme = d.settings.theme.next();
                let msg = format!("Theme: {}", d.settings.theme.label());
                self.set_status(msg);
            }
            Act::Toggle24h => {
                d.settings.use_24h = !d.settings.use_24h;
                let msg = if d.settings.use_24h { "24-hour time" } else { "12-hour time" };
                self.set_status(msg);
            }
            Act::ToggleSeconds => {
                d.settings.show_seconds = !d.settings.show_seconds;
                let msg = if d.settings.show_seconds { "Showing seconds" } else { "Hiding seconds" };
                self.set_status(msg);
            }
            Act::NextCard => {
                self.info_page = self.info_page.wrapping_add(1);
                return;
            }
            Act::AddCity => {
                self.open_picker(Pick::AddCity);
                return;
            }
            Act::SetHome(name) => {
                d.settings.home_city = Some(name.clone());
                self.set_status(format!("Home city: {}", name));
            }
            Act::MoveCity(i, delta) => {
                let j = i as i32 + delta;
                if j < 0 || j as usize >= d.cities.len() || i >= d.cities.len() {
                    return;
                }
                d.cities.swap(i, j as usize);
                self.world_cursor = j as usize;
            }
            Act::RemoveCity(i) => {
                if i < d.cities.len() {
                    let name = d.cities.remove(i);
                    self.world_cursor = self.world_cursor.min(d.cities.len());
                    self.set_status(format!("Removed {}", name));
                }
            }
            Act::Planner => {
                self.planner = Some(0);
                return;
            }
            Act::NewAlarm => {
                let snooze = d.settings.snooze_minutes;
                self.overlay = Overlay::AlarmEditor(overlays::AlarmEditor::new(self.now_local(), snooze));
                return;
            }
            Act::EditAlarm(id) => {
                if let Some(a) = d.alarms.iter().find(|a| a.id == id) {
                    self.overlay = Overlay::AlarmEditor(overlays::AlarmEditor::edit(a));
                }
                return;
            }
            Act::ToggleAlarm(id) => {
                if let Some(a) = d.alarms.iter_mut().find(|a| a.id == id) {
                    a.set_enabled(!a.enabled, now_s);
                    let msg = match a.effective_ring() {
                        Some(at) => format!("{} on — rings {}", a.title(), widgets::fmt_until(at - now_s)),
                        None => format!("{} off", a.title()),
                    };
                    self.set_status(msg);
                }
            }
            Act::SkipAlarm(id) => {
                if let Some(a) = d.alarms.iter_mut().find(|a| a.id == id) {
                    if a.days == 0 {
                        self.set_status("Only repeating alarms can skip a day — turn this one off instead");
                        return;
                    }
                    a.toggle_skip(now_s);
                    let msg = if a.skip_next { "Skipping the next ring" } else { "Back on schedule" };
                    self.set_status(msg);
                }
            }
            Act::DuplicateAlarm(id) => {
                let new_id = d.next_id();
                if let Some(mut copy) = d.alarms.iter().find(|a| a.id == id).cloned() {
                    copy.id = new_id;
                    copy.enabled = false;
                    copy.arm(now_s);
                    d.alarms.push(copy);
                    self.sort_alarms(Some(new_id));
                    self.set_status("Duplicated (switched off — edit it, then turn it on)");
                }
            }
            Act::DeleteAlarm(id) => {
                if let Some(a) = d.alarms.iter().find(|a| a.id == id) {
                    let time = widgets::fmt_hm(a.hour as u32, a.minute as u32, d.settings.use_24h);
                    let message = format!("Delete the {} alarm “{}”?", time, a.title());
                    self.overlay = Overlay::Confirm { purpose: ConfirmPurpose::DeleteAlarm(id), message, yes: false };
                }
                return;
            }
            Act::StopwatchToggle => d.stopwatch.toggle(now),
            Act::StopwatchLap => {
                d.stopwatch.lap(now);
                self.lap_scroll = 0;
            }
            Act::StopwatchReset => {
                d.stopwatch.reset();
                self.lap_scroll = 0;
            }
            Act::ExportLaps => {
                self.export_laps();
                return;
            }
            Act::NewTimer => {
                self.overlay = Overlay::TimerEditor(overlays::TimerEditor::new());
                return;
            }
            Act::TimerToggle(id) => {
                if let Some(t) = d.timers.iter_mut().find(|t| t.id == id) {
                    t.toggle(now);
                }
            }
            Act::TimerReset(id) => {
                if let Some(t) = d.timers.iter_mut().find(|t| t.id == id) {
                    t.reset();
                }
            }
            Act::TimerAdd(id, ms) => {
                if let Some(t) = d.timers.iter_mut().find(|t| t.id == id) {
                    t.add(ms, now);
                }
            }
            Act::EditTimer(id) => {
                if let Some(t) = d.timers.iter().find(|t| t.id == id) {
                    self.overlay = Overlay::TimerEditor(overlays::TimerEditor::edit(t));
                }
                return;
            }
            Act::DuplicateTimer(id) => {
                let new_id = d.next_id();
                if let Some(t) = d.timers.iter().find(|t| t.id == id) {
                    let mut copy = timing::Timer::new(new_id, &t.label, t.duration_ms);
                    copy.repeat = t.repeat;
                    d.timers.push(copy);
                    self.timer_cursor = d.timers.len() - 1;
                }
            }
            Act::DeleteTimer(id) => {
                if let Some(t) = d.timers.iter().find(|t| t.id == id) {
                    let message = format!("Delete the timer “{}”?", t.title());
                    self.overlay = Overlay::Confirm { purpose: ConfirmPurpose::DeleteTimer(id), message, yes: false };
                }
                return;
            }
            Act::FocusToggle => d.focus.toggle(now),
            Act::FocusSkip => {
                let today = self.today_key();
                let focus = &mut self.store.data.focus;
                focus.advance(now, false, &today);
                let msg = format!("Skipped to {}", focus.phase.label().to_lowercase());
                self.set_status(msg);
            }
            Act::FocusReset => {
                d.focus.reset();
                self.set_status("Focus cycle reset");
            }
            Act::FocusTask => {
                let text = d.focus.task.clone();
                self.open_input(InputPurpose::FocusTask, text);
                return;
            }
            Act::Help => {
                self.overlay = Overlay::Help;
                return;
            }
        }
        self.save();
    }

    pub(crate) fn sort_alarms(&mut self, select: Option<u64>) {
        let alarms = &mut self.store.data.alarms;
        alarms.sort_by_key(|a| (a.hour, a.minute, a.id));
        if let Some(id) = select {
            if let Some(i) = alarms.iter().position(|a| a.id == id) {
                self.alarm_cursor = i;
            }
        }
    }

    pub(crate) fn open_picker(&mut self, purpose: Pick) {
        if self.osk_enabled {
            self.osk.show();
        }
        self.overlay = Overlay::Picker { purpose, query: String::new(), cursor: 0 };
    }

    pub(crate) fn open_input(&mut self, purpose: InputPurpose, text: String) {
        if self.osk_enabled {
            self.osk.show();
        }
        self.overlay = Overlay::Input { purpose, text };
    }

    fn export_laps(&mut self) {
        let sw = &self.store.data.stopwatch;
        if sw.laps.is_empty() {
            self.set_status("No laps to export yet — press ↓ or L while it runs");
            return;
        }
        let count = sw.laps.len();
        let mut csv = String::from("lap,lap_time,split_time,lap_ms,split_ms\n");
        for (i, (lap, split)) in sw.lap_durations().iter().zip(&sw.laps).enumerate() {
            csv.push_str(&format!(
                "{},{},{},{},{}\n",
                i + 1,
                widgets::fmt_stopwatch(*lap),
                widgets::fmt_stopwatch(*split),
                lap,
                split
            ));
        }
        let dir = export_dir();
        let path = dir.join(format!("Stopwatch {}.csv", self.now_local().format("%Y-%m-%d %H.%M.%S")));
        match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, csv)) {
            Ok(()) => self.set_status(format!("Saved {} laps to {}", count, path.display())),
            Err(e) => self.set_status(format!("Export failed: {}", e)),
        }
    }

    // ── Rendering ────────────────────────────────────────────────────────────

    pub fn render(&mut self, frame: &mut Frame, area: Rect, border_style: Style) {
        self.reload_if_changed();
        if self.status.as_ref().is_some_and(|(_, t)| t.elapsed() >= STATUS_TTL) {
            self.status = None;
        }
        let (main, osk_area) = if self.osk.visible {
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Fill(1), Constraint::Length(self.osk.height())])
                .split(area);
            (rows[0], Some(rows[1]))
        } else {
            (area, None)
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .title(" Clock ")
            .title_alignment(Alignment::Right)
            .style(border_style);
        frame.render_widget(block, main);
        let inner = main.inner(Margin { horizontal: 1, vertical: 1 });
        if inner.width < 24 || inner.height < 6 {
            self.render_tiny(frame, inner);
        } else {
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(1), Constraint::Fill(1), Constraint::Length(1)])
                .split(inner);
            self.render_tabs(frame, rows[0]);
            match self.tab {
                Tab::Clock => self.render_clock_tab(frame, rows[1]),
                Tab::World => self.render_world_tab(frame, rows[1]),
                Tab::Alarms => self.render_alarms_tab(frame, rows[1]),
                Tab::Stopwatch => self.render_stopwatch_tab(frame, rows[1]),
                Tab::Timers => self.render_timers_tab(frame, rows[1]),
                Tab::Focus => self.render_focus_tab(frame, rows[1]),
                Tab::Settings => self.render_settings_tab(frame, rows[1]),
            }
            self.render_footer(frame, rows[2]);
            self.render_overlay(frame, inner);
            self.render_ring(frame, inner);
        }
        if let Some(osk_area) = osk_area {
            self.osk.render(frame, osk_area);
        }
    }

    /// Just the time (and anything ringing), for very small windows.
    fn render_tiny(&self, frame: &mut Frame, area: Rect) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let now = self.now_local();
        let s = &self.store.data.settings;
        let (time, ampm) = widgets::clock_digits(now.hour(), now.minute(), now.second(), s.use_24h, s.show_seconds);
        let mut lines = vec![Line::from(Span::styled(
            format!("{}{}", time, ampm.map(|a| format!(" {}", a)).unwrap_or_default()),
            Style::default().fg(self.palette().accent).add_modifier(Modifier::BOLD),
        ))];
        if let Some(ring) = self.rings.first() {
            lines.push(Line::from(Span::styled(format!("♪ {} — Enter", ring.title), Style::default().fg(Color::Yellow))));
        }
        let h = (lines.len() as u16).min(area.height);
        let y = area.y + (area.height - h) / 2;
        frame.render_widget(widgets::paragraph_center(lines), Rect { y, height: h, ..area });
    }

    fn render_tabs(&self, frame: &mut Frame, area: Rect) {
        let pal = self.palette();
        let full: u16 = TABS.iter().map(|t| t.label().chars().count() as u16 + 5).sum();
        let compact = full > area.width;
        let mut spans = Vec::new();
        for t in TABS {
            let selected = t == self.tab;
            let text = if compact && !selected { format!(" {} ", t.icon()) } else { format!(" {} {} ", t.icon(), t.label()) };
            let style = if selected {
                Style::default().fg(Color::Black).bg(pal.accent).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(widgets::TEXT)
            };
            spans.push(Span::styled(text, style));
            if !compact {
                spans.push(Span::raw(" "));
            }
        }
        let used: u16 = spans.iter().map(|s| s.content.chars().count() as u16).sum();
        frame.render_widget(Paragraph::new(Line::from(spans)), area);

        // Live chips for things running in the background, right-aligned
        let chips = self.chips();
        let chip_w: u16 = chips.iter().map(|s| s.content.chars().count() as u16).sum();
        if chip_w > 0 && used + chip_w < area.width {
            let r = Rect::new(area.right() - chip_w, area.y, chip_w, 1);
            frame.render_widget(Paragraph::new(Line::from(chips)), r);
        }
    }

    fn chips(&self) -> Vec<Span<'static>> {
        let now = self.now_ms();
        let d = &self.store.data;
        let pal = self.palette();
        let mut out = Vec::new();
        let mut chip = |text: String, color: Color| {
            out.push(Span::styled(text, Style::default().fg(color)));
            out.push(Span::raw(" "));
        };
        if d.stopwatch.running() && self.tab != Tab::Stopwatch {
            let s = widgets::fmt_stopwatch(d.stopwatch.elapsed(now));
            chip(format!("◔ {}", &s[..s.len() - 3]), pal.soft);
        }
        if self.tab != Tab::Timers {
            if let Some(t) = d.timers.iter().filter(|t| t.state.is_running()).min_by_key(|t| t.remaining(now)) {
                chip(format!("◒ {}", widgets::fmt_countdown(t.remaining(now))), pal.soft);
            }
        }
        if d.focus.state.is_running() && self.tab != Tab::Focus {
            chip(format!("● {}", widgets::fmt_countdown(d.focus.remaining(now))), Color::Rgb(255, 110, 90));
        }
        if let Some(a) = d.alarms.iter().filter_map(|a| a.effective_ring()).min() {
            chip(format!("♪ {}", self.fmt_local(a)), Color::Yellow);
        }
        out
    }

    fn render_footer(&self, frame: &mut Frame, area: Rect) {
        let line = if let Some((msg, _)) = &self.status {
            Line::from(Span::styled(msg.clone(), Style::default().fg(Color::Yellow)))
        } else {
            let mut spans = Vec::new();
            for (i, (k, what)) in self.hints().into_iter().enumerate() {
                if i > 0 {
                    spans.push(Span::styled(" · ", Style::default().fg(DIM)));
                }
                spans.push(widgets::key(k));
                spans.push(Span::styled(format!(" {}", what), Style::default().fg(DIM)));
            }
            Line::from(spans)
        };
        frame.render_widget(Paragraph::new(line), area);
    }

    fn hints(&self) -> Vec<(&'static str, &'static str)> {
        let sw_running = self.store.data.stopwatch.running();
        let mut h = match self.tab {
            Tab::Clock => vec![("↑↓", "face"), ("g", "digits"), ("t", "theme"), ("h", "12/24h"), ("i", "cards"), ("Enter", "menu")],
            Tab::World if self.planner.is_some() => vec![("←→", "hour"), ("↑↓", "city"), ("Esc", "close planner")],
            Tab::World => vec![("↑↓", "select"), ("Enter", "menu"), ("n", "add"), ("p", "planner"), ("h", "home"), ("J/K", "move")],
            Tab::Alarms => vec![("↑↓", "select"), ("Enter", "menu"), ("Space", "on/off"), ("n", "new"), ("x", "delete")],
            Tab::Stopwatch if sw_running => vec![("Enter", "stop"), ("↓/l", "lap"), ("↑", "scroll laps")],
            Tab::Stopwatch => vec![("Enter", "start"), ("↓/r", "reset"), ("x", "export CSV"), ("↑", "scroll laps")],
            Tab::Timers => vec![("↑↓", "select"), ("Enter", "menu"), ("Space", "start/pause"), ("+/-", "±1 min"), ("r", "reset"), ("n", "new")],
            Tab::Focus => vec![("Enter", "start/pause"), ("↓", "skip"), ("r", "reset"), ("t", "task")],
            Tab::Settings if self.settings_editing => vec![("←→", "change"), ("Enter/Esc", "done")],
            Tab::Settings => vec![("↑↓", "select"), ("Enter", "change"), ("+/-", "adjust")],
        };
        if self.planner.is_none() && !self.settings_editing {
            h.push(("←→", "tabs"));
        }
        h.push(("?", "help"));
        h
    }
}

fn bell() {
    if cfg!(test) {
        return;
    }
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = out.write_all(b"\x07");
    let _ = out.flush();
}

pub(crate) fn export_dir() -> PathBuf {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) if home.join("Documents").is_dir() => home.join("Documents").join("tuiOS Clock"),
        Some(home) => home.join("tuiOS Clock"),
        None => crate::tuios::registry::config_dir().join("exports"),
    }
}

/// Watches clock.json while no Clock is running, so alarms and timers still ring.
/// Cheap: it looks at the file at most once a second and only re-reads it when
/// it changed.
pub struct Watcher {
    path: PathBuf,
    last_check: Option<Instant>,
    seen: Option<SystemTime>,
    data: Option<ClockData>,
}

impl Default for Watcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Watcher {
    pub fn new() -> Self {
        Self::at(model::default_path())
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path, last_check: None, seen: None, data: None }
    }

    /// True when something in clock.json should be ringing right now.
    pub fn due(&mut self) -> bool {
        if self.last_check.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return false;
        }
        self.last_check = Some(Instant::now());
        let mtime = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if mtime != self.seen {
            self.seen = mtime;
            self.data = mtime.and_then(|_| model::read_quietly(&self.path));
        }
        self.data.as_ref().is_some_and(|d| d.has_due_event(now_ms()))
    }
}

#[cfg(test)]
mod tests;
