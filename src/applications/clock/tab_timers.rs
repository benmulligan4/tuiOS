//! Clock — the Timers tab: any number of named countdowns, with a big ring for the selected one.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::overlays::big_solid;
use super::timing::{Timer, TimerState};
use super::widgets::{self, dim, Palette, DIM, TEXT};
use super::{nav_of, Act, ClockApp, ClockKeyResult, Nav};

const RUN: Color = Color::Rgb(90, 220, 120);
const PAUSE: Color = Color::Rgb(240, 200, 80);
const DONE: Color = Color::Rgb(255, 110, 100);

/// Icon and colour for a timer's state.
fn state_icon(t: &Timer) -> (&'static str, Color) {
    match t.state {
        TimerState::Running { .. } => ("▶", RUN),
        TimerState::Paused { .. } => ("‖", PAUSE),
        TimerState::Done { .. } => ("✓", DONE),
        TimerState::Idle => ("○", DIM),
    }
}

/// Ring colour: the theme accent, warming to amber then red over the last stretch.
fn urgency_color(pal: &Palette, remaining: i64, total: i64) -> Color {
    let frac = remaining as f64 / total.max(1) as f64;
    if remaining <= 10_000 || frac < 0.05 {
        DONE
    } else if frac < 0.2 {
        widgets::lerp(PAUSE, pal.accent, (frac - 0.05) / 0.15)
    } else {
        pal.accent
    }
}

impl ClockApp {
    fn selected_timer_id(&self) -> Option<u64> {
        self.store.data.timers.get(self.timer_cursor).map(|t| t.id)
    }

    pub(super) fn timers_key(&mut self, key: KeyEvent) -> ClockKeyResult {
        let n = self.store.data.timers.len();
        let id = self.selected_timer_id();
        match (key.code, nav_of(&key), id) {
            (_, Some(Nav::Up), _) => self.timer_cursor = self.timer_cursor.checked_sub(1).unwrap_or(n),
            (_, Some(Nav::Down), _) => self.timer_cursor = if self.timer_cursor >= n { 0 } else { self.timer_cursor + 1 },
            (KeyCode::Char('n') | KeyCode::Char('N'), _, _) => self.run(Act::NewTimer),
            (KeyCode::Char(' '), _, Some(id)) => self.run(Act::TimerToggle(id)),
            (KeyCode::Char('+') | KeyCode::Char('='), _, Some(id)) => self.run(Act::TimerAdd(id, 60_000)),
            (KeyCode::Char('-') | KeyCode::Char('_'), _, Some(id)) => self.run(Act::TimerAdd(id, -60_000)),
            (KeyCode::Char('r') | KeyCode::Char('R'), _, Some(id)) => self.run(Act::TimerReset(id)),
            (KeyCode::Char('x') | KeyCode::Char('X') | KeyCode::Delete, _, Some(id)) => self.run(Act::DeleteTimer(id)),
            (KeyCode::Char(' '), _, None) | (_, Some(Nav::Select), None) => self.run(Act::NewTimer),
            (_, Some(Nav::Select), Some(id)) => {
                let Some(t) = self.store.data.timers.iter().find(|t| t.id == id) else { return ClockKeyResult::Handled };
                let toggle = match t.state {
                    TimerState::Running { .. } => "Pause",
                    TimerState::Paused { .. } => "Resume",
                    TimerState::Done { .. } => "Restart",
                    TimerState::Idle => "Start",
                };
                let mut items = vec![(Act::TimerToggle(id), toggle.to_string())];
                if t.state != TimerState::Idle {
                    items.push((Act::TimerReset(id), "Reset".into()));
                }
                items.push((Act::TimerAdd(id, 60_000), "+1 minute".into()));
                items.push((Act::TimerAdd(id, 5 * 60_000), "+5 minutes".into()));
                if !matches!(t.state, TimerState::Done { .. }) {
                    items.push((Act::TimerAdd(id, -60_000), "−1 minute".into()));
                }
                items.push((Act::EditTimer(id), "Edit…".into()));
                items.push((Act::DuplicateTimer(id), "Duplicate".into()));
                items.push((Act::DeleteTimer(id), "Delete…".into()));
                let title = t.title();
                self.open_menu(title, items);
            }
            _ => return ClockKeyResult::Ignored,
        }
        ClockKeyResult::Handled
    }

