//! Clock — dialogs (menus, editors, city picker, text input, confirmations,
//! help) and the full-screen "ringing" alert.

use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use ratatui::Frame;

use super::alarm::{self, Alarm, Challenge, DAY_LETTER, REPEAT_PRESETS};
use super::bigfont;
use super::cities::{self, City};
use super::timing::{Timer, MAX_TIMER_MS, TIMER_PRESETS};
use super::widgets::{self, dim, Palette, DIM, TEXT};
use super::{
    nav_of, Act, ClockApp, ClockKeyResult, ConfirmPurpose, InputPurpose, Nav, Overlay, Pick, RingKind,
};
use crate::utilities::onscreen_keyboard::OskResult;

const LABEL_MAX: usize = 40;
pub(crate) const FOCUS_RED: Color = Color::Rgb(255, 110, 90);

// ── Alarm editor ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ARow {
    Hour,
    Minute,
    Repeat,
    Days,
    Label,
    Snooze,
    Dismiss,
    Buttons,
}

const ALARM_ROWS: [ARow; 8] =
    [ARow::Hour, ARow::Minute, ARow::Repeat, ARow::Days, ARow::Label, ARow::Snooze, ARow::Dismiss, ARow::Buttons];

pub(crate) struct AlarmEditor {
    pub id: Option<u64>,
    pub hour: u8,
    pub minute: u8,
    pub label: String,
    pub days: u8,
    pub snooze: u32,
    pub challenge: Challenge,
    pub row: usize,
    pub editing_label: bool,
    pub day_cursor: usize,
    /// 0 = Save, 1 = Cancel
    pub button: usize,
}

impl AlarmEditor {
    /// A new alarm, starting at the next quarter hour.
    pub fn new(now: DateTime<Local>, snooze: u32) -> Self {
        let mins = ((now.hour() * 60 + now.minute()) / 15 * 15 + 15) % 1440;
        Self {
            id: None,
            hour: (mins / 60) as u8,
            minute: (mins % 60) as u8,
            label: String::new(),
            days: 0,
            snooze,
            challenge: Challenge::Off,
            row: 0,
            editing_label: false,
            day_cursor: now.weekday().num_days_from_monday() as usize,
            button: 0,
        }
    }

    pub fn edit(a: &Alarm) -> Self {
        Self {
            id: Some(a.id),
            hour: a.hour,
            minute: a.minute,
            label: a.label.clone(),
            days: a.days,
            snooze: a.snooze_minutes,
            challenge: a.challenge,
            row: 0,
            editing_label: false,
            day_cursor: 0,
            button: 0,
        }
    }

    fn shift_minutes(&mut self, delta: i32) {
        let t = (self.hour as i32 * 60 + self.minute as i32 + delta).rem_euclid(1440);
        self.hour = (t / 60) as u8;
        self.minute = (t % 60) as u8;
    }

    fn cycle_repeat(&mut self, delta: i32) {
        let n = REPEAT_PRESETS.len() as i32;
        let next = match REPEAT_PRESETS.iter().position(|p| *p == self.days) {
            Some(i) => (i as i32 + delta).rem_euclid(n),
            None if delta > 0 => 0,
            None => n - 1,
        };
        self.days = REPEAT_PRESETS[next as usize];
    }

    fn adjust(&mut self, delta: i32) {
        match ALARM_ROWS[self.row] {
            ARow::Hour => self.hour = (self.hour as i32 + delta).rem_euclid(24) as u8,
            ARow::Minute => self.minute = (self.minute as i32 + delta).rem_euclid(60) as u8,
            ARow::Repeat => self.cycle_repeat(delta),
            ARow::Days => self.day_cursor = (self.day_cursor as i32 + delta).rem_euclid(7) as usize,
            ARow::Label => {}
            ARow::Snooze => self.snooze = (self.snooze as i32 + delta).clamp(1, 30) as u32,
            ARow::Dismiss => self.challenge = self.challenge.toggled(),
            ARow::Buttons => self.button = (self.button as i32 + delta).rem_euclid(2) as usize,
        }
    }
}

// ── Timer editor ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TRow {
    Preset,
    Hours,
    Minutes,
    Seconds,
    Label,
    Loop,
    Buttons,
}

const TIMER_ROWS: [TRow; 7] = [TRow::Preset, TRow::Hours, TRow::Minutes, TRow::Seconds, TRow::Label, TRow::Loop, TRow::Buttons];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TBtn {
    Start,
    Save,
    Cancel,
}

pub(crate) struct TimerEditor {
    pub id: Option<u64>,
    pub h: u32,
    pub m: u32,
    pub s: u32,
    pub label: String,
    pub repeat: bool,
    pub row: usize,
    pub editing_label: bool,
    pub preset: Option<usize>,
    pub button: usize,
}

impl TimerEditor {
    pub fn new() -> Self {
        Self { id: None, h: 0, m: 5, s: 0, label: String::new(), repeat: false, row: 2, editing_label: false, preset: None, button: 0 }
    }

    pub fn edit(t: &Timer) -> Self {
        let mut ed = Self::new();
        ed.id = Some(t.id);
        ed.set_ms(t.duration_ms);
        ed.label = t.label.clone();
        ed.repeat = t.repeat;
        ed.preset = TIMER_PRESETS.iter().position(|(l, ms)| *l == t.label && *ms == t.duration_ms);
        ed
    }

    pub fn ms(&self) -> i64 {
        (self.h as i64 * 3600 + self.m as i64 * 60 + self.s as i64) * 1000
    }

    fn set_ms(&mut self, ms: i64) {
        let secs = (ms.clamp(0, MAX_TIMER_MS) / 1000) as u32;
        self.h = secs / 3600;
        self.m = secs / 60 % 60;
        self.s = secs % 60;
    }

