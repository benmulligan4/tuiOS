//! Clock — the Stopwatch tab: big digits, a sweeping seconds ring and a lap table.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::overlays::big_lines;
use super::widgets::{self, dim, Palette, DIM, TEXT};
use super::{nav_of, Act, ClockApp, ClockKeyResult, Nav};

const FAST: Color = Color::Rgb(90, 220, 120);
const SLOW: Color = Color::Rgb(255, 110, 100);

/// "+0.42", "−1:03.10"
fn fmt_delta(ms: i64) -> String {
    let sign = if ms < 0 { '−' } else { '+' };
    let a = ms.abs();
    if a >= 60_000 {
        format!("{}{}:{:02}.{:02}", sign, a / 60_000, a / 1000 % 60, a / 10 % 100)
    } else {
        format!("{}{}.{:02}", sign, a / 1000, a / 10 % 100)
    }
}

impl ClockApp {
    pub(super) fn stopwatch_key(&mut self, key: KeyEvent) -> ClockKeyResult {
        let sw = &self.store.data.stopwatch;
        let (running, pristine, laps) = (sw.running(), sw.is_pristine(), sw.laps.len());
        match (key.code, nav_of(&key)) {
            (KeyCode::Char(' '), _) | (_, Some(Nav::Select)) => self.run(Act::StopwatchToggle),
            (KeyCode::Char('l') | KeyCode::Char('L'), _) | (_, Some(Nav::Down)) if running => self.run(Act::StopwatchLap),
            (KeyCode::Char('r') | KeyCode::Char('R'), _) | (_, Some(Nav::Down)) => {
                if pristine {
                    self.set_status("Nothing to reset");
                } else {
                    self.run(Act::StopwatchReset);
                    self.set_status("Stopwatch reset");
                }
            }
            (KeyCode::Char('x') | KeyCode::Char('X'), _) => self.run(Act::ExportLaps),
            (_, Some(Nav::Up)) => self.lap_scroll = if self.lap_scroll + 1 >= laps { 0 } else { self.lap_scroll + 1 },
            (KeyCode::PageDown, _) => self.lap_scroll = (self.lap_scroll + 5).min(laps.saturating_sub(1)),
            (KeyCode::PageUp, _) => self.lap_scroll = self.lap_scroll.saturating_sub(5),
            (KeyCode::Home, _) => self.lap_scroll = 0,
            _ => return ClockKeyResult::Ignored,
        }
        ClockKeyResult::Handled
    }

