//! Touchscreen settings.

use ratatui::{
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};
use serde_json::Value;

use crate::settings::persistence;
use crate::task_manager::config::choice;
use crate::touch::config as tc;

use super::{cycle_option, hit_row};

#[derive(Clone, Copy, PartialEq)]
enum Row {
    Mode,
    Tap,
    Confirm,
    Swipe,
    Speed,
    OpenOnStart,
    Bar,
    HomeButton,
    BarPosition,
    BarHeight,
    AppsButton,
    Arrows,
    KeyboardButton,
    AutoKeyboard,
}

enum Kind {
    Cycle { key: &'static str, options: &'static [&'static str], default: &'static str },
    Toggle { key: &'static str, default: bool },
}

fn rows(settings: &Value) -> Vec<Row> {
    let mut rows = vec![Row::Mode, Row::Tap, Row::Confirm, Row::Swipe, Row::Speed];
    if tc::has_soft_keyboard() {
        rows.push(Row::AutoKeyboard);
    }
    rows.push(Row::OpenOnStart);
    rows.push(Row::Bar);
    if persistence::get_bool(settings, tc::KEY_BAR, true) {
        rows.extend([Row::HomeButton, Row::BarPosition, Row::BarHeight, Row::AppsButton, Row::Arrows]);
        if tc::has_soft_keyboard() {
            rows.push(Row::KeyboardButton);
        }
    }
    rows
}

fn spec(row: Row) -> (&'static str, Kind, &'static str) {
    let cycle = |key, options: &'static [&'static str]| Kind::Cycle { key, options, default: options[0] };
    match row {
        Row::Mode => (
            "Touch",
            cycle(tc::KEY_MODE, tc::MODES),
            "Auto: on for Android and the Raspberry Pi. When off, you need a keyboard to turn it back on.",
        ),
        Row::Tap => (
            "Tapping a List",
            cycle(tc::KEY_TAP, tc::TAPS),
            "Select First: one tap highlights a row and a second opens it. Safer with small text.",
        ),
        Row::Confirm => (
            "Confirm Risky Taps",
            Kind::Toggle { key: tc::KEY_CONFIRM, default: true },
            "Ask before a tap quits an app, shuts down tuiOS or resets your settings.",
        ),
        Row::Swipe => (
            "Swipe Direction",
            cycle(tc::KEY_SWIPE, tc::SWIPES),
            "Natural: the content follows your finger.",
        ),
        Row::Speed => (
            "Scroll Speed",
            Kind::Cycle { key: tc::KEY_SPEED, options: tc::SPEEDS, default: "Normal" },
            "How far lists and pages move for each swipe.",
        ),
        Row::OpenOnStart => (
            "Start on Touchscreen Page",
            Kind::Toggle { key: tc::KEY_OPEN_ON_START, default: false },
            "Open the Touchscreen page when tuiOS starts, instead of the dashboard.",
        ),
        Row::Bar => (
            "Touch Bar",
            Kind::Toggle { key: tc::KEY_BAR, default: true },
            "Back, Home and Apps buttons. When off, pages show a small Back button at the top instead.",
        ),
        Row::HomeButton => (
            "  Home Button",
            cycle(tc::KEY_HOME_BUTTON, tc::HOME_BUTTONS),
            "What Home opens. The Touchscreen page has every app on it, and the dashboards under System.",
        ),
        Row::BarPosition => (
            "  Position",
            cycle(tc::KEY_BAR_POSITION, tc::BAR_POSITIONS),
            "Draw the touch bar along the bottom or the top of the screen.",
        ),
        Row::BarHeight => (
            "  Height",
            cycle(tc::KEY_BAR_HEIGHT, tc::BAR_HEIGHTS),
            "Taller is easier to hit. Auto picks a height to suit your screen.",
        ),
        Row::AppsButton => (
            "  Apps Button",
            cycle(tc::KEY_APPS_BUTTON, tc::APPS_BUTTONS),
            "Switch between and quit running apps, or open the Apps menu to launch one.",
        ),
        Row::Arrows => (
            "  Arrow Keys",
            cycle(tc::KEY_ARROWS, tc::ARROWS),
            "When Needed: shown for apps that can't be tapped, such as Notes, Clock and many games.",
        ),
        Row::KeyboardButton => (
            "  Keyboard Button",
            Kind::Toggle { key: tc::KEY_KEYBOARD_BUTTON, default: true },
            "Opens Android's keyboard: tap the button, then tap anywhere on the screen.",
        ),
        Row::AutoKeyboard => (
            "Keyboard for Text Fields",
            Kind::Toggle { key: tc::KEY_AUTO_KEYBOARD, default: true },
            "After tapping a search box, a second tap opens Android's keyboard.",
        ),
    }
}

fn value(row: Row, s: &Value) -> String {
    match spec(row).1 {
        Kind::Cycle { key, options, default } => {
            let value = choice(s, key, options, default);
            if row == Row::Mode && value == "Auto" {
                format!("Auto ({})", if tc::touch_device() { "on" } else { "off" })
            } else {
                value
            }
        }
        Kind::Toggle { key, default } => if persistence::get_bool(s, key, default) { "Enabled".into() } else { "Disabled".into() },
    }
}

fn row_at(cursor: usize) -> Option<Row> {
    rows(&persistence::load()).get(cursor).copied()
}

const LABEL_W: usize = 26;

pub fn render(frame: &mut Frame, area: Rect, cursor: usize, editing: bool) {
    let settings = persistence::load();
    let rows = rows(&settings);
    let mut lines: Vec<Line> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if *row == Row::Bar {
            lines.push(Line::from(""));
        }
        let (label, kind, _) = spec(*row);
        let value = value(*row, &settings);
        let active = i == cursor;
        let prefix = if active { "  » " } else { "    " };
        let style = if active {
            Style::default().fg(Color::Black).bg(Color::Cyan)
        } else {
            Style::default().fg(Color::White)
        };
        let changing = active && editing && matches!(kind, Kind::Cycle { .. });
        hit_row(area, lines.len(), i, changing.then_some(LABEL_W));
        let label = Span::styled(format!("{}{:<LABEL_W$}", prefix, label), style);
        lines.push(if changing {
            Line::from(vec![
                label,
                Span::styled("  ◄ ", Style::default().fg(Color::Yellow)),
                Span::styled(value, Style::default().fg(Color::White)),
                Span::styled(" ►", Style::default().fg(Color::Yellow)),
            ])
        } else {
            Line::from(vec![label, Span::styled(format!("  {}", value), style)])
        });
    }
    if let Some(row) = rows.get(cursor) {
        lines.push(Line::from(""));
        let width = (area.width as usize).saturating_sub(6);
        for hint in crate::app_store::page::wrap_text(spec(*row).2, width) {
            lines.push(Line::from(Span::styled(format!("    {}", hint), Style::default().fg(Color::DarkGray))));
        }
    }
    frame.render_widget(Paragraph::new(lines), area);
}