    fn buttons(&self) -> &'static [TBtn] {
        if self.id.is_some() {
            &[TBtn::Save, TBtn::Cancel]
        } else {
            &[TBtn::Start, TBtn::Save, TBtn::Cancel]
        }
    }

    fn apply_preset(&mut self, i: usize) {
        let old = self.preset.map(|p| TIMER_PRESETS[p].0);
        let (label, ms) = TIMER_PRESETS[i];
        self.set_ms(ms);
        if self.label.trim().is_empty() || Some(self.label.as_str()) == old {
            self.label = label.to_string();
        }
        self.preset = Some(i);
    }

    fn adjust(&mut self, delta: i32) {
        match TIMER_ROWS[self.row] {
            TRow::Preset => {
                let n = TIMER_PRESETS.len() as i32;
                let i = match self.preset {
                    Some(p) => (p as i32 + delta).rem_euclid(n),
                    None if delta > 0 => 0,
                    None => n - 1,
                };
                self.apply_preset(i as usize);
                return;
            }
            TRow::Hours => self.h = (self.h as i32 + delta).rem_euclid(100) as u32,
            TRow::Minutes => self.m = (self.m as i32 + delta).rem_euclid(60) as u32,
            TRow::Seconds => self.s = (self.s as i32 + delta * 5).rem_euclid(60) as u32,
            TRow::Label => return,
            TRow::Loop => {
                self.repeat = !self.repeat;
                return;
            }
            TRow::Buttons => {
                let n = self.buttons().len() as i32;
                self.button = (self.button as i32 + delta).rem_euclid(n) as usize;
                return;
            }
        }
        self.preset = None;
    }
}

// ── Key handling ─────────────────────────────────────────────────────────────

/// What a key did to a single-line text field.
enum TextEdit {
    Typing,
    Done,
    Cancel,
}

impl ClockApp {
    /// Translate a raw key into an on-screen keyboard result. Navigation keys
    /// drive the keyboard; other printable keys type directly.
    fn osk_feed(&mut self, key: &KeyEvent) -> Option<OskResult> {
        match key.code {
            KeyCode::Esc => {
                self.osk.hide();
                return Some(OskResult::Close);
            }
            KeyCode::Backspace => return Some(OskResult::Backspace),
            _ => {}
        }
        let code = match nav_of(key) {
            Some(Nav::Up) => "Up",
            Some(Nav::Down) => "Down",
            Some(Nav::Left) => "Left",
            Some(Nav::Right) => "Right",
            Some(Nav::Select) => "Enter",
            Some(Nav::Back) => "q",
            None => {
                return match key.code {
                    KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => Some(OskResult::Char(c)),
                    _ => None,
                };
            }
        };
        Some(self.osk.handle_key(code))
    }

