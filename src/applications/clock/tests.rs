use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, buffer::Buffer, style::Style, Terminal};

use super::alarm::{Alarm, Challenge};
use super::model::{ClockData, Store};
use super::timing::{Timer, TimerState};
use super::*;

/// Wednesday 15 January 2025, 07:59:30 local time.
fn start_ms() -> i64 {
    Local.with_ymd_and_hms(2025, 1, 15, 7, 59, 30).single().expect("valid local time").timestamp_millis()
}

/// A data file in its own temporary directory, removed when the test ends.
struct TempFile(PathBuf);

impl TempFile {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn temp_path(name: &str) -> TempFile {
    let dir = std::env::temp_dir().join(format!("tuios-clock-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    TempFile(dir.join("clock.json"))
}

fn temp_app(name: &str) -> (ClockApp, TempFile) {
    let file = temp_path(name);
    let mut app = ClockApp::with_store(Store::load_from(file.path().to_path_buf()));
    app.osk_enabled = false;
    app.rng = 42;
    app.fake_now = Some(start_ms());
    (app, file)
}

fn press(app: &mut ClockApp, code: KeyCode) -> ClockKeyResult {
    app.handle_key_event(KeyEvent::new(code, KeyModifiers::NONE))
}

fn type_str(app: &mut ClockApp, s: &str) {
    for c in s.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn advance(app: &mut ClockApp, ms: i64) {
    app.fake_now = app.fake_now.map(|t| t + ms);
}

fn text(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn draw(app: &mut ClockApp, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).expect("terminal");
    term.draw(|f| app.render(f, f.area(), Style::default())).expect("draw");
    text(term.backend().buffer())
}

/// An app with something in every tab.
fn busy_app(name: &str) -> (ClockApp, TempFile) {
    let (mut app, file) = temp_app(name);
    let now = app.now_ms();
    let d = &mut app.store.data;
    let mut a = Alarm::new(1, 8, 0);
    a.label = "Wake up".into();
    a.arm(now / 1000);
    d.alarms.push(a);
    let mut b = Alarm::new(2, 6, 30);
    b.days = alarm::WEEKDAYS;
    b.challenge = Challenge::Math;
    b.arm(now / 1000);
    d.alarms.push(b);
    let mut t = Timer::new(3, "Tea", 3 * 60_000);
    t.start(now - 60_000);
    d.timers.push(t);
    d.timers.push(Timer::new(4, "", 10 * 60_000));
    d.stopwatch.toggle(now - 95_000);
    d.stopwatch.laps = vec![30_000, 58_000, 91_000];
    d.focus.history.push(timing::DayStat { date: "2025-01-14".into(), sessions: 3, minutes: 75 });
    d.focus.toggle(now - 5 * 60_000);
    (app, file)
}

#[test]
fn every_tab_and_dialog_renders_at_any_size() {
    let (mut app, _file) = busy_app("render");
    let sizes = [(160, 50), (120, 40), (80, 24), (60, 18), (40, 12), (24, 8), (10, 4), (3, 2)];
    for tab in TABS {
        app.tab = tab;
        for (w, h) in sizes {
            draw(&mut app, w, h);
        }
        let screen = draw(&mut app, 100, 30);
        assert!(screen.contains(tab.label()), "{:?} tab shows its name:\n{}", tab, screen);
    }

    // Dialogs on top of a tab
    app.tab = Tab::Alarms;
    let overlays: Vec<Box<dyn Fn(&mut ClockApp)>> = vec![
        Box::new(|a| a.run(Act::Help)),
        Box::new(|a| a.run(Act::NewAlarm)),
        Box::new(|a| a.run(Act::EditAlarm(2))),
        Box::new(|a| a.run(Act::NewTimer)),
        Box::new(|a| a.run(Act::EditTimer(3))),
        Box::new(|a| a.open_picker(Pick::AddCity)),
        Box::new(|a| a.open_picker(Pick::Home)),
        Box::new(|a| a.run(Act::FocusTask)),
        Box::new(|a| a.run(Act::DeleteAlarm(1))),
        Box::new(|a| {
            a.tab = Tab::Alarms;
            a.alarm_cursor = 0;
            press(a, KeyCode::Enter);
        }),
    ];
    for open in &overlays {
        app.overlay = Overlay::None;
        open(&mut app);
        assert!(!matches!(app.overlay, Overlay::None));
        for (w, h) in sizes {
            draw(&mut app, w, h);
        }
    }

    // The ringing screen, plain and with the math puzzle
    app.overlay = Overlay::None;
    app.rings.push(Ring::new(RingKind::Alarm(2), "Gym", "06:30 · Weekdays", app.now_ms()));
    for (w, h) in sizes {
        draw(&mut app, w, h);
    }
    assert!(draw(&mut app, 80, 24).contains("Gym"));
    press(&mut app, KeyCode::Char('x'));
    assert!(app.rings[0].math.is_some(), "math alarms ask a question before stopping");
    for (w, h) in sizes {
        draw(&mut app, w, h);
    }
    assert!(draw(&mut app, 80, 24).contains(&app.rings[0].math.as_ref().map(|m| m.question.clone()).unwrap_or_default()));
}

#[test]
fn creating_an_alarm_with_the_editor_saves_and_schedules_it() {
    let (mut app, file) = temp_app("new-alarm");
    app.tab = Tab::Alarms;
    press(&mut app, KeyCode::Char('n'));
    let Overlay::AlarmEditor(ed) = &app.overlay else { panic!("editor opens") };
    assert_eq!((ed.hour, ed.minute), (8, 0), "starts at the next quarter hour");

    press(&mut app, KeyCode::Right); // hour → 9
    press(&mut app, KeyCode::Down); // minute row
    press(&mut app, KeyCode::Char('+')); // +5 min
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.overlay, Overlay::None), "Enter saves from any value row");

    let a = &app.store.data.alarms[0];
    assert_eq!((a.hour, a.minute, a.enabled), (9, 5, true));
    let expected = Local.with_ymd_and_hms(2025, 1, 15, 9, 5, 0).single().map(|t| t.timestamp());
    assert_eq!(a.effective_ring(), expected);
    let saved = std::fs::read_to_string(file.path()).expect("saved to disk");
    assert!(saved.contains("\"alarms\""));
    assert!(draw(&mut app, 100, 30).contains("09:05"));
}

#[test]
fn an_alarm_rings_snoozes_and_stops() {
    let (mut app, _file) = temp_app("ring");
    app.tab = Tab::Alarms;
    press(&mut app, KeyCode::Char('n'));
    press(&mut app, KeyCode::Enter); // 08:00

    assert!(app.tick().is_empty(), "not yet");
    advance(&mut app, 31_000);
    let notices = app.tick();
    assert!(notices.iter().any(|n| n.attention && n.text.contains("Alarm")), "{:?}", notices);
    assert!(app.is_ringing());
    assert!(app.tick().is_empty(), "rings once per occurrence");

    // Snooze: rings again 9 minutes later
    press(&mut app, KeyCode::Char('z'));
    assert!(!app.is_ringing());
    let snoozed = app.store.data.alarms[0].snoozed_until.expect("snoozed");
    assert_eq!(snoozed, app.now_ms() / 1000 + 9 * 60);
    advance(&mut app, 9 * 60_000);
    assert!(app.tick().iter().any(|n| n.attention));

    // Stop: a one-off alarm then switches itself off
    press(&mut app, KeyCode::Char('x'));
    assert!(!app.is_ringing());
    assert_eq!(app.store.data.alarms[0].effective_ring(), None);
    assert_eq!(press(&mut app, KeyCode::Esc), ClockKeyResult::Close, "Esc on a tab leaves the app");
}

#[test]
fn a_math_alarm_only_stops_with_the_right_answer() {
    let (mut app, _file) = temp_app("math");
    let mut a = Alarm::new(1, 8, 0);
    a.challenge = Challenge::Math;
    a.arm(app.now_ms() / 1000);
    app.store.data.alarms.push(a);
    advance(&mut app, 30_000);
    app.tick();
    assert!(app.is_ringing());

    press(&mut app, KeyCode::Char('x'));
    let (answer, cursor) = {
        let m = app.rings[0].math.as_ref().expect("question");
        (m.answer, m.cursor)
    };
    // Pick a wrong answer first
    let wrong = (answer + 1) % 4;
    for _ in 0..((wrong + 4 - cursor) % 4) {
        press(&mut app, KeyCode::Right);
    }
    press(&mut app, KeyCode::Enter);
    assert!(app.is_ringing(), "wrong answers don't stop it");
    assert_eq!(app.rings[0].wrong, 1);

    let (answer, cursor) = {
        let m = app.rings[0].math.as_ref().expect("a fresh question");
        assert_eq!(m.options[m.answer], m.correct());
        (m.answer, m.cursor)
    };
    for _ in 0..((answer + 4 - cursor) % 4) {
        press(&mut app, KeyCode::Right);
    }
    press(&mut app, KeyCode::Enter);
    assert!(!app.is_ringing());
}

#[test]
fn a_timer_counts_down_rings_and_can_be_extended() {
    let (mut app, _file) = temp_app("timer");
    app.tab = Tab::Timers;
    press(&mut app, KeyCode::Char('n'));
    assert!(matches!(app.overlay, Overlay::TimerEditor(_)));
    press(&mut app, KeyCode::Enter); // Start the default 5 minutes
    assert!(matches!(app.overlay, Overlay::None));
    let t = &app.store.data.timers[0];
    assert!(t.state.is_running());
    assert_eq!(t.remaining(app.now_ms()), 5 * 60_000);

    // Pause, resume and add a minute
    press(&mut app, KeyCode::Char(' '));
    assert!(matches!(app.store.data.timers[0].state, TimerState::Paused { .. }));
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char('+'));
    assert_eq!(app.store.data.timers[0].remaining(app.now_ms()), 6 * 60_000);

