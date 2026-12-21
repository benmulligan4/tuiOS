//! Clock — the Focus tab: a Pomodoro cycle with stats, streaks and a two-week chart.

use chrono::{Duration, NaiveDate};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::overlays::{big_solid, FOCUS_RED};
use super::timing::{Focus, Phase, TimerState};
use super::widgets::{self, dim, Palette, DIM, TEXT};
use super::{nav_of, Act, ClockApp, ClockKeyResult, Nav};

pub(crate) const SHORT_GREEN: Color = Color::Rgb(90, 220, 140);
pub(crate) const LONG_BLUE: Color = Color::Rgb(100, 170, 255);

pub(crate) fn phase_color(phase: Phase) -> Color {
    match phase {
        Phase::Focus => FOCUS_RED,
        Phase::ShortBreak => SHORT_GREEN,
        Phase::LongBreak => LONG_BLUE,
    }
}

/// A vertical bar chart `height` rows tall, one `col_w`-wide column per value.
fn bar_chart(values: &[u32], height: u16, col_w: usize, color: Color, today_color: Color) -> Vec<Line<'static>> {
    const EIGHTHS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    let max = values.iter().copied().max().unwrap_or(0).max(1) as f64;
    let h = height.max(1) as usize;
    (0..h)
        .map(|r| {
            let floor = (h - 1 - r) * 8;
            let spans: Vec<Span> = values
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    let level = if v == 0 { 0 } else { ((v as f64 / max * (h * 8) as f64).round() as usize).max(1) };
                    let idx = level.saturating_sub(floor).min(8);
                    let glyph = EIGHTHS[idx].repeat(col_w.saturating_sub(1).max(1));
                    let c = if i + 1 == values.len() { today_color } else { color };
                    Span::styled(format!("{} ", glyph), Style::default().fg(c))
                })
                .collect();
            Line::from(spans)
        })
        .collect()
}

impl ClockApp {
    pub(super) fn focus_key(&mut self, key: KeyEvent) -> ClockKeyResult {
        match (key.code, nav_of(&key)) {
            (KeyCode::Char(' '), _) | (_, Some(Nav::Select)) => self.run(Act::FocusToggle),
            (KeyCode::Char('k') | KeyCode::Char('K'), _) | (_, Some(Nav::Down)) => self.run(Act::FocusSkip),
            (KeyCode::Char('r') | KeyCode::Char('R'), _) => self.run(Act::FocusReset),
            (KeyCode::Char('t') | KeyCode::Char('T'), _) => self.run(Act::FocusTask),
            _ => return ClockKeyResult::Ignored,
        }
        ClockKeyResult::Handled
    }