    fn edit_text(&mut self, key: &KeyEvent, text: &mut String, max: usize) -> TextEdit {
        let res = if self.osk.visible {
            self.osk_feed(key)
        } else {
            match key.code {
                KeyCode::Esc => Some(OskResult::Close),
                KeyCode::Enter => Some(OskResult::Enter),
                KeyCode::Backspace => Some(OskResult::Backspace),
                KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                    Some(OskResult::Char(c))
                }
                _ => None,
            }
        };
        match res {
            Some(OskResult::Char(c)) => {
                if !c.is_control() && text.chars().count() < max {
                    text.push(c);
                }
                TextEdit::Typing
            }
            Some(OskResult::Backspace) => {
                text.pop();
                TextEdit::Typing
            }
            Some(OskResult::Enter) => {
                self.osk.hide();
                TextEdit::Done
            }
            Some(OskResult::Close) => {
                self.osk.hide();
                TextEdit::Cancel
            }
            _ => TextEdit::Typing,
        }
    }

    fn start_label_edit(&mut self) {
        if self.osk_enabled {
            self.osk.show();
        }
    }

    pub(super) fn handle_menu_key(
        &mut self,
        key: KeyEvent,
        title: String,
        items: Vec<(Act, String)>,
        mut cursor: usize,
    ) -> ClockKeyResult {
        match nav_of(&key) {
            Some(Nav::Up) => cursor = cursor.checked_sub(1).unwrap_or(items.len() - 1),
            Some(Nav::Down) => cursor = (cursor + 1) % items.len(),
            Some(Nav::Select) | Some(Nav::Right) => {
                let act = items[cursor].0.clone();
                self.run(act);
                return ClockKeyResult::Handled;
            }
            Some(Nav::Back) | Some(Nav::Left) => return ClockKeyResult::Handled,
            None if key.code == KeyCode::Char(' ') => {
                let act = items[cursor].0.clone();
                self.run(act);
                return ClockKeyResult::Handled;
            }
            None => {}
        }
        self.overlay = Overlay::Menu { title, items, cursor };
        ClockKeyResult::Handled
    }

    pub(super) fn handle_alarm_editor_key(&mut self, key: KeyEvent, mut ed: AlarmEditor) -> ClockKeyResult {
        if ed.editing_label {
            if !matches!(self.edit_text(&key, &mut ed.label, LABEL_MAX), TextEdit::Typing) {
                ed.editing_label = false;
            }
            self.overlay = Overlay::AlarmEditor(ed);
            return ClockKeyResult::Handled;
        }
        let n = ALARM_ROWS.len();
        match (key.code, nav_of(&key)) {
            (KeyCode::Char('+') | KeyCode::Char('='), _) => ed.shift_minutes(5),
            (KeyCode::Char('-') | KeyCode::Char('_'), _) => ed.shift_minutes(-5),
            (KeyCode::Tab, _) | (_, Some(Nav::Down)) => ed.row = (ed.row + 1) % n,
            (KeyCode::BackTab, _) | (_, Some(Nav::Up)) => ed.row = (ed.row + n - 1) % n,
            (_, Some(Nav::Left)) => ed.adjust(-1),
            (_, Some(Nav::Right)) => ed.adjust(1),
            (KeyCode::Char(' '), _) | (_, Some(Nav::Select)) => match ALARM_ROWS[ed.row] {
                ARow::Days => ed.days ^= 1 << ed.day_cursor,
                ARow::Label => {
                    ed.editing_label = true;
                    self.start_label_edit();
                }
                ARow::Dismiss => ed.challenge = ed.challenge.toggled(),
                ARow::Repeat => ed.cycle_repeat(1),
                ARow::Buttons if ed.button == 1 => return ClockKeyResult::Handled,
                _ => {
                    self.save_alarm(ed);
                    return ClockKeyResult::Handled;
                }
            },
            (_, Some(Nav::Back)) => return ClockKeyResult::Handled,
            _ => {}
        }
        self.overlay = Overlay::AlarmEditor(ed);
        ClockKeyResult::Handled
    }

    fn save_alarm(&mut self, ed: AlarmEditor) {
        let now_s = self.now_ms().div_euclid(1000);
        let d = &mut self.store.data;
        let id = ed.id.unwrap_or_else(|| d.next_id());
        let i = match d.alarms.iter().position(|a| a.id == id) {
            Some(i) => i,
            None => {
                d.alarms.push(Alarm::new(id, ed.hour, ed.minute));
                d.alarms.len() - 1
            }
        };
        let a = &mut d.alarms[i];
        a.hour = ed.hour;
        a.minute = ed.minute;
        a.label = ed.label.trim().to_string();
        a.days = ed.days;
        a.snooze_minutes = ed.snooze;
        a.challenge = ed.challenge;
        a.enabled = true;
        a.arm(now_s);
        let (title, next) = (a.title().to_string(), a.next_ring);
        let msg = match next {
            Some(at) => format!("{} set for {} — rings {}", title, self.fmt_local(at), widgets::fmt_until(at - now_s)),
            None => format!("{} saved", title),
        };
        self.sort_alarms(Some(id));
        self.save();
        self.set_status(msg);
    }

    pub(super) fn handle_timer_editor_key(&mut self, key: KeyEvent, mut ed: TimerEditor) -> ClockKeyResult {
        if ed.editing_label {
            if !matches!(self.edit_text(&key, &mut ed.label, LABEL_MAX), TextEdit::Typing) {
                ed.editing_label = false;
                ed.preset = ed.preset.filter(|p| TIMER_PRESETS[*p].0 == ed.label);
            }
            self.overlay = Overlay::TimerEditor(ed);
            return ClockKeyResult::Handled;
        }
        let n = TIMER_ROWS.len();
        let primary = if ed.id.is_some() { TBtn::Save } else { TBtn::Start };
        match (key.code, nav_of(&key)) {
            (KeyCode::Char('+') | KeyCode::Char('='), _) => {
                ed.set_ms(ed.ms() + 60_000);
                ed.preset = None;
            }
            (KeyCode::Char('-') | KeyCode::Char('_'), _) => {
                ed.set_ms(ed.ms() - 60_000);
                ed.preset = None;
            }
            (KeyCode::Tab, _) | (_, Some(Nav::Down)) => ed.row = (ed.row + 1) % n,
            (KeyCode::BackTab, _) | (_, Some(Nav::Up)) => ed.row = (ed.row + n - 1) % n,
            (_, Some(Nav::Left)) => ed.adjust(-1),
            (_, Some(Nav::Right)) => ed.adjust(1),
            (KeyCode::Char(' '), _) | (_, Some(Nav::Select)) => {
                let btn = match TIMER_ROWS[ed.row] {
                    TRow::Label => {
                        ed.editing_label = true;
                        self.start_label_edit();
                        None
                    }
                    TRow::Loop | TRow::Preset => {
                        ed.adjust(1);
                        None
                    }
                    TRow::Buttons => Some(ed.buttons()[ed.button.min(ed.buttons().len() - 1)]),
                    _ => Some(primary),
                };
                if let Some(b) = btn {
                    if b == TBtn::Cancel || self.save_timer(&ed, b == TBtn::Start) {
                        return ClockKeyResult::Handled;
                    }
                }
            }
            (_, Some(Nav::Back)) => return ClockKeyResult::Handled,
            _ => {}
        }
        self.overlay = Overlay::TimerEditor(ed);
        ClockKeyResult::Handled
    }

    /// Returns false (and keeps the dialog open) when the duration is zero.
    fn save_timer(&mut self, ed: &TimerEditor, start: bool) -> bool {
        let ms = ed.ms();
        if ms < 1000 {
            self.set_status("Set a duration first");
            return false;
        }
        let now = self.now_ms();
        let d = &mut self.store.data;
        let label = ed.label.trim().to_string();
        let existing = ed.id.and_then(|id| d.timers.iter().position(|t| t.id == id));
        let i = match existing {
            Some(i) => {
                let t = &mut d.timers[i];
                t.label = label;
                t.repeat = ed.repeat;
                if t.duration_ms != ms {
                    let was_running = t.state.is_running();
                    t.duration_ms = ms;
                    t.reset();
                    if was_running {
                        t.start(now);
                    }
                }
                i
            }
            None => {
                let mut t = Timer::new(d.next_id(), &label, ms);
                t.repeat = ed.repeat;
                if start {
                    t.start(now);
                }
                d.timers.push(t);
                d.timers.len() - 1
            }
        };
        self.timer_cursor = i;
        let t = &self.store.data.timers[i];
        let msg = match t.state.ends_at() {
            Some(end) => format!("{} started — done at {}", t.title(), self.fmt_local(end.div_euclid(1000))),
            None => format!("Saved {}", t.title()),
        };
        self.save();
        self.set_status(msg);
        true
    }

    pub(super) fn handle_picker_key(
        &mut self,
        key: KeyEvent,
        purpose: Pick,
        mut query: String,
        mut cursor: usize,
    ) -> ClockKeyResult {
        let rows = picker_rows(&purpose, &query);
        let osk = self.osk.visible;
        // Digits never appear in city names, so the numpad can still navigate
        let list_move = match key.code {
            KeyCode::PageUp => Some(-8),
            KeyCode::PageDown => Some(8),
            KeyCode::BackTab => Some(-1),
            KeyCode::Tab => Some(1),
            KeyCode::Up | KeyCode::Char('8') if !osk => Some(-1),
            KeyCode::Down | KeyCode::Char('2') if !osk => Some(1),
            _ => None,
        };
        let mut choose = false;
        if let Some(delta) = list_move {
            cursor = (cursor as i32 + delta).clamp(0, rows.len().saturating_sub(1) as i32) as usize;
        } else if !osk && key.code == KeyCode::Char('9') {
            choose = true;
        } else if !osk && key.code == KeyCode::Char('7') {
            return ClockKeyResult::Handled;
        } else {
            let before = query.clone();
            match self.edit_text(&key, &mut query, 30) {
                TextEdit::Done => choose = true,
                // Esc with the keyboard open only hides the keyboard
                TextEdit::Cancel if !osk => return ClockKeyResult::Handled,
                _ => {}
            }
            if query != before {
                cursor = 0;
            }
        }
        if choose {
            if let Some(choice) = rows.get(cursor).copied() {
                self.pick(purpose, choice);
                return ClockKeyResult::Handled;
            }
        }
        self.overlay = Overlay::Picker { purpose, query, cursor };
        ClockKeyResult::Handled
    }

    fn pick(&mut self, purpose: Pick, choice: Option<&'static City>) {
        self.osk.hide();
        match (purpose, choice) {
            (Pick::AddCity, Some(c)) => {
                let d = &mut self.store.data;
                if let Some(i) = d.cities.iter().position(|n| n == c.name) {
                    self.world_cursor = i;
                    self.set_status(format!("{} is already on your list", c.name));
                    return;
                }
                d.cities.push(c.name.to_string());
                self.world_cursor = d.cities.len() - 1;
                self.save();
                self.set_status(format!("Added {}, {}", c.name, c.country));
            }
            (Pick::Home, Some(c)) => self.run(Act::SetHome(c.name.to_string())),
            (Pick::Home, None) => {
                self.store.data.settings.home_city = None;
                self.save();
                let msg = format!("Home city: automatic ({})", cities::local_city().name);
                self.set_status(msg);
            }
            (Pick::AddCity, None) => {}
        }
    }

    pub(super) fn handle_input_key(&mut self, key: KeyEvent, purpose: InputPurpose, mut text: String) -> ClockKeyResult {
        match self.edit_text(&key, &mut text, 60) {
            TextEdit::Done => {
                match purpose {
                    InputPurpose::FocusTask => {
                        let task = text.trim().to_string();
                        let msg = if task.is_empty() { "Task cleared".to_string() } else { format!("Focusing on: {}", task) };
                        self.store.data.focus.task = task;
                        self.save();
                        self.set_status(msg);
                    }
                }
                return ClockKeyResult::Handled;
            }
            TextEdit::Cancel => return ClockKeyResult::Handled,
            TextEdit::Typing => {}
        }
        self.overlay = Overlay::Input { purpose, text };
        ClockKeyResult::Handled
    }

    pub(super) fn handle_confirm_key(
        &mut self,
        key: KeyEvent,
        purpose: ConfirmPurpose,
        message: String,
        mut yes: bool,
    ) -> ClockKeyResult {
        match (key.code, nav_of(&key)) {
            (KeyCode::Char('y') | KeyCode::Char('Y'), _) => {
                self.confirm(purpose);
                return ClockKeyResult::Handled;
            }
            (KeyCode::Char('n') | KeyCode::Char('N'), _) | (_, Some(Nav::Back)) => return ClockKeyResult::Handled,
            (KeyCode::Char(' '), _) | (_, Some(Nav::Select)) => {
                if yes {
                    self.confirm(purpose);
                }
                return ClockKeyResult::Handled;
            }
            (_, Some(_)) => yes = !yes,
            _ => {}
        }
        self.overlay = Overlay::Confirm { purpose, message, yes };
        ClockKeyResult::Handled
    }

    fn confirm(&mut self, purpose: ConfirmPurpose) {
        let d = &mut self.store.data;
        match purpose {
            ConfirmPurpose::DeleteAlarm(id) => {
                d.alarms.retain(|a| a.id != id);
                self.rings.retain(|r| r.kind != RingKind::Alarm(id));
                self.set_status("Alarm deleted");
            }
            ConfirmPurpose::DeleteTimer(id) => {
                d.timers.retain(|t| t.id != id);
                self.rings.retain(|r| r.kind != RingKind::Timer(id));
                self.set_status("Timer deleted");
            }
            ConfirmPurpose::ResetStats => {
                d.focus.history.clear();
                self.set_status("Focus statistics cleared");
            }
        }
        self.clamp_cursors();
        self.save();
    }
}

