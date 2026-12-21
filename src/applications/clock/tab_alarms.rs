//! Clock — the Alarms tab: a 24-hour timeline and the alarm list.

use chrono::{Local, TimeZone};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::alarm::{Challenge, DAY_LETTER};
use super::widgets::{self, dim, Palette, DIM, TEXT};
use super::{nav_of, Act, ClockApp, ClockKeyResult, Nav};

impl ClockApp {
    fn selected_alarm_id(&self) -> Option<u64> {
        self.store.data.alarms.get(self.alarm_cursor).map(|a| a.id)
    }

    pub(super) fn alarms_key(&mut self, key: KeyEvent) -> ClockKeyResult {
        let n = self.store.data.alarms.len();
        let id = self.selected_alarm_id();
        match (key.code, nav_of(&key), id) {
            (_, Some(Nav::Up), _) => self.alarm_cursor = self.alarm_cursor.checked_sub(1).unwrap_or(n),
            (_, Some(Nav::Down), _) => self.alarm_cursor = if self.alarm_cursor >= n { 0 } else { self.alarm_cursor + 1 },
            (KeyCode::Char('n') | KeyCode::Char('+'), _, _) => self.run(Act::NewAlarm),
            (KeyCode::Char(' '), _, Some(id)) => self.run(Act::ToggleAlarm(id)),
            (KeyCode::Char('x') | KeyCode::Delete, _, Some(id)) => self.run(Act::DeleteAlarm(id)),
            (KeyCode::Char(' '), _, None) | (_, Some(Nav::Select), None) => self.run(Act::NewAlarm),
            (_, Some(Nav::Select), Some(id)) => {
                let Some(a) = self.store.data.alarms.iter().find(|a| a.id == id) else { return ClockKeyResult::Handled };
                let mut items = vec![
                    (Act::EditAlarm(id), "Edit…".to_string()),
                    (Act::ToggleAlarm(id), if a.enabled { "Turn off".into() } else { "Turn on".into() }),
                ];
                if a.days != 0 && a.enabled {
                    items.push((Act::SkipAlarm(id), if a.skip_next { "Don't skip the next ring".into() } else { "Skip the next ring".into() }));
                }
                items.push((Act::DuplicateAlarm(id), "Duplicate".into()));
                items.push((Act::DeleteAlarm(id), "Delete…".into()));
                let title = format!("{} {}", widgets::fmt_hm(a.hour as u32, a.minute as u32, self.store.data.settings.use_24h), a.title());
                self.open_menu(title, items);
            }
            _ => return ClockKeyResult::Ignored,
        }
        ClockKeyResult::Handled
    }

