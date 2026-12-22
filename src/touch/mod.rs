//! Touchscreen support.
//!
//! Terminals report a finger as a mouse, so touch works anywhere a terminal does: the Pi
//! desktop, Termux, or over SSH. [`hits`] records what each frame drew and where,
//! [`gesture`] turns mouse reports into taps and swipes, and `tuios::touch_input` acts on
//! them, mostly by moving a cursor and replaying the key that does the job.

pub mod bar;
pub mod config;
pub mod gesture;
pub mod hits;

use std::io::Write;
use std::time::{Duration, Instant};

use crossterm::event::{DisableMouseCapture, KeyEvent};
use crossterm::execute;
use ratatui::{
    layout::{Margin, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
    Frame,
};

use crate::task_manager::state::TmAction;
use crate::tuios::sessions::SessionId;

use bar::BarButton;
use config::Config;
use hits::Target;

/// How long a bar button stays lit after a tap.
const PRESS_FLASH: Duration = Duration::from_millis(180);
/// How long Termux is given to open its keyboard.
const KEYBOARD_WAIT: Duration = Duration::from_secs(5);

/// What a confirmed risky tap does.
#[derive(Debug, Clone, PartialEq)]
pub enum Risky {
    /// Press a key on whatever is selected behind the dialog.
    Press(KeyEvent),
    /// A navbar action, such as "system:shutdown".
    Nav(String),
    Close(SessionId),
    CloseAll,
    Session(TmAction, SessionId),
    /// Put the Touchscreen page back to its original layout.
    ResetTiles,
}

#[derive(Debug, Clone)]
pub struct Confirm {
    pub question: String,
    /// Label of the button that goes ahead.
    pub yes: String,
    pub action: Risky,
    /// 0 = Cancel, 1 = go ahead.
    pub cursor: usize,
}

#[derive(Debug, Clone, Default)]
pub struct TouchState {
    pub cfg: Config,
    pub gestures: gesture::Recogniser,
    pub confirm: Option<Confirm>,
    /// Part of a scroll too small to move a row yet.
    pub remainder: i32,
    /// A press being passed on to an embedded app, with the screen area it belongs to.
    pub app_press: Option<Rect>,
    captured: bool,
    pressed: Option<(BarButton, Instant)>,
    keyboard_until: Option<Instant>,
}

impl TouchState {
    /// Re-read the settings and switch the terminal's mouse reports to match.
    pub fn refresh(&mut self, out: &mut impl Write) {
        self.cfg = config::load();
        self.sync(out);
    }

    fn sync(&mut self, out: &mut impl Write) {
        if self.keyboard_until.is_some_and(|t| Instant::now() >= t) {
            self.keyboard_until = None;
        }
        let want = self.cfg.on && self.keyboard_until.is_none();
        if want != self.captured {
            set_capture(out, want);
            self.captured = want;
        }
    }

    /// Stop mouse reports before something else takes over the terminal.
    pub fn release(&mut self, out: &mut impl Write) {
        if self.captured {
            set_capture(out, false);
            self.captured = false;
        }
        self.app_press = None;
        self.gestures = Default::default();
    }

    /// Termux only opens Android's keyboard for taps no app has claimed, so let the next
    /// one through to it.
    pub fn open_keyboard(&mut self) {
        self.keyboard_until = Some(Instant::now() + KEYBOARD_WAIT);
    }

    /// The keyboard is up (the screen changed size, or a key arrived).
    pub fn keyboard_opened(&mut self) {
        self.keyboard_until = None;
    }

    pub fn press(&mut self, button: BarButton) {
        self.pressed = Some((button, Instant::now()));
    }

    pub fn pressed(&self) -> Option<BarButton> {
        self.pressed.filter(|(_, at)| at.elapsed() < PRESS_FLASH).map(|(b, _)| b)
    }
}

fn set_capture(out: &mut impl Write, on: bool) {
    let result = if !on {
        execute!(out, DisableMouseCapture)
    } else if cfg!(windows) {
        execute!(out, crossterm::event::EnableMouseCapture)
    } else {
        // Presses, drags and the wheel. EnableMouseCapture would also report every pointer
        // movement, and each report redraws the screen.
        out.write_all(b"\x1b[?1000h\x1b[?1002h\x1b[?1006h").and_then(|_| out.flush())
    };
    if let Err(e) = result {
        crate::utilities::logging::warn(&format!("Touch: could not switch mouse reports: {}", e));
    }
}

/// "Are you sure?" for taps that would lose something.
pub fn render_confirm(frame: &mut Frame, area: Rect, confirm: &Confirm) {
    let yes = format!("  {}  ", confirm.yes);
    let width = (confirm.question.chars().count().max(yes.chars().count() + 16) as u16 + 6).min(area.width);
    let height = 7.min(area.height);
    let rect = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    };
    hits::dialog(area, rect);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Are you sure? ")
        .style(Style::default().fg(Color::Yellow).bg(Color::Black));
    frame.render_widget(block, rect);
    let inner = rect.inner(Margin { horizontal: 2, vertical: 1 });
    let style = |on: bool| {
        if on {
            Style::default().fg(Color::Black).bg(Color::Yellow)
        } else {
            Style::default().fg(Color::White).bg(Color::Indexed(238))
        }
    };
    let buttons = vec![
        Span::styled("  Cancel  ", style(confirm.cursor == 0)),
        Span::raw("    "),
        Span::styled(yes, style(confirm.cursor == 1)),
    ];
    hits::spans(inner, 3, &buttons, |i| match i {
        0 => Some(Target::Confirm(false)),
        2 => Some(Target::Confirm(true)),
        _ => None,
    });
    let lines = vec![
        Line::default(),
        Line::from(Span::styled(confirm.question.clone(), Style::default().fg(Color::White))),
        Line::default(),
        Line::from(buttons),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(state: &mut TouchState) -> String {
        let mut out = Vec::new();
        state.sync(&mut out);
        String::from_utf8(out).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn mouse_reports_pause_while_the_android_keyboard_opens() {
        let mut state = TouchState { cfg: Config { on: true, ..Config::default() }, ..Default::default() };
        assert!(sent(&mut state).contains("?1000h"));
        assert_eq!(sent(&mut state), "", "nothing to change");
        state.open_keyboard();
        assert!(sent(&mut state).contains("?1000l"));
        assert_eq!(sent(&mut state), "");
        state.keyboard_opened();
        assert!(sent(&mut state).contains("?1000h"));

        state.cfg.on = false;
        assert!(sent(&mut state).contains("?1000l"), "switched off in Settings");
    }
}