/// Picker entries; `None` is "automatic" in the home-city picker.
fn picker_rows(purpose: &Pick, query: &str) -> Vec<Option<&'static City>> {
    let mut rows: Vec<Option<&'static City>> = cities::search(query).into_iter().map(Some).collect();
    if matches!(purpose, Pick::Home) && query.trim().is_empty() {
        rows.insert(0, None);
    }
    rows
}

// ── Rendering ────────────────────────────────────────────────────────────────

fn draw_dialog(frame: &mut Frame, area: Rect, w: u16, h: u16, title: &str, color: Color) -> Rect {
    let r = widgets::centered(area, w, h);
    frame.render_widget(Clear, r);
    let block = widgets::dialog(title, color);
    let inner = block.inner(r);
    frame.render_widget(block, r);
    inner
}

/// "▸ Label    ◂ value ▸" — one adjustable row of an editor.
fn field(label: &str, value: Vec<Span<'static>>, selected: bool, arrows: bool, pal: &Palette) -> Line<'static> {
    let mut spans = vec![
        Span::styled(if selected { " ▸ " } else { "   " }, Style::default().fg(pal.accent)),
        Span::styled(
            format!("{:<10}", label),
            if selected { Style::default().fg(pal.accent).add_modifier(Modifier::BOLD) } else { Style::default().fg(TEXT) },
        ),
    ];
    let show_arrows = selected && arrows;
    spans.push(dim(if show_arrows { "◂ " } else { "  " }));
    spans.extend(value);
    if show_arrows {
        spans.push(dim(" ▸"));
    }
    Line::from(spans)
}

fn value(text: impl Into<String>, selected: bool) -> Vec<Span<'static>> {
    let style = if selected { Style::default().fg(Color::White).add_modifier(Modifier::BOLD) } else { Style::default().fg(TEXT) };
    vec![Span::styled(text.into(), style)]
}