    pub(super) fn render_alarms_tab(&self, frame: &mut Frame, area: Rect) {
        let pal = self.palette();
        let show_timeline = area.height >= 12;
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(if show_timeline { 5 } else { 1 }), Constraint::Fill(1)])
            .split(area);
        if show_timeline {
            self.render_alarm_timeline(frame, rows[0], &pal);
        } else {
            frame.render_widget(Paragraph::new(self.next_alarm_line(&pal)), rows[0]);
        }
        self.render_alarm_list(frame, rows[1], &pal);
    }

    fn next_alarm_line(&self, pal: &Palette) -> Line<'static> {
        let now_s = self.now_ms().div_euclid(1000);
        match self.store.data.alarms.iter().filter_map(|a| a.effective_ring().map(|t| (t, a))).min_by_key(|(t, _)| *t) {
            Some((t, a)) => {
                let day = Local.timestamp_opt(t, 0).single().map(|d| d.format("%A").to_string()).unwrap_or_default();
                Line::from(vec![
                    Span::styled(" ♪ Next: ", Style::default().fg(Color::Yellow)),
                    Span::styled(format!("{} {} ", day, self.fmt_local(t)), Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
                    Span::styled(format!("“{}” ", a.title()), Style::default().fg(pal.soft)),
                    dim(widgets::fmt_until(t - now_s)),
                ])
            }
            None => Line::from(dim(" ♪ No alarms are on")),
        }
    }

    /// The next 24 hours as a ruler with a ♪ wherever an alarm will ring.
    fn render_alarm_timeline(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let block = widgets::pane("Next 24 hours", pal.soft);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.width < 20 || inner.height < 3 {
            return;
        }
        let now = self.now_local();
        let now_s = now.timestamp();
        let w = inner.width.saturating_sub(2) as i64;
        let span = 86_400i64;
        let col_of = |t: i64| ((t - now_s) * w / span).clamp(0, w - 1) as usize;

        let mut track: Vec<Span<'static>> = Vec::new();
        let mut cells: Vec<(String, Style)> = (0..w)
            .map(|c| {
                let t = now_s + c * span / w;
                let h = Local.timestamp_opt(t, 0).single().map(|d| chrono::Timelike::hour(&d)).unwrap_or(12);
                let night = !(7..21).contains(&h);
                ("─".to_string(), Style::default().fg(if night { Color::Rgb(60, 70, 120) } else { pal.ghost }))
            })
            .collect();
        for a in &self.store.data.alarms {
            let Some(t) = a.effective_ring() else { continue };
            if t - now_s < span {
                cells[col_of(t)] = ("♪".into(), Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD));
            }
        }
        // Repeating alarms may ring twice within a day (e.g. now 06:00, alarm daily at 07:00 → also tomorrow)
        track.push(Span::styled("◆", Style::default().fg(pal.accent)));
        track.extend(cells.into_iter().map(|(s, st)| Span::styled(s, st)));
        track.push(Span::styled("▸", Style::default().fg(DIM)));

        // Hour labels every few hours
        let step = if w >= 96 { 2 } else if w >= 48 { 3 } else { 6 };
        let mut labels = vec![' '; w as usize + 2];
        let mut label_line = String::new();
        let first_hour = now_s - now_s.rem_euclid(3600) + 3600;
        let mut t = first_hour;
        while t < now_s + span {
            if let Some(d) = Local.timestamp_opt(t, 0).single() {
                let h = chrono::Timelike::hour(&d);
                if h % step == 0 {
                    let col = col_of(t) + 1;
                    let txt = if self.store.data.settings.use_24h { format!("{:02}", h) } else { format!("{}{}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "a" } else { "p" }) };
                    if col + txt.len() < labels.len() && labels[col.saturating_sub(1)..(col + txt.len()).min(labels.len())].iter().all(|c| *c == ' ') {
                        for (i, ch) in txt.chars().enumerate() {
                            labels[col + i] = ch;
                        }
                    }
                }
            }
            t += 3600;
        }
        label_line.extend(labels);
        let lines = vec![
            self.next_alarm_line(pal),
            Line::from(track),
            Line::from(dim(label_line)),
        ];
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn render_alarm_list(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let alarms = &self.store.data.alarms;
        let on = alarms.iter().filter(|a| a.enabled).count();
        let block = widgets::pane(&format!("Alarms · {} on", on), pal.soft);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height == 0 {
            return;
        }
        let s = &self.store.data.settings;
        let now_s = self.now_ms().div_euclid(1000);

        if alarms.is_empty() && inner.height >= 6 {
            let selected = self.alarm_cursor == 0;
            let mut lines = vec![
                Line::raw(""),
                Line::from(Span::styled("    .-\"\"\"-.", Style::default().fg(pal.soft))).centered(),
                Line::from(Span::styled("   / .-. .-\\ ", Style::default().fg(pal.soft))).centered(),
                Line::from(Span::styled("   \\  ♪  ♪ / ", Style::default().fg(pal.accent))).centered(),
                Line::from(Span::styled("    '-...-'  ", Style::default().fg(pal.soft))).centered(),
                Line::raw(""),
                Line::from(Span::styled("No alarms yet", Style::default().fg(Color::White).add_modifier(Modifier::BOLD))).centered(),
            ];
            lines.push(Line::from(vec![dim("Press "), widgets::key("n"), dim(" or "), widgets::key("Enter"), dim(" to create one")]).centered());
            lines.push(Line::raw(""));
            lines.push(Line::from(widgets::button("+ New alarm", selected, pal.accent)).centered());
            let skip = lines.len().saturating_sub(inner.height as usize);
            frame.render_widget(Paragraph::new(lines.into_iter().skip(skip.min(6)).collect::<Vec<_>>()), inner);
            return;
        }

        let w = inner.width as usize;
        let total = alarms.len() + 1;
        let per = if inner.height as usize >= total * 2 { 2 } else { 1 };
        let visible = (inner.height as usize / per).max(1);
        let start = if self.alarm_cursor >= visible { self.alarm_cursor + 1 - visible } else { 0 };
        let mut lines = Vec::new();
        for i in (start..total).take(visible) {
            let selected = i == self.alarm_cursor;
            let marker = Span::styled(if selected { " ▸ " } else { "   " }, Style::default().fg(pal.accent));
            if i == alarms.len() {
                let style = if selected { Style::default().fg(Color::Black).bg(pal.accent).add_modifier(Modifier::BOLD) } else { Style::default().fg(DIM) };
                lines.push(Line::from(vec![marker, Span::styled(" + New alarm ", style)]));
                continue;
            }
            let a = &alarms[i];
            let active = a.enabled;
            let time_color = if active { pal.accent } else { DIM };
            let (time, ampm) = widgets::clock_digits(a.hour as u32, a.minute as u32, 0, s.use_24h, false);
            let mut spans = vec![
                marker,
                Span::styled(format!("{:>5}", time), Style::default().fg(time_color).add_modifier(Modifier::BOLD)),
                Span::styled(format!("{:<4}", ampm.map(|a| format!(" {}", a)).unwrap_or_default()), Style::default().fg(time_color)),
            ];
            // Day letters, lit when the alarm repeats on that day
            for (d, letter) in DAY_LETTER.iter().enumerate() {
                let lit = a.days & (1 << d) != 0;
                let style = match (lit, active) {
                    (true, true) => Style::default().fg(pal.soft).add_modifier(Modifier::BOLD),
                    (true, false) => Style::default().fg(TEXT),
                    _ => Style::default().fg(Color::Rgb(55, 55, 62)),
                };
                spans.push(Span::styled(format!("{} ", letter), style));
            }
            let label_w = w.saturating_sub(3 + 5 + 4 + 14 + 26).clamp(6, 30);
            let label_style = if active { Style::default().fg(Color::White) } else { Style::default().fg(DIM) };
            spans.push(Span::styled(format!(" {:<lw$}", widgets::truncate(a.title(), label_w), lw = label_w), label_style));
            // Switch
            spans.push(Span::raw(" "));
            if active {
                spans.push(Span::styled(" ━●", Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)));
            } else {
                spans.push(Span::styled("○━ ", Style::default().fg(DIM)));
            }
            // Badges
            if a.challenge == Challenge::Math {
                spans.push(Span::styled(" ∑", Style::default().fg(Color::Magenta)));
            }
            if a.skip_next {
                spans.push(Span::styled(" skip", Style::default().fg(Color::Yellow)));
            }
            if let Some(until) = a.snoozed_until.filter(|_| active) {
                spans.push(Span::styled(format!(" zZ {}", self.fmt_local(until)), Style::default().fg(Color::LightMagenta)));
            }
            lines.push(Line::from(spans));
            if per == 2 {
                let detail = match a.effective_ring() {
                    Some(t) => {
                        let when = Local.timestamp_opt(t, 0).single().map(|d| d.format("%a %-d %b").to_string()).unwrap_or_default();
                        format!("{} · rings {} ({})", super::alarm::repeat_label(a.days), widgets::fmt_until(t - now_s), when)
                    }
                    None => format!("{} · off", super::alarm::repeat_label(a.days)),
                };
                lines.push(Line::from(vec![Span::raw("            "), dim(widgets::truncate(&detail, w.saturating_sub(12)))]));
            }
        }
        frame.render_widget(Paragraph::new(lines), inner);
    }
}
