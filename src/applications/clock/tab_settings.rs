//! Clock — the Settings tab.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;

use super::faces::{self, FaceCtx};
use super::widgets::{self, dim, Palette, DIM, TEXT};
use super::{nav_of, ClockApp, ClockKeyResult, ConfirmPurpose, Nav, Overlay, Pick, Ring, RingKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SRow {
    Face,
    Digits,
    Theme,
    Hours,
    Seconds,
    Home,
    Bell,
    Flash,
    RingFor,
    Snooze,
    FocusLen,
    ShortLen,
    LongLen,
    LongEvery,
    AutoStart,
    ResetStats,
    TestRing,
}

const ROWS: [SRow; 17] = [
    SRow::Face,
    SRow::Digits,
    SRow::Theme,
    SRow::Hours,
    SRow::Seconds,
    SRow::Home,
    SRow::Bell,
    SRow::Flash,
    SRow::RingFor,
    SRow::Snooze,
    SRow::FocusLen,
    SRow::ShortLen,
    SRow::LongLen,
    SRow::LongEvery,
    SRow::AutoStart,
    SRow::ResetStats,
    SRow::TestRing,
];

/// Section heading shown above a row, if it starts one.
fn section(row: SRow) -> Option<&'static str> {
    match row {
        SRow::Face => Some("Clock display"),
        SRow::Bell => Some("Ringing"),
        SRow::FocusLen => Some("Focus"),
        SRow::ResetStats => Some("Maintenance"),
        _ => None,
    }
}

enum Kind {
    Toggle,
    Choice,
    Action,
}

impl SRow {
    fn label(self) -> &'static str {
        match self {
            SRow::Face => "Clock face",
            SRow::Digits => "Digit style",
            SRow::Theme => "Colour theme",
            SRow::Hours => "24-hour time",
            SRow::Seconds => "Show seconds",
            SRow::Home => "Home city",
            SRow::Bell => "Terminal bell",
            SRow::Flash => "Flash when ringing",
            SRow::RingFor => "Ring for",
            SRow::Snooze => "Default snooze",
            SRow::FocusLen => "Focus session",
            SRow::ShortLen => "Short break",
            SRow::LongLen => "Long break",
            SRow::LongEvery => "Long break every",
            SRow::AutoStart => "Auto-start next phase",
            SRow::ResetStats => "Clear focus statistics…",
            SRow::TestRing => "Test the ringer",
        }
    }

    fn kind(self) -> Kind {
        match self {
            SRow::Hours | SRow::Seconds | SRow::Bell | SRow::Flash | SRow::AutoStart => Kind::Toggle,
            SRow::Home | SRow::ResetStats | SRow::TestRing => Kind::Action,
            _ => Kind::Choice,
        }
    }

    fn help(self) -> &'static str {
        match self {
            SRow::Face => "Digital, analog, binary or a word clock. ↑/↓ on the Clock tab cycles faces too.",
            SRow::Digits => "How big digits are drawn everywhere: solid blocks, a retro LCD with faint unlit segments, or a dot matrix.",
            SRow::Theme => "Colours for the digits, rings and highlights. Rainbow slowly drifts through the spectrum.",
            SRow::Hours => "Show times as 14:30 instead of 2:30 PM.",
            SRow::Seconds => "Show seconds on the main clock face.",
            SRow::Home => "Used for sunrise, sunset and the moon, and as the reference row in the world clock. Automatic follows the system time zone.",
            SRow::Bell => "Beep the terminal while something is ringing (many terminals flash or play a sound).",
            SRow::Flash => "Flash the border of the ringing screen so you notice it from across the room.",
            SRow::RingFor => "Stop ringing automatically after this long if nobody answers.",
            SRow::Snooze => "Snooze length for new alarms (each alarm can override it in its editor).",
            SRow::FocusLen => "Length of one focus (Pomodoro) session.",
            SRow::ShortLen => "Break after each focus session.",
            SRow::LongLen => "Longer break after a full cycle of sessions.",
            SRow::LongEvery => "How many focus sessions make up a cycle before the long break.",
            SRow::AutoStart => "Begin the next phase as soon as one finishes, instead of waiting for you.",
            SRow::ResetStats => "Forget the focus history (sessions, minutes and streak). Alarms and timers are kept.",
            SRow::TestRing => "Ring right now so you can check the bell and flash. Alarms ring even when Clock is closed — tuiOS opens it for you.",
        }
    }
}