fn text_value(text: &str, editing: bool, placeholder: &str) -> Vec<Span<'static>> {
    if editing {
        vec![
            Span::styled(text.to_string(), Style::default().fg(Color::White).add_modifier(Modifier::UNDERLINED)),
            Span::styled("▏", Style::default().fg(Color::Yellow)),
        ]
    } else if text.trim().is_empty() {
        vec![dim(placeholder.to_string())]
    } else {
        vec![Span::styled(text.to_string(), Style::default().fg(TEXT))]
    }
}

fn button_row(labels: &[String], cursor: Option<usize>, color: Color) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, l) in labels.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(widgets::button(l, cursor == Some(i), color));
    }
    Line::from(spans).centered()
}

/// Big digits for a dialog preview, centered, with an optional AM/PM tag.
pub(super) fn big_lines(text: &str, suffix: Option<&str>, w: u16, h: u16, pal: &Palette, style: super::model::DigitStyle) -> Vec<Line<'static>> {
    let suffix_w = suffix.map(|s| s.len() as u16 + 1).unwrap_or(0);
    let Some(scale) = bigfont::fit(text, w.saturating_sub(suffix_w), h) else { return Vec::new() };
    let width = scale.width(text);
    let paint = |x: u16, _w: u16| pal.at(x, width);
    let mut lines = bigfont::render(text, scale, style, true, &paint, pal.ghost);
    if let Some(sfx) = suffix {
        let mid = lines.len() / 2;
        for (i, l) in lines.iter_mut().enumerate() {
            let s = if i == mid { format!(" {}", sfx) } else { " ".repeat(sfx.len() + 1) };
            l.spans.push(Span::styled(s, Style::default().fg(pal.soft).add_modifier(Modifier::BOLD)));
        }
    }
    lines.into_iter().map(|l| l.centered()).collect()
}

/// Big digits in one solid colour, centred.
pub(super) fn big_solid(text: &str, w: u16, h: u16, color: Color, ghost: Color, style: super::model::DigitStyle) -> Vec<Line<'static>> {
    let Some(scale) = bigfont::fit(text, w, h) else { return Vec::new() };
    bigfont::render(text, scale, style, true, &|_, _| color, ghost).into_iter().map(|l| l.centered()).collect()
}

impl ClockApp {
    pub(super) fn render_overlay(&self, frame: &mut Frame, area: Rect) {
        let pal = self.palette();
        match &self.overlay {
            Overlay::None => {}
            Overlay::Menu { title, items, cursor } => {
                let w = items.iter().map(|(_, l)| l.chars().count()).max().unwrap_or(10).max(title.chars().count() + 4) as u16 + 8;
                let inner = draw_dialog(frame, area, w, items.len() as u16 + 2, title, pal.accent);
                let lines: Vec<Line> = items
                    .iter()
                    .enumerate()
                    .map(|(i, (_, label))| {
                        if i == *cursor {
                            Line::from(Span::styled(
                                format!(" ▸ {:<width$}", label, width = inner.width.saturating_sub(3) as usize),
                                Style::default().fg(Color::Black).bg(pal.accent).add_modifier(Modifier::BOLD),
                            ))
                        } else {
                            Line::from(Span::styled(format!("   {}", label), Style::default().fg(TEXT)))
                        }
                    })
                    .collect();
                frame.render_widget(Paragraph::new(lines), inner);
            }
            Overlay::AlarmEditor(ed) => self.render_alarm_editor(frame, area, ed, &pal),
            Overlay::TimerEditor(ed) => self.render_timer_editor(frame, area, ed, &pal),
            Overlay::Picker { purpose, query, cursor } => self.render_picker(frame, area, purpose, query, *cursor, &pal),
            Overlay::Input { purpose, text } => {
                let (title, prompt) = match purpose {
                    InputPurpose::FocusTask => ("Focus task", "What are you working on?"),
                };
                let w = area.width.min(58);
                let inner = draw_dialog(frame, area, w, 7, title, pal.accent);
                let field_w = inner.width.saturating_sub(4) as usize;
                let shown: String = {
                    let n = text.chars().count();
                    text.chars().skip(n.saturating_sub(field_w.saturating_sub(1))).collect()
                };
                let lines = vec![
                    Line::from(Span::styled(format!(" {}", prompt), Style::default().fg(TEXT))),
                    Line::raw(""),
                    Line::from(vec![
                        Span::raw("  "),
                        Span::styled(
                            format!("{}▏{}", shown, " ".repeat(field_w.saturating_sub(shown.chars().count() + 1))),
                            Style::default().fg(Color::White).bg(Color::Rgb(40, 40, 48)),
                        ),
                    ]),
                    Line::raw(""),
                    Line::from(vec![widgets::key(" Enter"), dim(" save · "), widgets::key("Esc"), dim(" cancel")]),
                ];
                frame.render_widget(Paragraph::new(lines), inner);
            }
            Overlay::Confirm { message, yes, .. } => {
                let w = (message.chars().count() as u16 + 6).clamp(32, area.width.min(64));
                let text_lines = (message.chars().count() as u16).div_ceil(w.saturating_sub(4).max(1));
                let inner = draw_dialog(frame, area, w, text_lines + 5, "Are you sure?", Color::LightRed);
                let mut lines = vec![Line::raw("")];
                lines.push(Line::from(Span::styled(message.clone(), Style::default().fg(Color::White))).centered());
                let rows = inner.height.saturating_sub(1);
                let mut p = Paragraph::new(lines).wrap(Wrap { trim: true });
                p = p.alignment(Alignment::Center);
                frame.render_widget(p, Rect { height: rows, ..inner });
                let btns = button_row(&["Delete".into(), "Keep".into()], Some(if *yes { 0 } else { 1 }), Color::LightRed);
                frame.render_widget(Paragraph::new(btns), Rect { y: inner.bottom().saturating_sub(1), height: 1, ..inner });
            }
            Overlay::Help => self.render_help(frame, area, &pal),
        }
    }