    pub(super) fn render_stopwatch_tab(&self, frame: &mut Frame, area: Rect) {
        let pal = self.palette();
        let now = self.now_ms();
        let sw = &self.store.data.stopwatch;
        let elapsed = sw.elapsed(now);
        let running = sw.running();

        let title = if running { "Stopwatch · running" } else if sw.is_pristine() { "Stopwatch" } else { "Stopwatch · paused" };
        let block = widgets::pane(title, if running { pal.accent } else { pal.soft });
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height < 3 || inner.width < 16 {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(widgets::fmt_stopwatch(elapsed), Style::default().fg(pal.accent).add_modifier(Modifier::BOLD))).centered()),
                inner,
            );
            return;
        }

        // Digits on top, then dial + laps side by side (or just laps when narrow)
        let digits_h = match inner.height {
            0..=11 => 3,
            12..=20 => 5,
            21..=30 => 8,
            _ => 11,
        };
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(digits_h), Constraint::Length(1), Constraint::Fill(1), Constraint::Length(1)])
            .split(inner);

        let text = widgets::fmt_stopwatch(elapsed);
        let mut big = big_lines(&text, None, rows[0].width, rows[0].height, &pal, self.store.data.settings.digits);
        if big.is_empty() {
            big = vec![Line::from(Span::styled(text.clone(), Style::default().fg(pal.accent).add_modifier(Modifier::BOLD))).centered()];
        }
        if !running && !sw.is_pristine() && (now / 500) % 2 == 0 {
            // Paused digits pulse dimmer
            for l in &mut big {
                for s in &mut l.spans {
                    s.style = s.style.add_modifier(Modifier::DIM);
                }
            }
        }
        let pad = rows[0].height.saturating_sub(big.len() as u16) / 2;
        let mut digits: Vec<Line> = (0..pad).map(|_| Line::raw("")).collect();
        digits.extend(big);
        frame.render_widget(Paragraph::new(digits), rows[0]);

        frame.render_widget(Paragraph::new(self.stopwatch_summary(&pal, now)).centered(), rows[1]);

        let body = rows[2];
        let wide = body.width >= 64 && body.height >= 7;
        let (dial, table) = if wide {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length((body.height * 2 + 2).min(body.width / 2)), Constraint::Fill(1)])
                .split(body);
            (Some(cols[0]), cols[1])
        } else {
            (None, body)
        };
        if let Some(dial) = dial {
            self.render_stopwatch_dial(frame, dial, &pal, now);
        }
        self.render_lap_table(frame, table, &pal, now);
        frame.render_widget(Paragraph::new(self.stopwatch_stats(&pal)).centered(), rows[3]);
    }

    fn stopwatch_summary(&self, pal: &Palette, now: i64) -> Line<'static> {
        let sw = &self.store.data.stopwatch;
        if sw.is_pristine() {
            return Line::from(vec![dim("Press "), widgets::key("Enter"), dim(" to start · "), widgets::key("↓"), dim(" for laps")]);
        }
        let mut spans = vec![
            Span::styled(format!("Lap {} ", sw.laps.len() + 1), Style::default().fg(pal.soft).add_modifier(Modifier::BOLD)),
            Span::styled(widgets::fmt_stopwatch(sw.current_lap(now)), Style::default().fg(Color::White)),
        ];
        // How this lap is tracking against the best one so far
        let laps = sw.lap_durations();
        if let Some(&best) = laps.iter().min() {
            let d = sw.current_lap(now) - best;
            let color = if d <= 0 { FAST } else { SLOW };
            spans.push(dim("  vs best "));
            spans.push(Span::styled(fmt_delta(d), Style::default().fg(color)));
        }
        Line::from(spans)
    }

    fn stopwatch_stats(&self, pal: &Palette) -> Line<'static> {
        let sw = &self.store.data.stopwatch;
        let laps = sw.lap_durations();
        if laps.is_empty() {
            return Line::from(dim(if sw.running() { "No laps yet" } else { "" }));
        }
        let mut spans = vec![dim(format!("{} lap{} · avg ", laps.len(), if laps.len() == 1 { "" } else { "s" }))];
        spans.push(Span::styled(widgets::fmt_stopwatch(sw.average_lap().unwrap_or(0)), Style::default().fg(pal.soft)));
        if let Some((f, s)) = sw.extremes() {
            spans.push(dim(" · best "));
            spans.push(Span::styled(widgets::fmt_stopwatch(laps[f]), Style::default().fg(FAST)));
            spans.push(dim(" · worst "));
            spans.push(Span::styled(widgets::fmt_stopwatch(laps[s]), Style::default().fg(SLOW)));
            spans.push(dim(format!(" · spread {}", fmt_delta(laps[s] - laps[f]).trim_start_matches('+'))));
        }
        Line::from(spans)
    }

    /// A ring that sweeps once a minute, with the current lap inside.
    fn render_stopwatch_dial(&self, frame: &mut Frame, area: Rect, pal: &Palette, now: i64) {
        let sw = &self.store.data.stopwatch;
        let elapsed = sw.elapsed(now);
        let frac = (elapsed % 60_000) as f64 / 60_000.0;
        let inner = widgets::ring(frame, area, frac, pal.accent, pal.ghost);
        if inner == area {
            return;
        }
        let secs = elapsed / 1000 % 60;
        let mut lines = vec![Line::from(vec![
            Span::styled(format!("{:02}", secs), Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
            dim(format!(".{:02}", elapsed / 10 % 100)),
        ])
        .centered()];
        if inner.height >= 3 {
            lines.insert(0, Line::from(dim(format!("min {}", elapsed / 60_000))).centered());
            lines.push(Line::from(Span::styled(if sw.running() { "●" } else { "‖" }, Style::default().fg(if sw.running() { FAST } else { DIM }))).centered());
        }
        let pad = inner.height.saturating_sub(lines.len() as u16) / 2;
        let mut out: Vec<Line> = (0..pad).map(|_| Line::raw("")).collect();
        out.extend(lines);
        frame.render_widget(Paragraph::new(out), inner);
    }

    fn render_lap_table(&self, frame: &mut Frame, area: Rect, pal: &Palette, now: i64) {
        let sw = &self.store.data.stopwatch;
        let laps = sw.lap_durations();
        let w = area.width as usize;
        if laps.is_empty() && !sw.running() {
            if area.height >= 3 && !sw.is_pristine() {
                let p = Paragraph::new(vec![Line::raw(""), Line::from(dim("Paused — Enter resumes, ↓ resets")).centered()]);
                frame.render_widget(p, area);
            } else if area.height >= 5 {
                let art = [
                    "      ___      ",
                    "    .' | '.    ",
                    "   /   |   \\   ",
                    "  |    o----|  ",
                    "   \\       /   ",
                    "    '.___.'    ",
                ];
                let lines: Vec<Line> = art.iter().take(area.height as usize).map(|l| Line::from(Span::styled(*l, Style::default().fg(pal.ghost))).centered()).collect();
                frame.render_widget(Paragraph::new(lines), area);
            }
            return;
        }

        let show_bar = w >= 52;
        let show_split = w >= 34;
        let header = {
            let mut s = format!(" {:>4}  {:<11}", "Lap", "Time");
            if show_split {
                s.push_str(&format!("{:<12}", "Split"));
            }
            s.push_str(&format!("{:<10}", "Δ prev"));
            Line::from(Span::styled(s, Style::default().fg(DIM).add_modifier(Modifier::UNDERLINED)))
        };
        let bar_w = w.saturating_sub(5 + 2 + 11 + if show_split { 12 } else { 0 } + 10 + 9) as u16;
        let slowest = laps.iter().copied().max().unwrap_or(1).max(sw.current_lap(now)).max(1);
        let extremes = sw.extremes();

        let mut rows: Vec<Line> = Vec::new();
        let row = |n: usize, dur: i64, split: i64, delta: Option<i64>, tag: Option<(&'static str, Color)>, live: bool| -> Line<'static> {
            let base = if live { Style::default().fg(pal.accent).add_modifier(Modifier::BOLD) } else { Style::default().fg(TEXT) };
            let mut spans = vec![
                Span::styled(format!(" {:>4}  ", n), Style::default().fg(DIM)),
                Span::styled(format!("{:<11}", widgets::fmt_stopwatch(dur)), tag.map(|(_, c)| Style::default().fg(c).add_modifier(Modifier::BOLD)).unwrap_or(base)),
            ];
            if show_split {
                spans.push(Span::styled(format!("{:<12}", widgets::fmt_stopwatch(split)), Style::default().fg(DIM)));
            }
            match delta {
                Some(d) => spans.push(Span::styled(format!("{:<10}", fmt_delta(d)), Style::default().fg(if d <= 0 { FAST } else { SLOW }))),
                None => spans.push(Span::raw(" ".repeat(10))),
            }
            if show_bar && bar_w >= 4 {
                let color = tag.map(|(_, c)| c).unwrap_or(if live { pal.accent } else { pal.soft });
                spans.extend(widgets::bar(bar_w, dur as f64 / slowest as f64, color, Color::Reset));
            }
            if let Some((t, c)) = tag {
                spans.push(Span::styled(format!(" {}", t), Style::default().fg(c)));
            } else if live {
                spans.push(Span::styled(" ●", Style::default().fg(pal.accent)));
            }
            Line::from(spans)
        };

        // The running lap is always pinned on top
        if sw.running() || !laps.is_empty() {
            let cur = sw.current_lap(now);
            let delta = laps.last().map(|&l| cur - l);
            rows.push(row(laps.len() + 1, cur, sw.elapsed(now), delta.filter(|_| cur > 0), None, true));
        }
        let visible = (area.height as usize).saturating_sub(2);
        let scroll = self.lap_scroll.min(laps.len().saturating_sub(visible.max(1)));
        for i in (0..laps.len()).rev().skip(scroll).take(visible) {
            let tag = match extremes {
                Some((f, _)) if f == i => Some(("▲ best", FAST)),
                Some((_, s)) if s == i => Some(("▼ worst", SLOW)),
                _ => None,
            };
            let delta = (i > 0).then(|| laps[i] - laps[i - 1]);
            rows.push(row(i + 1, laps[i], sw.laps[i], delta, tag, false));
        }
        let mut lines = vec![header];
        lines.extend(rows);
        let hidden_below = laps.len().saturating_sub(scroll + visible);
        if (scroll > 0 || hidden_below > 0) && area.height as usize > lines.len() {
            lines.push(Line::from(dim(format!("   ↑ {} more · showing from lap {}", hidden_below + scroll, laps.len() - scroll))));
        }
        frame.render_widget(Paragraph::new(lines), area);
    }
}

#[cfg(test)]
mod tests {
    use super::fmt_delta;

    #[test]
    fn deltas() {
        assert_eq!(fmt_delta(420), "+0.42");
        assert_eq!(fmt_delta(-1_250), "−1.25");
        assert_eq!(fmt_delta(63_100), "+1:03.10");
    }
}