impl ClockApp {
    fn settings_row(&self) -> SRow {
        ROWS[self.settings_cursor.min(ROWS.len() - 1)]
    }

    fn settings_value(&self, row: SRow) -> String {
        let s = &self.store.data.settings;
        let f = &self.store.data.focus;
        let mins = |m: u32| format!("{} min", m);
        match row {
            SRow::Face => s.face.label().into(),
            SRow::Digits => s.digits.label().into(),
            SRow::Theme => s.theme.label().into(),
            SRow::Hours => on_off(s.use_24h),
            SRow::Seconds => on_off(s.show_seconds),
            SRow::Home => match &s.home_city {
                Some(_) => self.home_city().name.to_string(),
                None => format!("Automatic ({})", self.home_city().name),
            },
            SRow::Bell => on_off(s.bell),
            SRow::Flash => on_off(s.flash),
            SRow::RingFor => mins(s.ring_minutes),
            SRow::Snooze => mins(s.snooze_minutes),
            SRow::FocusLen => mins(f.focus_min),
            SRow::ShortLen => mins(f.short_min),
            SRow::LongLen => mins(f.long_min),
            SRow::LongEvery => format!("{} sessions", f.long_every),
            SRow::AutoStart => on_off(f.auto_start),
            SRow::ResetStats => {
                let n: u32 = f.history.iter().map(|d| d.sessions).sum();
                format!("{} session{} recorded", n, if n == 1 { "" } else { "s" })
            }
            SRow::TestRing => String::new(),
        }
    }

    /// Change a setting by one step in `dir` (±1). Returns false for rows that can't be stepped.
    fn adjust_setting(&mut self, row: SRow, dir: i32) -> bool {
        let step = |v: &mut u32, by: u32, lo: u32, hi: u32| {
            let nv = if dir > 0 { v.saturating_add(by) } else { v.saturating_sub(by) };
            *v = nv.clamp(lo, hi);
        };
        let d = &mut self.store.data;
        let s = &mut d.settings;
        let f = &mut d.focus;
        match row {
            SRow::Face => s.face = if dir > 0 { s.face.next() } else { s.face.prev() },
            SRow::Digits => s.digits = if dir > 0 { s.digits.next() } else { s.digits.prev() },
            SRow::Theme => s.theme = if dir > 0 { s.theme.next() } else { s.theme.prev() },
            SRow::Hours => s.use_24h = !s.use_24h,
            SRow::Seconds => s.show_seconds = !s.show_seconds,
            SRow::Bell => s.bell = !s.bell,
            SRow::Flash => s.flash = !s.flash,
            SRow::RingFor => step(&mut s.ring_minutes, 1, 1, 30),
            SRow::Snooze => step(&mut s.snooze_minutes, 1, 1, 30),
            SRow::FocusLen => step(&mut f.focus_min, 5, 5, 120),
            SRow::ShortLen => step(&mut f.short_min, 1, 1, 30),
            SRow::LongLen => step(&mut f.long_min, 5, 5, 60),
            SRow::LongEvery => step(&mut f.long_every, 1, 2, 8),
            SRow::AutoStart => f.auto_start = !f.auto_start,
            SRow::Home | SRow::ResetStats | SRow::TestRing => return false,
        }
        self.save();
        true
    }