    fn render_alarm_editor(&self, frame: &mut Frame, area: Rect, ed: &AlarmEditor, pal: &Palette) {
        let s = &self.store.data.settings;
        let big = area.height >= 21;
        let h = if big { 21 } else { 17 };
        let title = if ed.id.is_some() { "Edit alarm" } else { "New alarm" };
        let inner = draw_dialog(frame, area, 50, h, title, pal.accent);
        let mut lines = Vec::new();
        if big {
            let (text, ampm) = widgets::clock_digits(ed.hour as u32, ed.minute as u32, 0, s.use_24h, false);
            lines.extend(big_lines(&text, ampm, inner.width, 3, pal, s.digits));
        }
        lines.push(Line::raw(""));
        let sel = |r: ARow| ALARM_ROWS[ed.row] == r && !ed.editing_label;
        let hour = if s.use_24h {
            format!("{:02}", ed.hour)
        } else {
            let h12 = if ed.hour % 12 == 0 { 12 } else { ed.hour % 12 };
            format!("{} {}", h12, if ed.hour < 12 { "AM" } else { "PM" })
        };
        lines.push(field("Hour", value(hour, sel(ARow::Hour)), sel(ARow::Hour), true, pal));
        lines.push(field("Minute", value(format!("{:02}", ed.minute), sel(ARow::Minute)), sel(ARow::Minute), true, pal));
        let preset = if REPEAT_PRESETS.contains(&ed.days) { alarm::repeat_label(ed.days) } else { "Custom".into() };
        lines.push(field("Repeat", value(preset, sel(ARow::Repeat)), sel(ARow::Repeat), true, pal));
        let mut days = Vec::new();
        for (i, letter) in DAY_LETTER.iter().enumerate() {
            let on = ed.days & (1 << i) != 0;
            let mut style = if on {
                Style::default().fg(Color::Black).bg(pal.soft).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(DIM)
            };
            if sel(ARow::Days) && ed.day_cursor == i {
                style = style.add_modifier(Modifier::UNDERLINED | Modifier::REVERSED);
            }
            days.push(Span::styled(format!(" {} ", letter), style));
        }
        lines.push(field("Days", days, sel(ARow::Days), false, pal));
        let label_sel = ALARM_ROWS[ed.row] == ARow::Label;
        lines.push(field("Label", text_value(&ed.label, ed.editing_label, "Alarm"), label_sel, false, pal));
        lines.push(field("Snooze", value(format!("{} min", ed.snooze), sel(ARow::Snooze)), sel(ARow::Snooze), true, pal));
        lines.push(field("Dismiss", value(ed.challenge.label(), sel(ARow::Dismiss)), sel(ARow::Dismiss), true, pal));
        lines.push(Line::raw(""));

        let now_s = self.now_ms().div_euclid(1000);
        let preview = match alarm::next_occurrence(&Local, ed.hour, ed.minute, ed.days, now_s) {
            Some(at) => {
                let when = Local.timestamp_opt(at, 0).single().map(|t| t.format("%a %-d %b").to_string()).unwrap_or_default();
                format!("Rings {} · {}", widgets::fmt_until(at - now_s), when)
            }
            None => String::new(),
        };
        lines.push(Line::from(Span::styled(preview, Style::default().fg(pal.soft))).centered());
        lines.push(Line::raw(""));
        let cursor = (ALARM_ROWS[ed.row] == ARow::Buttons).then_some(ed.button);
        lines.push(button_row(&["Save".into(), "Cancel".into()], cursor, pal.accent));
        let hint = if ed.editing_label {
            "type a name · Enter done"
        } else {
            match ALARM_ROWS[ed.row] {
                ARow::Days => "←→ day · Space toggle · ↑↓ field",
                ARow::Label => "Enter type a name · ↑↓ field",
                _ => "↑↓ field · ←→ change · +/- 5 min · Enter save",
            }
        };
        lines.push(Line::from(dim(hint)).centered());
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn render_timer_editor(&self, frame: &mut Frame, area: Rect, ed: &TimerEditor, pal: &Palette) {
        let s = &self.store.data.settings;
        let big = area.height >= 20;
        let h = if big { 20 } else { 16 };
        let title = if ed.id.is_some() { "Edit timer" } else { "New timer" };
        let inner = draw_dialog(frame, area, 54, h, title, pal.accent);
        let mut lines = Vec::new();
        if big {
            let text = format!("{:02}:{:02}:{:02}", ed.h, ed.m, ed.s);
            lines.extend(big_lines(&text, None, inner.width.saturating_sub(2), 3, pal, s.digits));
        }
        lines.push(Line::raw(""));
        let sel = |r: TRow| TIMER_ROWS[ed.row] == r && !ed.editing_label;
        let preset = match ed.preset {
            Some(i) => format!("{} ({})", TIMER_PRESETS[i].0, widgets::fmt_duration_words(TIMER_PRESETS[i].1)),
            None => "Custom".into(),
        };
        lines.push(field("Preset", value(preset, sel(TRow::Preset)), sel(TRow::Preset), true, pal));
        lines.push(field("Hours", value(format!("{:02}", ed.h), sel(TRow::Hours)), sel(TRow::Hours), true, pal));
        lines.push(field("Minutes", value(format!("{:02}", ed.m), sel(TRow::Minutes)), sel(TRow::Minutes), true, pal));
        lines.push(field("Seconds", value(format!("{:02}", ed.s), sel(TRow::Seconds)), sel(TRow::Seconds), true, pal));
        let label_sel = TIMER_ROWS[ed.row] == TRow::Label;
        let placeholder = format!("{} timer", widgets::fmt_duration_words(ed.ms()));
        lines.push(field("Label", text_value(&ed.label, ed.editing_label, &placeholder), label_sel, false, pal));
        let looping = if ed.repeat { "On — restarts each time it ends" } else { "Off" };
        lines.push(field("Loop", value(looping, sel(TRow::Loop)), sel(TRow::Loop), true, pal));
        lines.push(Line::raw(""));
        let labels: Vec<String> = ed
            .buttons()
            .iter()
            .map(|b| match b {
                TBtn::Start => "Start".to_string(),
                TBtn::Save => "Save".to_string(),
                TBtn::Cancel => "Cancel".to_string(),
            })
            .collect();
        let cursor = (TIMER_ROWS[ed.row] == TRow::Buttons).then_some(ed.button);
        lines.push(button_row(&labels, cursor, pal.accent));
        let hint = if ed.editing_label {
            "type a name · Enter done"
        } else if ed.id.is_some() {
            "↑↓ field · ←→ change · +/- 1 min · Enter save"
        } else {
            "↑↓ field · ←→ change · +/- 1 min · Enter start"
        };
        lines.push(Line::raw(""));
        lines.push(Line::from(dim(hint)).centered());
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn render_picker(&self, frame: &mut Frame, area: Rect, purpose: &Pick, query: &str, cursor: usize, pal: &Palette) {
        let title = match purpose {
            Pick::AddCity => "Add a city",
            Pick::Home => "Home city",
        };
        let w = area.width.min(64);
        let h = area.height.min(22);
        let inner = draw_dialog(frame, area, w, h, title, pal.accent);
        if inner.height < 3 {
            return;
        }
        let rows = picker_rows(purpose, query);
        let now = self.now_ms().div_euclid(1000);
        let mut lines = vec![
            Line::from(vec![
                Span::styled(" Search ", Style::default().fg(Color::Black).bg(pal.accent)),
                Span::raw(" "),
                Span::styled(query.to_string(), Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
                Span::styled("▏", Style::default().fg(Color::Yellow)),
                dim(format!("  {} match{}", rows.len(), if rows.len() == 1 { "" } else { "es" })),
            ]),
            Line::raw(""),
        ];
        let list_h = inner.height.saturating_sub(3) as usize;
        let start = if cursor >= list_h { cursor + 1 - list_h } else { 0 };
        let width = inner.width as usize;
        let have: Vec<&str> = self.store.data.cities.iter().map(|s| s.as_str()).collect();
        let home = self.home_city().name;
        if rows.is_empty() {
            lines.push(Line::from(dim("   No city matches — try a country or a zone like “Europe”")));
        }
        for (i, row) in rows.iter().enumerate().skip(start).take(list_h) {
            let selected = i == cursor;
            let (name, right, tag) = match row {
                Some(c) => {
                    let t = DateTime::from_timestamp(now, 0).unwrap_or_default().with_timezone(&c.zone());
                    let right = format!("{:>9}  {:>8}", widgets::fmt_utc_offset(c.offset_secs(now)), widgets::fmt_time(&t, self.store.data.settings.use_24h));
                    let tag = match purpose {
                        Pick::AddCity if have.contains(&c.name) => " ✓",
                        Pick::Home if c.name == home && self.store.data.settings.home_city.is_some() => " ⌂",
                        _ => "",
                    };
                    (format!("{}, {}", c.name, c.country), right, tag)
                }
                None => {
                    let tag = if self.store.data.settings.home_city.is_none() { " ⌂" } else { "" };
                    (format!("Automatic ({})", cities::local_city().name), "system zone".to_string(), tag)
                }
            };
            let left_w = width.saturating_sub(right.chars().count() + 4 + tag.chars().count());
            let left = format!("{:<w$}", widgets::truncate(&name, left_w), w = left_w);
            let style = if selected {
                Style::default().fg(Color::Black).bg(pal.accent).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(TEXT)
            };
            let right_style = if selected { style } else { Style::default().fg(DIM) };
            lines.push(Line::from(vec![
                Span::styled(if selected { " ▸ " } else { "   " }, style),
                Span::styled(left, style),
                Span::styled(tag, if selected { style } else { Style::default().fg(Color::Green) }),
                Span::styled(format!("{} ", right), right_style),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), inner);
        let hint = if self.osk.visible { "keyboard: type · Enter pick · PgUp/PgDn list" } else { "type to search · ↑↓ choose · Enter pick · Esc cancel" };
        frame.render_widget(
            Paragraph::new(Line::from(dim(hint)).centered()),
            Rect { y: inner.bottom() - 1, height: 1, ..inner },
        );
    }

    fn render_help(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let sections: [(&str, &str); 10] = [
            ("Anywhere", "←→ or [ ] switch tab · ? this help · Esc close Clock"),
            ("Clock", "↑↓ or f change face · g digit style · t colour theme · h 12/24-hour · i next info card · Enter menu"),
            ("World", "↑↓ select · Enter menu · n add city · h make home · p meeting planner · J/K reorder · x remove"),
            ("Alarms", "↑↓ select · Space on/off · n new · Enter menu (edit, skip next, duplicate) · x delete"),
            ("Stopwatch", "Enter/Space start & stop · ↓ or l lap · r reset · x export laps (CSV) · ↑ PgUp PgDn scroll"),
            ("Timers", "↑↓ select · Space start/pause · +/- ±1 min · r reset · n new · Enter menu · x delete"),
            ("Focus", "Enter/Space start/pause · ↓ skip to next phase · r reset cycle · t set task"),
            ("Settings", "↑↓ select · Enter change · ←→ or +/- adjust"),
            ("Ringing", "Enter press button · ←→ choose · z snooze · x stop"),
            ("Background", "Alarms and timers ring even while Clock is closed — tuiOS opens it for you."),
        ];
        let w = area.width.min(78);
        let inner = draw_dialog(frame, area, w, area.height.min(24), "Clock help · any key to close", pal.accent);
        // Wrap each description under itself, leaving the section names in their own column
        const INDENT: usize = 12;
        let avail = (inner.width as usize).saturating_sub(INDENT).max(10);
        let mut lines = Vec::new();
        for (name, text) in sections {
            let mut rows: Vec<String> = Vec::new();
            for word in text.split(' ') {
                match rows.last_mut() {
                    Some(row) if row.chars().count() + 1 + word.chars().count() <= avail => {
                        row.push(' ');
                        row.push_str(word);
                    }
                    _ => rows.push(word.to_string()),
                }
            }
            for (i, row) in rows.into_iter().enumerate() {
                let head = if i == 0 { format!(" {:<w$}", name, w = INDENT - 1) } else { " ".repeat(INDENT) };
                lines.push(Line::from(vec![
                    Span::styled(head, Style::default().fg(pal.accent).add_modifier(Modifier::BOLD)),
                    Span::styled(row, Style::default().fg(TEXT)),
                ]));
            }
        }
        frame.render_widget(Paragraph::new(lines), inner);
    }

    /// The ringing alert, drawn on top of everything.
    pub(super) fn render_ring(&self, frame: &mut Frame, area: Rect) {
        let Some(ring) = self.rings.first() else { return };
        let now = self.now_ms();
        let s = &self.store.data.settings;
        let pal = self.palette();
        let base = if ring.kind == RingKind::Focus { FOCUS_RED } else { pal.accent };
        let color = if s.flash && (now / 500) % 2 == 0 { Color::Yellow } else { base };
        let big_h: u16 = if area.height >= 22 { 5 } else if area.height >= 16 { 3 } else { 0 };
        let math_h: u16 = if ring.math.is_some() { 3 } else { 0 };
        let more = self.rings.len() > 1;
        let body = 1 + big_h + 1 + 2 + 1 + 1 + math_h + 1 + 2 + u16::from(more);
        let w = area.width.min(60);
        let title = match ring.kind {
            RingKind::Alarm(_) => "Alarm",
            RingKind::Timer(_) => "Timer",
            RingKind::Focus => "Focus",
        };
        let inner = draw_dialog(frame, area, w, body + 2, title, color);

        let icon = match ring.kind {
            RingKind::Alarm(_) => "♪",
            RingKind::Timer(_) => "◒",
            RingKind::Focus => "●",
        };
        let waves = ["", "(", "((", "((("];
        let step = ((now / 250) % 4) as usize;
        let mut lines = vec![Line::from(Span::styled(
            format!("{} {} {}", waves[step], icon, waves[step].replace('(', ")")),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ))
        .centered()];
        if big_h > 0 {
            let t = self.now_local();
            let (text, ampm) = widgets::clock_digits(t.hour(), t.minute(), 0, s.use_24h, false);
            lines.extend(big_lines(&text, ampm, inner.width, big_h, &pal, s.digits));
        }
        lines.push(Line::raw(""));
        lines.push(
            Line::from(Span::styled(ring.title.clone(), Style::default().fg(Color::White).add_modifier(Modifier::BOLD))).centered(),
        );
        lines.push(Line::from(Span::styled(ring.detail.clone(), Style::default().fg(TEXT))).centered());
        lines.push(Line::raw(""));

        if let Some(math) = &ring.math {
            lines.push(
                Line::from(vec![
                    dim("Solve to stop:  "),
                    Span::styled(math.question.clone(), Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
                ])
                .centered(),
            );
            lines.push(Line::raw(""));
            let opts: Vec<String> = math.options.iter().map(|o| o.to_string()).collect();
            lines.push(button_row(&opts, Some(math.cursor), color));
            let note = if ring.wrong > 0 {
                Span::styled(
                    format!("Not quite — here's a new one ({} wrong)", ring.wrong),
                    Style::default().fg(Color::LightRed),
                )
            } else {
                dim("←→ choose · Enter answer · Esc back")
            };
            lines.push(Line::from(note).centered());
        } else {
            let buttons = self.ring_buttons(ring);
            let labels: Vec<String> = buttons.iter().map(|b| self.ring_button_label(ring, *b)).collect();
            lines.push(button_row(&labels, Some(ring.cursor.min(labels.len() - 1)), color));
        }
        lines.push(Line::raw(""));
        let ringing = now - ring.started;
        let left = (s.ring_minutes.max(1) as i64 * 60_000 - ringing).max(0);
        lines.push(
            Line::from(dim(format!(
                "ringing for {} · stops by itself in {}",
                widgets::fmt_countdown(ringing),
                widgets::fmt_countdown(left)
            )))
            .centered(),
        );
        let keys = match ring.kind {
            RingKind::Alarm(_) if ring.math.is_none() => "Enter select · z snooze · x stop",
            _ if ring.math.is_some() => "",
            _ => "Enter select · x stop",
        };
        lines.push(Line::from(dim(keys)).centered());
        if more {
            lines.push(
                Line::from(Span::styled(
                    format!("+{} more ringing", self.rings.len() - 1),
                    Style::default().fg(Color::Yellow),
                ))
                .centered(),
            );
        }
        frame.render_widget(Paragraph::new(lines), inner);
    }
}

#[cfg(test)]
impl super::Math {
    pub(crate) fn correct(&self) -> i64 {
        self.options[self.answer]
    }
}