pub fn item_count() -> usize {
    rows(&persistence::load()).len()
}

pub fn is_edit_mode_item(cursor: usize) -> bool {
    row_at(cursor).is_some_and(|row| matches!(spec(row).1, Kind::Cycle { .. }))
}

pub fn handle_cycle(cursor: usize, forward: bool) {
    let Some(row) = row_at(cursor) else { return };
    let (label, kind, _) = spec(row);
    if let Kind::Cycle { key, options, default } = kind {
        let mut settings = persistence::load();
        let current = choice(&settings, key, options, default);
        let next = cycle_option(&mut settings, key, options, &current, forward);
        persistence::save(&settings);
        crate::utilities::logging::settings(&format!("Touchscreen: {} set to {}", label.trim(), next));
    }
}

pub fn handle_enter(cursor: usize) {
    let Some(row) = row_at(cursor) else { return };
    let (label, kind, _) = spec(row);
    if let Kind::Toggle { key, default } = kind {
        let mut settings = persistence::load();
        let on = !persistence::get_bool(&settings, key, default);
        persistence::set(&mut settings, key, Value::Bool(on));
        persistence::save(&settings);
        crate::utilities::logging::settings(&format!(
            "Touchscreen: {} {}",
            label.trim(),
            if on { "enabled" } else { "disabled" }
        ));
    }
}