    pub(super) fn render_focus_tab(&self, frame: &mut Frame, area: Rect) {
        let pal = self.palette();
        if area.width >= 76 && area.height >= 14 {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Fill(1), Constraint::Length((area.width * 2 / 5).clamp(36, 50))])
                .split(area);
            self.render_focus_timer(frame, cols[0], &pal);
            self.render_focus_stats(frame, cols[1], &pal);
        } else {
            self.render_focus_timer(frame, area, &pal);
        }
    }

    fn render_focus_timer(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let now = self.now_ms();
        let f = &self.store.data.focus;
        let color = phase_color(f.phase);
        let status = match f.state {
            TimerState::Running { .. } => "",
            TimerState::Paused { .. } => " · paused",
            _ => " · ready",
        };
        let block = widgets::pane(&format!("{}{}", f.phase.label(), status), color);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height < 3 || inner.width < 12 {
            frame.render_widget(Paragraph::new(Line::from(Span::styled(widgets::fmt_countdown(f.remaining(now)), Style::default().fg(color))).centered()), inner);
            return;
        }

        let footer_h = if inner.height >= 12 { 4 } else { 2 };
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Fill(1), Constraint::Length(footer_h)])
            .split(inner);

        let frac = match f.state {
            TimerState::Idle => 0.0,
            _ => f.progress(now),
        };
        let ring_inner = widgets::ring(frame, rows[0], frac, color, pal.ghost);
        let text = widgets::fmt_countdown(f.remaining(now));
        let paused = matches!(f.state, TimerState::Paused { .. }) && (now / 500) % 2 == 0;
        let mut lines = Vec::new();
        if ring_inner != rows[0] {
            let digit_color = if paused { DIM } else { color };
            lines = big_solid(&text, ring_inner.width, ring_inner.height.saturating_sub(2), digit_color, pal.ghost, self.store.data.settings.digits);
        }
        if lines.is_empty() {
            lines.push(Line::from(Span::styled(text, Style::default().fg(if paused { DIM } else { color }).add_modifier(Modifier::BOLD))).centered());
        }
        if ring_inner.height as usize > lines.len() {
            lines.push(self.round_dots(f, color));
        }
        if ring_inner.height as usize > lines.len() && !f.task.trim().is_empty() {
            lines.push(Line::from(Span::styled(widgets::truncate(&f.task, ring_inner.width as usize), Style::default().fg(Color::White).add_modifier(Modifier::ITALIC))).centered());
        }
        let pad = ring_inner.height.saturating_sub(lines.len() as u16) / 2;
        let mut out: Vec<Line> = (0..pad).map(|_| Line::raw("")).collect();
        out.extend(lines);
        frame.render_widget(Paragraph::new(out), ring_inner);

        let next = f.next_phase();
        let mut footer = vec![Line::from(vec![
            dim("Up next: "),
            Span::styled(next.label(), Style::default().fg(phase_color(next)).add_modifier(Modifier::BOLD)),
            dim(format!(" · {} min", f.phase_ms(next) / 60_000)),
            dim(if f.auto_start { " · starts automatically" } else { "" }),
        ])
        .centered()];
        if let TimerState::Running { ends_at } = f.state {
            footer.insert(0, Line::from(vec![dim("Ends at "), Span::styled(self.fmt_local(ends_at.div_euclid(1000)), Style::default().fg(Color::White))]).centered());
        }
        if footer_h >= 4 {
            footer.push(
                Line::from(vec![
                    widgets::key("Enter"),
                    dim(if f.state.is_running() { " pause  " } else { " start  " }),
                    widgets::key("↓"),
                    dim(" skip  "),
                    widgets::key("t"),
                    dim(" task  "),
                    widgets::key("r"),
                    dim(" reset"),
                ])
                .centered(),
            );
        }
        frame.render_widget(Paragraph::new(footer), rows[1]);
    }

    /// ● done ◉ current ○ to come, one dot per focus session in the cycle.
    fn round_dots(&self, f: &Focus, color: Color) -> Line<'static> {
        let every = f.long_every.max(1);
        let done = f.round % every;
        let done = if f.phase == Phase::LongBreak && done == 0 { every } else { done };
        let mut spans = Vec::new();
        for i in 0..every {
            let (g, c) = if i < done {
                ("●", FOCUS_RED)
            } else if i == done && f.phase == Phase::Focus {
                ("◉", color)
            } else {
                ("○", DIM)
            };
            spans.push(Span::styled(format!("{} ", g), Style::default().fg(c)));
        }
        spans.push(dim(format!("round {}", (f.round % every) + u32::from(f.phase == Phase::Focus))));
        Line::from(spans).centered()
    }

    fn render_focus_stats(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let f = &self.store.data.focus;
        let today: NaiveDate = self.now_local().date_naive();
        let key = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
        let today_stat = f.day(&key(today));
        let (sessions, minutes) = today_stat.map(|d| (d.sessions, d.minutes)).unwrap_or((0, 0));
        let week: u32 = (0..7).filter_map(|i| f.day(&key(today - Duration::days(i)))).map(|d| d.minutes).sum();
        let all: u32 = f.history.iter().map(|d| d.minutes).sum();
        let streak = f.streak(today);

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(5), Constraint::Length(7), Constraint::Fill(1)])
            .split(area);

        // Task
        let block = widgets::text_pane("Working on", pal.soft);
        let inner = block.inner(rows[0]);
        frame.render_widget(block, rows[0]);
        let task = if f.task.trim().is_empty() {
            vec![Line::from(dim("Nothing named yet")), Line::from(vec![dim("Press "), widgets::key("t"), dim(" to name your task")])]
        } else {
            vec![
                Line::from(Span::styled(widgets::truncate(&f.task, inner.width as usize), Style::default().fg(Color::White).add_modifier(Modifier::BOLD))),
                Line::from(vec![widgets::key("t"), dim(" rename")]),
            ]
        };
        frame.render_widget(Paragraph::new(task), inner);

        // Today
        let block = widgets::text_pane("Today", pal.soft);
        let inner = block.inner(rows[1]);
        frame.render_widget(block, rows[1]);
        let tomatoes = if sessions == 0 { "—".to_string() } else { "●".repeat(sessions.min(inner.width.saturating_sub(14) as u32) as usize) };
        let focused = if minutes == 0 { "—".to_string() } else { widgets::fmt_duration_words(minutes as i64 * 60_000) };
        let flame = if streak >= 7 { " ★" } else if streak >= 3 { " ▲" } else { "" };
        let stats = vec![
            Line::from(vec![Span::styled(format!("{:<12}", "Sessions"), Style::default().fg(TEXT)), Span::styled(tomatoes, Style::default().fg(FOCUS_RED))]),
            Line::from(vec![Span::styled(format!("{:<12}", "Focused"), Style::default().fg(TEXT)), Span::styled(focused, Style::default().fg(Color::White).add_modifier(Modifier::BOLD))]),
            Line::from(vec![Span::styled(format!("{:<12}", "This week"), Style::default().fg(TEXT)), Span::styled(widgets::fmt_duration_words(week as i64 * 60_000), Style::default().fg(Color::White))]),
            Line::from(vec![
                Span::styled(format!("{:<12}", "Streak"), Style::default().fg(TEXT)),
                Span::styled(format!("{} day{}{}", streak, if streak == 1 { "" } else { "s" }, flame), Style::default().fg(if streak > 0 { Color::Yellow } else { DIM })),
            ]),
            Line::from(vec![Span::styled(format!("{:<12}", "All time"), Style::default().fg(TEXT)), dim(widgets::fmt_duration_words(all as i64 * 60_000))]),
        ];
        frame.render_widget(Paragraph::new(stats), inner);

        // Two-week chart
        let block = widgets::text_pane("Last 14 days · minutes", pal.soft);
        let inner = block.inner(rows[2]);
        frame.render_widget(block, rows[2]);
        if inner.height < 3 || inner.width < 16 {
            return;
        }
        let days = 14usize;
        let col_w = (inner.width as usize / days).clamp(2, 3);
        let values: Vec<u32> = (0..days as i64).rev().map(|i| f.day(&key(today - Duration::days(i))).map(|d| d.minutes).unwrap_or(0)).collect();
        let peak = values.iter().copied().max().unwrap_or(0);
        let chart_h = inner.height.saturating_sub(2);
        let mut lines = if peak == 0 {
            let mut l: Vec<Line> = (0..chart_h.saturating_sub(1)).map(|_| Line::raw("")).collect();
            l.insert(0, Line::from(dim("No sessions yet — your first one will show here")));
            l.push(Line::from(Span::styled("▁".repeat(col_w * days - 1), Style::default().fg(pal.ghost))));
            l
        } else {
            bar_chart(&values, chart_h, col_w, pal.soft, FOCUS_RED)
        };
        let letters: String = (0..days as i64)
            .rev()
            .map(|i| {
                let d = today - Duration::days(i);
                let c = chrono::Datelike::weekday(&d).to_string().chars().next().unwrap_or(' ');
                format!("{:<w$}", c, w = col_w)
            })
            .collect();
        lines.push(Line::from(dim(letters)));
        if peak > 0 {
            lines.push(Line::from(dim(format!("best day {} min", peak))));
        }
        frame.render_widget(Paragraph::new(lines), inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_scales_to_the_peak() {
        let lines = bar_chart(&[0, 5, 8], 2, 2, Color::White, Color::Red);
        let text: Vec<String> = lines.iter().map(|l| l.spans.iter().map(|s| s.content.to_string()).collect()).collect();
        assert_eq!(text, vec!["  ▂ █ ", "  █ █ "]);
    }
}