    fn activate_setting(&mut self, row: SRow) {
        match row.kind() {
            Kind::Toggle => {
                self.adjust_setting(row, 1);
            }
            Kind::Choice => self.settings_editing = true,
            Kind::Action => match row {
                SRow::Home => self.open_picker(Pick::Home),
                SRow::ResetStats => {
                    self.overlay = Overlay::Confirm {
                        purpose: ConfirmPurpose::ResetStats,
                        message: "Clear all focus statistics? Your streak will start again from zero.".into(),
                        yes: false,
                    };
                }
                SRow::TestRing => {
                    let now = self.now_ms();
                    let detail = format!("This is what alarms look like · stops by itself after {} min", self.store.data.settings.ring_minutes);
                    self.rings.push(Ring::new(RingKind::Alarm(0), "Test alarm", detail, now));
                }
                _ => {}
            },
        }
    }

    pub(super) fn settings_key(&mut self, key: KeyEvent) -> ClockKeyResult {
        let row = self.settings_row();
        let nav = nav_of(&key);
        if self.settings_editing {
            match (key.code, nav) {
                (_, Some(Nav::Left)) | (KeyCode::Char('-'), _) => {
                    self.adjust_setting(row, -1);
                }
                (_, Some(Nav::Right)) | (KeyCode::Char('+') | KeyCode::Char('='), _) | (KeyCode::Char(' '), _) => {
                    self.adjust_setting(row, 1);
                }
                (_, Some(Nav::Up)) => {
                    self.settings_editing = false;
                    self.settings_cursor = self.settings_cursor.checked_sub(1).unwrap_or(ROWS.len() - 1);
                }
                (_, Some(Nav::Down)) => {
                    self.settings_editing = false;
                    self.settings_cursor = (self.settings_cursor + 1) % ROWS.len();
                }
                (_, Some(Nav::Select) | Some(Nav::Back)) | (KeyCode::Esc, _) => self.settings_editing = false,
                _ => {}
            }
            return ClockKeyResult::Handled;
        }
        match (key.code, nav) {
            (_, Some(Nav::Up)) => self.settings_cursor = self.settings_cursor.checked_sub(1).unwrap_or(ROWS.len() - 1),
            (_, Some(Nav::Down)) => self.settings_cursor = (self.settings_cursor + 1) % ROWS.len(),
            (KeyCode::Char(' '), _) | (_, Some(Nav::Select)) => self.activate_setting(row),
            (KeyCode::Char('+') | KeyCode::Char('='), _) => {
                self.adjust_setting(row, 1);
            }
            (KeyCode::Char('-'), _) => {
                self.adjust_setting(row, -1);
            }
            (KeyCode::Home, _) => self.settings_cursor = 0,
            (KeyCode::End, _) => self.settings_cursor = ROWS.len() - 1,
            _ => return ClockKeyResult::Ignored,
        }
        ClockKeyResult::Handled
    }