    advance(&mut app, 6 * 60_000);
    let notices = app.tick();
    assert!(notices.iter().any(|n| n.attention && n.text.contains("Time's up")), "{:?}", notices);
    assert!(draw(&mut app, 80, 24).contains("5 min timer"));

    // "+1 min" on the ring screen keeps it going
    let buttons = app.ring_buttons(&app.rings[0]);
    let add = buttons.iter().position(|b| *b == RingBtn::AddMinute).expect("+1 min button");
    for _ in 0..add {
        press(&mut app, KeyCode::Right);
    }
    press(&mut app, KeyCode::Enter);
    assert!(!app.is_ringing());
    assert_eq!(app.store.data.timers[0].remaining(app.now_ms()), 60_000);
}

#[test]
fn the_stopwatch_records_laps() {
    let (mut app, _file) = temp_app("stopwatch");
    app.tab = Tab::Stopwatch;
    press(&mut app, KeyCode::Enter);
    advance(&mut app, 1_500);
    press(&mut app, KeyCode::Down);
    advance(&mut app, 2_000);
    press(&mut app, KeyCode::Char('l'));
    advance(&mut app, 1_000);
    press(&mut app, KeyCode::Char('l'));
    press(&mut app, KeyCode::Enter);
    let sw = &app.store.data.stopwatch;
    assert!(!sw.running());
    assert_eq!(sw.laps, vec![1_500, 3_500, 4_500]);
    let screen = draw(&mut app, 120, 40);
    assert!(screen.contains("best") && screen.contains("worst"), "{}", screen);

    press(&mut app, KeyCode::Down); // stopped: ↓ resets
    assert!(app.store.data.stopwatch.is_pristine());
}

#[test]
fn a_focus_session_is_recorded_when_it_completes() {
    let (mut app, _file) = temp_app("focus");
    app.tab = Tab::Focus;
    press(&mut app, KeyCode::Enter);
    advance(&mut app, 25 * 60_000);
    let notices = app.tick();
    assert!(notices.iter().any(|n| n.attention && n.text.contains("Focus session complete")), "{:?}", notices);
    let f = &app.store.data.focus;
    assert_eq!(f.phase, timing::Phase::ShortBreak);
    assert_eq!(f.day("2025-01-15").map(|d| (d.sessions, d.minutes)), Some((1, 25)));

    press(&mut app, KeyCode::Enter); // "Start break"
    assert!(!app.is_ringing());
    assert!(app.store.data.focus.state.is_running());
    assert!(draw(&mut app, 120, 40).contains("Short break"));
}

#[test]
fn settings_change_live_and_the_test_ring_works() {
    let (mut app, file) = temp_app("settings");
    app.tab = Tab::Settings;
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down); // Colour theme
    press(&mut app, KeyCode::Enter);
    assert!(app.settings_editing);
    assert_eq!(press(&mut app, KeyCode::Right), ClockKeyResult::Handled, "←/→ change the value, not the tab");
    assert_eq!(app.tab, Tab::Settings);
    assert_eq!(app.store.data.settings.theme, model::Theme::Amber);
    press(&mut app, KeyCode::Esc);
    assert!(!app.settings_editing);
    assert!(std::fs::read_to_string(file.path()).unwrap_or_default().contains("amber"));

    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Enter);
    assert!(app.is_ringing(), "test ring");
    press(&mut app, KeyCode::Char('x'));
    assert!(!app.is_ringing());
}