    pub(super) fn render_timers_tab(&self, frame: &mut Frame, area: Rect) {
        let pal = self.palette();
        let wide = area.width >= 76 && area.height >= 12;
        if wide {
            let list_w = (area.width * 2 / 5).clamp(36, 52);
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(list_w), Constraint::Fill(1)])
                .split(area);
            self.render_timer_list(frame, cols[0], &pal);
            self.render_timer_detail(frame, cols[1], &pal);
        } else {
            self.render_timer_list(frame, area, &pal);
        }
    }

    fn render_timer_list(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let timers = &self.store.data.timers;
        let now = self.now_ms();
        let running = timers.iter().filter(|t| t.state.is_running()).count();
        let title = if running > 0 { format!("Timers · {} running", running) } else { format!("Timers · {}", timers.len()) };
        let block = widgets::pane(&title, pal.soft);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height == 0 || inner.width < 10 {
            return;
        }
        let w = inner.width as usize;

        if timers.is_empty() {
            let mut lines = vec![
                Line::raw(""),
                Line::from(Span::styled("  _____  ", Style::default().fg(pal.soft))).centered(),
                Line::from(Span::styled("  \\   /  ", Style::default().fg(pal.soft))).centered(),
                Line::from(Span::styled("   )·(   ", Style::default().fg(pal.accent))).centered(),
                Line::from(Span::styled("  /_._\\  ", Style::default().fg(pal.soft))).centered(),
                Line::raw(""),
                Line::from(Span::styled("No timers yet", Style::default().fg(Color::White).add_modifier(Modifier::BOLD))).centered(),
                Line::from(dim("Eggs, tea, naps, pizza — presets inside")).centered(),
                Line::raw(""),
                Line::from(widgets::button("+ New timer", self.timer_cursor == 0, pal.accent)).centered(),
            ];
            let skip = lines.len().saturating_sub(inner.height as usize).min(6);
            lines.drain(..skip);
            frame.render_widget(Paragraph::new(lines), inner);
            return;
        }

        let total = timers.len() + 1;
        let per = if inner.height as usize >= total * 2 { 2 } else { 1 };
        let visible = (inner.height as usize / per).max(1);
        let start = if self.timer_cursor >= visible { self.timer_cursor + 1 - visible } else { 0 };
        let mut lines = Vec::new();
        for i in (start..total).take(visible) {
            let selected = i == self.timer_cursor;
            let marker = Span::styled(if selected { "▸ " } else { "  " }, Style::default().fg(pal.accent));
            if i == timers.len() {
                let style = if selected { Style::default().fg(Color::Black).bg(pal.accent).add_modifier(Modifier::BOLD) } else { Style::default().fg(DIM) };
                lines.push(Line::from(vec![marker, Span::styled(" + New timer ", style)]));
                continue;
            }
            let t = &timers[i];
            let (icon, icon_color) = state_icon(t);
            let remaining = t.remaining(now);
            let time = match t.state {
                TimerState::Done { .. } => "00:00".to_string(),
                _ => widgets::fmt_countdown(remaining),
            };
            let blink_off = matches!(t.state, TimerState::Done { .. } | TimerState::Paused { .. }) && (now / 500) % 2 == 0;
            let time_style = match t.state {
                TimerState::Idle => Style::default().fg(TEXT),
                _ if blink_off => Style::default().fg(DIM),
                _ => Style::default().fg(urgency_color(pal, remaining, t.total())).add_modifier(Modifier::BOLD),
            };
            let repeat = if t.repeat { "↻ " } else { "" };
            let title_w = w.saturating_sub(2 + 2 + repeat.chars().count() + time.len() + 2);
            let title_style = if selected { Style::default().fg(Color::White).add_modifier(Modifier::BOLD) } else { Style::default().fg(TEXT) };
            let title = widgets::truncate(&t.title(), title_w);
            let gap = title_w.saturating_sub(title.chars().count());
            lines.push(Line::from(vec![
                marker,
                Span::styled(format!("{} ", icon), Style::default().fg(icon_color)),
                Span::styled(repeat, Style::default().fg(pal.soft)),
                Span::styled(title, title_style),
                Span::raw(" ".repeat(gap + 1)),
                Span::styled(time, time_style),
            ]));
            if per == 2 {
                let note = match t.state {
                    TimerState::Running { ends_at } => format!(" {}", self.fmt_local(ends_at.div_euclid(1000))),
                    TimerState::Paused { .. } => " paused".into(),
                    TimerState::Done { at } => format!(" {}", ago(now - at)),
                    TimerState::Idle => format!(" {}", widgets::fmt_duration_words(t.duration_ms)),
                };
                let bar_w = w.saturating_sub(4 + note.chars().count()) as u16;
                let mut spans = vec![Span::raw("    ")];
                let color = if t.state == TimerState::Idle { pal.ghost } else { urgency_color(pal, remaining, t.total()) };
                // Bar drains as time runs out
                let frac = if t.state == TimerState::Idle { 1.0 } else { 1.0 - t.progress(now) };
                spans.extend(widgets::bar(bar_w, frac, color, Color::Rgb(30, 30, 36)));
                spans.push(dim(note));
                lines.push(Line::from(spans));
            }
        }
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn render_timer_detail(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let now = self.now_ms();
        let Some(t) = self.store.data.timers.get(self.timer_cursor) else {
            self.render_timer_presets(frame, area, pal);
            return;
        };
        let (_, icon_color) = state_icon(t);
        let block = widgets::pane(&t.title(), icon_color);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height < 6 {
            return;
        }
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Fill(1), Constraint::Length(3)])
            .split(inner);

        let remaining = t.remaining(now);
        let done = matches!(t.state, TimerState::Done { .. });
        let color = match t.state {
            TimerState::Idle => pal.soft,
            TimerState::Paused { .. } => PAUSE,
            _ => urgency_color(pal, remaining, t.total()),
        };
        let frac = match t.state {
            TimerState::Idle => 1.0,
            TimerState::Done { .. } => if (now / 400) % 2 == 0 { 1.0 } else { 0.0 },
            _ => 1.0 - t.progress(now),
        };
        let ring_inner = widgets::ring(frame, rows[0], frac, color, pal.ghost);
        let text = if done { "00:00".to_string() } else { widgets::fmt_countdown(remaining) };
        let mut lines = if ring_inner != rows[0] {
            big_solid(&text, ring_inner.width, ring_inner.height.saturating_sub(1), color, pal.ghost, self.store.data.settings.digits)
        } else {
            Vec::new()
        };
        if lines.is_empty() {
            lines.push(Line::from(Span::styled(text, Style::default().fg(color).add_modifier(Modifier::BOLD))).centered());
        }
        let caption = match t.state {
            TimerState::Idle => "ready".to_string(),
            TimerState::Running { .. } => format!("{:.0}%", t.progress(now) * 100.0),
            TimerState::Paused { .. } => "paused".into(),
            TimerState::Done { .. } => "time's up!".into(),
        };
        lines.push(Line::from(Span::styled(caption, Style::default().fg(color))).centered());
        let pad = ring_inner.height.saturating_sub(lines.len() as u16) / 2;
        let mut out: Vec<Line> = (0..pad).map(|_| Line::raw("")).collect();
        out.extend(lines);
        frame.render_widget(Paragraph::new(out), ring_inner);

        let mut info = vec![];
        let mut first = vec![dim("Set for "), Span::styled(widgets::fmt_duration_words(t.duration_ms), Style::default().fg(Color::White))];
        if t.extra_ms != 0 {
            first.push(Span::styled(format!(" {}{}", if t.extra_ms > 0 { "+" } else { "−" }, widgets::fmt_duration_words(t.extra_ms.abs())), Style::default().fg(pal.soft)));
        }
        if t.repeat {
            first.push(Span::styled("  ↻ repeats", Style::default().fg(pal.soft)));
        }
        info.push(Line::from(first).centered());
        info.push(match t.state {
            TimerState::Running { ends_at } => Line::from(vec![dim("Ends at "), Span::styled(self.fmt_local(ends_at.div_euclid(1000)), Style::default().fg(Color::White).add_modifier(Modifier::BOLD))]).centered(),
            TimerState::Paused { remaining_ms } => Line::from(dim(format!("Would end at {} if resumed now", self.fmt_local((now + remaining_ms).div_euclid(1000))))).centered(),
            TimerState::Done { at } => Line::from(dim(format!("Finished at {} ({})", self.fmt_local(at.div_euclid(1000)), ago(now - at)))).centered(),
            TimerState::Idle => Line::from(dim(format!("Would end at {}", self.fmt_local((now + t.duration_ms).div_euclid(1000))))).centered(),
        });
        info.push(
            Line::from(vec![
                widgets::key("Space"),
                dim(match t.state {
                    TimerState::Running { .. } => " pause  ",
                    TimerState::Paused { .. } => " resume  ",
                    _ => " start  ",
                }),
                widgets::key("+"),
                dim("/"),
                widgets::key("-"),
                dim(" minute  "),
                widgets::key("r"),
                dim(" reset"),
            ])
            .centered(),
        );
        frame.render_widget(Paragraph::new(info), rows[1]);
    }

    /// Shown beside the list when "+ New timer" is selected.
    fn render_timer_presets(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let block = widgets::pane("New timer", pal.accent);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let mut lines = vec![
            Line::raw(""),
            Line::from(vec![dim("Press "), widgets::key("Enter"), dim(" to set a countdown.")]).centered(),
            Line::from(dim("Run as many as you like at once — they keep")).centered(),
            Line::from(dim("going (and ring) while you use other apps.")).centered(),
            Line::raw(""),
            Line::from(Span::styled("Presets", Style::default().fg(pal.soft).add_modifier(Modifier::BOLD))).centered(),
        ];
        for (label, ms) in super::timing::TIMER_PRESETS {
            lines.push(Line::from(vec![Span::styled(format!("{:<24}", label), Style::default().fg(TEXT)), Span::styled(format!("{:>7}", widgets::fmt_duration_words(ms)), Style::default().fg(pal.accent))]).centered());
        }
        frame.render_widget(Paragraph::new(lines), inner);
    }
}

/// "just now", "3 min ago", "2 h ago".
fn ago(ms: i64) -> String {
    if ms < 60_000 {
        "just now".into()
    } else {
        format!("{} ago", widgets::fmt_duration_words(ms / 60_000 * 60_000))
    }
}