    pub(super) fn render_settings_tab(&self, frame: &mut Frame, area: Rect) {
        let pal = self.palette();
        let preview = area.width >= 84 && area.height >= 14;
        let (list_area, preview_area) = if preview {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Fill(3), Constraint::Fill(2)])
                .split(area);
            (cols[0], Some(cols[1]))
        } else {
            (area, None)
        };
        self.render_settings_list(frame, list_area, &pal);
        if let Some(p) = preview_area {
            let block = widgets::pane("Preview", pal.soft);
            let inner = block.inner(p);
            frame.render_widget(block, p);
            let s = &self.store.data.settings;
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Fill(1), Constraint::Length(2)])
                .split(inner);
            faces::draw(frame, rows[0], &FaceCtx { now: self.now_local(), settings: s, pal });
            let caption = vec![
                Line::from(Span::styled(format!("{} · {}", s.face.label(), s.theme.label()), Style::default().fg(pal.accent))).centered(),
                Line::from(dim(s.digits.label())).centered(),
            ];
            frame.render_widget(Paragraph::new(caption), rows[1]);
        }
    }

    fn render_settings_list(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let block = widgets::text_pane("Settings", pal.soft);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height < 2 || inner.width < 20 {
            return;
        }
        let help_h = if inner.height >= 16 { 3 } else { 0 };
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Fill(1), Constraint::Length(help_h)])
            .split(inner);

        let w = rows[0].width as usize;
        let label_w = (w / 2).clamp(14, 26);
        let mut lines: Vec<Line> = Vec::new();
        let mut cursor_line = 0;
        for (i, row) in ROWS.iter().copied().enumerate() {
            if let Some(title) = section(row) {
                if !lines.is_empty() {
                    lines.push(Line::raw(""));
                }
                lines.push(Line::from(Span::styled(title.to_uppercase(), Style::default().fg(pal.soft).add_modifier(Modifier::BOLD))));
            }
            let selected = i == self.settings_cursor;
            if selected {
                cursor_line = lines.len();
            }
            let editing = selected && self.settings_editing;
            let marker = Span::styled(if selected { "▸ " } else { "  " }, Style::default().fg(pal.accent));
            let label_style = if selected { Style::default().fg(Color::White).add_modifier(Modifier::BOLD) } else { Style::default().fg(TEXT) };
            let mut spans = vec![marker];
            match row.kind() {
                Kind::Action if row != SRow::Home => {
                    let color = if row == SRow::ResetStats { Color::Rgb(255, 110, 100) } else { pal.accent };
                    let style = if selected { Style::default().fg(Color::Black).bg(color).add_modifier(Modifier::BOLD) } else { Style::default().fg(color) };
                    spans.push(Span::styled(format!(" {} ", row.label()), style));
                    let v = self.settings_value(row);
                    if !v.is_empty() {
                        spans.push(dim(format!("  {}", v)));
                    }
                }
                kind => {
                    spans.push(Span::styled(format!("{:<lw$}", widgets::truncate(row.label(), label_w - 1), lw = label_w), label_style));
                    let value = self.settings_value(row);
                    let vw = w.saturating_sub(label_w + 6);
                    match kind {
                        Kind::Toggle => {
                            let on = value == "On";
                            spans.push(if on {
                                Span::styled("  ━●", Style::default().fg(Color::Green).add_modifier(Modifier::BOLD))
                            } else {
                                Span::styled("  ○━", Style::default().fg(DIM))
                            });
                            spans.push(Span::styled(format!(" {}", value), Style::default().fg(if on { Color::Green } else { DIM })));
                        }
                        _ if editing => {
                            spans.push(Span::styled("◂ ", Style::default().fg(pal.accent).add_modifier(Modifier::BOLD)));
                            spans.push(Span::styled(widgets::truncate(&value, vw), Style::default().fg(Color::Black).bg(pal.accent).add_modifier(Modifier::BOLD)));
                            spans.push(Span::styled(" ▸", Style::default().fg(pal.accent).add_modifier(Modifier::BOLD)));
                        }
                        _ => {
                            let suffix = if row == SRow::Home { " ›" } else { "" };
                            spans.push(Span::styled(format!("  {}{}", widgets::truncate(&value, vw), suffix), Style::default().fg(pal.accent)));
                        }
                    }
                }
            }
            lines.push(Line::from(spans));
        }
        let height = rows[0].height as usize;
        let scroll = cursor_line.saturating_sub(height.saturating_sub(2)).min(lines.len().saturating_sub(height));
        frame.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), rows[0]);

        if help_h > 0 {
            let row = self.settings_row();
            let mut help = vec![Line::from(Span::styled("─".repeat(rows[1].width as usize), Style::default().fg(pal.ghost)))];
            help.push(Line::from(dim(row.help())));
            frame.render_widget(Paragraph::new(help).wrap(Wrap { trim: true }), rows[1]);
        }
    }
}

fn on_off(b: bool) -> String {
    if b { "On".into() } else { "Off".into() }
}