#[test]
fn cities_are_added_from_the_picker() {
    let (mut app, _file) = temp_app("world");
    app.tab = Tab::World;
    press(&mut app, KeyCode::Char('n'));
    assert!(app.captures_text(), "typing goes to the search box");
    type_str(&mut app, "nairo");
    press(&mut app, KeyCode::Enter);
    assert!(app.store.data.cities.iter().any(|c| c == "Nairobi"));
    let screen = draw(&mut app, 120, 40);
    assert!(screen.contains("Nairobi"), "{}", screen);
}

#[test]
fn the_watcher_spots_due_events_in_the_file() {
    let file = temp_path("watcher");
    let path = file.path().to_path_buf();
    let mut store = Store::load_from(path.clone());
    let now = model::now_ms();
    let mut t = Timer::new(1, "Eggs", 60_000);
    t.state = TimerState::Running { ends_at: now - 1_000 };
    store.data.timers.push(t);
    store.save().expect("save");
    assert!(Watcher::at(path.clone()).due());

    store.data.timers[0].state = TimerState::Running { ends_at: now - model::GRACE_MS - 60_000 };
    store.save().expect("save");
    assert!(!Watcher::at(path.clone()).due(), "long-missed events don't launch Clock");

    store.data = ClockData::default();
    store.save().expect("save");
    assert!(!Watcher::at(path).due());
    assert!(!Watcher::at(PathBuf::new()).due(), "no file, nothing due");
}
