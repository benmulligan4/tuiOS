//! Clock — the World tab: a day/night world map, your list of cities, and a
//! meeting planner that lines up everyone's working hours.

use chrono::{DateTime, Timelike};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::canvas::{Canvas, Map, MapResolution};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::astro;
use super::bigfont;
use super::cities::{self, City};
use super::widgets::{self, dim, Palette, DIM, TEXT};
use super::{nav_of, Act, ClockApp, ClockKeyResult, Nav};

const WORK: Color = Color::Rgb(34, 96, 58);
const SHOULDER: Color = Color::Rgb(96, 82, 30);
const NIGHT: Color = Color::Rgb(24, 28, 58);

fn hour_color(h: u32) -> Color {
    match h {
        9..=16 => WORK,
        7..=8 | 17..=21 => SHOULDER,
        _ => NIGHT,
    }
}

impl ClockApp {
    fn world_cities(&self) -> Vec<&'static City> {
        self.store.data.cities.iter().filter_map(|n| cities::find(n)).collect()
    }

    fn selected_city(&self) -> Option<&'static City> {
        self.store.data.cities.get(self.world_cursor).and_then(|n| cities::find(n))
    }

    pub(super) fn world_key(&mut self, key: KeyEvent) -> ClockKeyResult {
        let n = self.store.data.cities.len();
        if let Some(offset) = self.planner {
            match (key.code, nav_of(&key)) {
                (_, Some(Nav::Left)) => self.planner = Some((offset - 1).clamp(-23, 23)),
                (_, Some(Nav::Right)) => self.planner = Some((offset + 1).clamp(-23, 23)),
                (_, Some(Nav::Up)) => self.world_cursor = self.world_cursor.saturating_sub(1),
                (_, Some(Nav::Down)) => self.world_cursor = (self.world_cursor + 1).min(n.saturating_sub(1)),
                (KeyCode::Char('p'), _) | (_, Some(Nav::Back)) | (_, Some(Nav::Select)) => self.planner = None,
                (KeyCode::Char('0'), _) => self.planner = Some(0),
                _ => {}
            }
            return ClockKeyResult::Handled;
        }
        let on_city = self.world_cursor < n;
        match (key.code, nav_of(&key)) {
            (_, Some(Nav::Up)) => self.world_cursor = self.world_cursor.checked_sub(1).unwrap_or(n),
            (_, Some(Nav::Down)) => self.world_cursor = if self.world_cursor >= n { 0 } else { self.world_cursor + 1 },
            (KeyCode::Char('n') | KeyCode::Char('+'), _) => self.run(Act::AddCity),
            (KeyCode::Char('p'), _) => self.run(Act::Planner),
            (KeyCode::Char('h'), _) if on_city => {
                let name = self.store.data.cities[self.world_cursor].clone();
                self.run(Act::SetHome(name));
            }
            (KeyCode::Char('x') | KeyCode::Delete, _) if on_city => self.run(Act::RemoveCity(self.world_cursor)),
            (KeyCode::Char('K'), _) if on_city => self.run(Act::MoveCity(self.world_cursor, -1)),
            (KeyCode::Char('J'), _) if on_city => self.run(Act::MoveCity(self.world_cursor, 1)),
            (KeyCode::Char(' '), _) | (_, Some(Nav::Select)) => {
                if !on_city {
                    self.run(Act::AddCity);
                } else {
                    let name = self.store.data.cities[self.world_cursor].clone();
                    let i = self.world_cursor;
                    let mut items = vec![(Act::Planner, "Meeting planner".to_string())];
                    if self.home_city().name != name {
                        items.push((Act::SetHome(name.clone()), "Make this my home city".to_string()));
                    }
                    if i > 0 {
                        items.push((Act::MoveCity(i, -1), "Move up".to_string()));
                    }
                    if i + 1 < n {
                        items.push((Act::MoveCity(i, 1), "Move down".to_string()));
                    }
                    items.push((Act::AddCity, "Add another city…".to_string()));
                    items.push((Act::RemoveCity(i), "Remove from list".to_string()));
                    self.open_menu(name, items);
                }
            }
            _ => return ClockKeyResult::Ignored,
        }
        ClockKeyResult::Handled
    }

    pub(super) fn render_world_tab(&self, frame: &mut Frame, area: Rect) {
        let pal = self.palette();
        if self.planner.is_some() {
            self.render_planner(frame, area, &pal);
            return;
        }
        let n = self.store.data.cities.len() as u16;
        let table_want = n + 4;
        let top_h = if area.height >= 15 && area.width >= 44 {
            let map_w_cap = (area.width.saturating_sub(2)) / 4 + 2;
            map_w_cap.min(area.height.saturating_sub(table_want.min(area.height / 2))).min(24)
        } else {
            0
        };
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(top_h), Constraint::Fill(1)])
            .split(area);
        if top_h >= 7 {
            // Keep the map's 2:1 shape; give the rest of the row to the city detail card
            let map_w = ((top_h - 2) * 4 + 2).min(area.width);
            let detail_w = area.width - map_w;
            let (map_area, detail) = if detail_w >= 24 {
                (Rect { width: map_w, ..rows[0] }, Some(Rect { x: rows[0].x + map_w, width: detail_w, ..rows[0] }))
            } else {
                (rows[0], None)
            };
            self.render_map(frame, map_area, &pal);
            if let Some(d) = detail {
                self.render_city_detail(frame, d, &pal);
            }
        }
        self.render_city_table(frame, rows[1], &pal);
    }

    fn render_map(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let now = self.now_ms() as f64 / 1000.0;
        let sub = astro::subsolar_point(now);
        let block = widgets::pane("World", pal.soft).title_bottom(
            Line::from(Span::styled(" ☼ sun overhead · ● day · ● night ", Style::default().fg(DIM))).right_aligned(),
        );
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.width < 8 || inner.height < 3 {
            return;
        }
        let home = self.home_city();
        let selected = self.selected_city();
        let mut marks: Vec<(f64, f64, Span<'static>)> = Vec::new();
        for c in self.world_cities() {
            let up = astro::sun_elevation(sub, c.lat, c.lon) > 0.0;
            let color = if up { Color::Yellow } else { Color::LightBlue };
            marks.push((c.lon, c.lat, Span::styled("●", Style::default().fg(color))));
        }
        marks.push((home.lon, home.lat, Span::styled("⌂", Style::default().fg(Color::White).add_modifier(Modifier::BOLD))));
        if let Some(c) = selected {
            marks.push((c.lon, c.lat, Span::styled("◉", Style::default().fg(pal.accent).add_modifier(Modifier::BOLD))));
            if inner.width >= 50 {
                let label = format!(" {}", c.name);
                // Keep the label inside the map on the right edge
                let x = if c.lon > 100.0 { c.lon - (label.chars().count() as f64 + 1.0) * 360.0 / inner.width as f64 } else { c.lon };
                marks.push((x + 360.0 / inner.width as f64, c.lat, Span::styled(label, Style::default().fg(Color::White))));
            }
        }
        marks.push((sub.1, sub.0, Span::styled("☼", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD))));
        let canvas = Canvas::default()
            .marker(Marker::Braille)
            .x_bounds([-180.0, 180.0])
            .y_bounds([-90.0, 90.0])
            .paint(|ctx| {
                ctx.draw(&Map { color: Color::Rgb(120, 200, 120), resolution: MapResolution::High });
                for (x, y, s) in &marks {
                    ctx.print(*x, *y, s.clone());
                }
            });
        frame.render_widget(canvas, inner);

        // Shade night and twilight by the sun's height at each cell
        let buf = frame.buffer_mut();
        for row in 0..inner.height {
            let lat = 90.0 - (row as f64 + 0.5) * 180.0 / inner.height as f64;
            for col in 0..inner.width {
                let lon = -180.0 + (col as f64 + 0.5) * 360.0 / inner.width as f64;
                let elev = astro::sun_elevation(sub, lat, lon);
                let (bg, land) = if elev > 0.0 {
                    (Color::Rgb(14, 42, 66), Color::Rgb(130, 210, 120))
                } else if elev > -6.0 {
                    (Color::Rgb(11, 28, 50), Color::Rgb(95, 155, 110))
                } else if elev > -12.0 {
                    (Color::Rgb(8, 17, 35), Color::Rgb(62, 104, 92))
                } else {
                    (Color::Rgb(5, 8, 20), Color::Rgb(46, 72, 84))
                };
                if let Some(cell) = buf.cell_mut((inner.x + col, inner.y + row)) {
                    cell.set_bg(bg);
                    let is_braille = cell.symbol().chars().next().is_some_and(|c| ('\u{2800}'..='\u{28FF}').contains(&c));
                    if is_braille {
                        cell.set_fg(land);
                    }
                }
            }
        }
    }

    fn render_city_detail(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let Some(city) = self.selected_city().or(Some(self.home_city())) else { return };
        let block = widgets::text_pane(city.name, pal.accent);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let now = self.now_ms().div_euclid(1000);
        let tz = city.zone();
        let Some(t) = DateTime::from_timestamp(now, 0).map(|d| d.with_timezone(&tz)) else { return };
        let s = &self.store.data.settings;
        let home = self.home_city();
        let diff = city.offset_secs(now) - home.offset_secs(now);
        let abbr = city.abbreviation(now);
        let mut lines = vec![Line::from(vec![
            Span::styled(city.country.to_string(), Style::default().fg(TEXT)),
            dim(format!(" · {}{}", if abbr.is_empty() { String::new() } else { format!("{} ", abbr) }, widgets::fmt_utc_offset(city.offset_secs(now)))),
        ])];
        let (digits, ampm) = widgets::clock_digits(t.hour(), t.minute(), t.second(), s.use_24h, false);
        let big_rows = inner.height.saturating_sub(5).min(5);
        if big_rows >= 3 {
            if let Some(scale) = bigfont::fit(&digits, inner.width.saturating_sub(if ampm.is_some() { 4 } else { 1 }), big_rows) {
                let width = scale.width(&digits);
                let paint = |x: u16, _w: u16| pal.at(x, width);
                let mut big = bigfont::render(&digits, scale, s.digits, t.second() % 2 == 0, &paint, pal.ghost);
                if let Some(a) = ampm {
                    if let Some(last) = big.last_mut() {
                        last.spans.push(Span::styled(format!(" {}", a), Style::default().fg(pal.soft)));
                    }
                }
                lines.extend(big);
            }
        } else {
            lines.push(Line::from(Span::styled(
                widgets::fmt_time(&t, s.use_24h),
                Style::default().fg(pal.accent).add_modifier(Modifier::BOLD),
            )));
        }
        let home_date = DateTime::from_timestamp(now, 0).map(|d| d.with_timezone(&home.zone()).date_naive());
        let day_word = match home_date.map(|h| (t.date_naive() - h).num_days()) {
            Some(1) => " · tomorrow",
            Some(-1) => " · yesterday",
            _ => "",
        };
        lines.push(Line::from(vec![
            Span::styled(t.format("%A %-d %B").to_string(), Style::default().fg(TEXT)),
            dim(day_word.to_string()),
        ]));
        let vs = if city.name == home.name { "Your home city".to_string() } else { format!("{} vs {}", widgets::fmt_diff(diff), home.name) };
        lines.push(Line::from(dim(vs)));
        let sub = astro::subsolar_point(self.now_ms() as f64 / 1000.0);
        let elev = astro::sun_elevation(sub, city.lat, city.lon);
        let sun = astro::sun_day(t.date_naive(), city.lat, city.lon);
        let fmt = |u: Option<i64>| {
            u.and_then(|u| DateTime::from_timestamp(u, 0))
                .map(|d| widgets::fmt_time(&d.with_timezone(&tz), s.use_24h))
                .unwrap_or_else(|| "—".into())
        };
        let state = match elev {
            e if e > 0.0 => Span::styled(format!("☼ sun {:.0}° up", e), Style::default().fg(Color::Yellow)),
            e if e > -6.0 => Span::styled("◐ twilight", Style::default().fg(Color::Rgb(190, 150, 220))),
            _ => Span::styled("☾ night", Style::default().fg(Color::LightBlue)),
        };
        lines.push(Line::from(vec![state, dim(format!(" · {}–{}", fmt(sun.sun.rise), fmt(sun.sun.set)))]));
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn render_city_table(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let block = widgets::pane("Cities", pal.soft);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height == 0 {
            return;
        }
        let now = self.now_ms().div_euclid(1000);
        let s = &self.store.data.settings;
        let home = self.home_city();
        let home_date = DateTime::from_timestamp(now, 0).map(|d| d.with_timezone(&home.zone()).date_naive());
        let sub = astro::subsolar_point(self.now_ms() as f64 / 1000.0);
        let w = inner.width;
        let show_zone = w >= 56;
        let show_sun = w >= 70;
        let name_w = (w as usize).saturating_sub(4 + 10 + 11 + 10 + if show_zone { 7 } else { 0 } + if show_sun { 16 } else { 0 }).clamp(8, 26);

        let mut header = vec![dim(format!("   {:<name_w$}", "City", name_w = name_w)), dim(format!("{:<10}{:<11}{:<10}", "Time", "Day", "vs home"))];
        if show_zone {
            header.push(dim(format!("{:<7}", "Zone")));
        }
        if show_sun {
            header.push(dim("Sunrise–sunset"));
        }
        let mut lines = vec![Line::from(header)];

        let names = &self.store.data.cities;
        let total = names.len() + 1;
        let list_h = inner.height.saturating_sub(1) as usize;
        let start = if self.world_cursor >= list_h { self.world_cursor + 1 - list_h } else { 0 };
        for i in (start..total).take(list_h) {
            let selected = i == self.world_cursor;
            let marker = Span::styled(if selected { " ▸ " } else { "   " }, Style::default().fg(pal.accent));
            if i == names.len() {
                let style = if selected { Style::default().fg(Color::Black).bg(pal.accent) } else { Style::default().fg(DIM) };
                lines.push(Line::from(vec![marker, Span::styled(" + Add city ", style)]));
                continue;
            }
            let Some(c) = cities::find(&names[i]) else {
                lines.push(Line::from(vec![marker, dim(format!("{} (unknown city)", names[i]))]));
                continue;
            };
            let Some(t) = DateTime::from_timestamp(now, 0).map(|d| d.with_timezone(&c.zone())) else { continue };
            let up = astro::sun_elevation(sub, c.lat, c.lon) > 0.0;
            let icon = if up { Span::styled("☼ ", Style::default().fg(Color::Yellow)) } else { Span::styled("☾ ", Style::default().fg(Color::LightBlue)) };
            let name_style = if selected { Style::default().fg(pal.accent).add_modifier(Modifier::BOLD) } else { Style::default().fg(Color::White) };
            let is_home = c.name == home.name;
            let name = format!("{}{}", c.name, if is_home { " ⌂" } else { "" });
            let day = match home_date.map(|h| (t.date_naive() - h).num_days()) {
                Some(1) => ("Tomorrow", Color::Rgb(255, 180, 120)),
                Some(-1) => ("Yesterday", Color::Rgb(150, 170, 255)),
                _ => ("Today", DIM),
            };
            let diff = c.offset_secs(now) - home.offset_secs(now);
            let mut spans = vec![
                marker,
                icon,
                Span::styled(format!("{:<w$}", widgets::truncate(&name, name_w - 2), w = name_w - 2), name_style),
                Span::styled(format!("{:<10}", widgets::fmt_time(&t, s.use_24h)), Style::default().fg(pal.accent).add_modifier(Modifier::BOLD)),
                Span::styled(format!("{:<11}", day.0), Style::default().fg(day.1)),
                Span::styled(format!("{:<10}", widgets::fmt_diff(diff)), Style::default().fg(TEXT)),
            ];
            if show_zone {
                spans.push(dim(format!("{:<7}", widgets::truncate(&c.abbreviation(now), 6))));
            }
            if show_sun {
                let sun = astro::sun_day(t.date_naive(), c.lat, c.lon);
                let txt = match sun.sun.kind {
                    astro::DayKind::AlwaysUp => "midnight sun".to_string(),
                    astro::DayKind::AlwaysDown => "polar night".to_string(),
                    astro::DayKind::Normal => {
                        let f = |u: Option<i64>| {
                            u.and_then(|u| DateTime::from_timestamp(u, 0))
                                .map(|d| widgets::fmt_time(&d.with_timezone(&c.zone()), s.use_24h))
                                .unwrap_or_default()
                        };
                        format!("{}–{}", f(sun.sun.rise), f(sun.sun.set))
                    }
                };
                spans.push(dim(txt));
            }
            lines.push(Line::from(spans));
        }
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn render_planner(&self, frame: &mut Frame, area: Rect, pal: &Palette) {
        let block = widgets::pane("Meeting planner", pal.accent);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height < 4 || inner.width < 30 {
            return;
        }
        let now = self.now_ms().div_euclid(1000);
        let home = self.home_city();
        let htz = home.zone();
        let Some(hnow) = DateTime::from_timestamp(now, 0).map(|d| d.with_timezone(&htz)) else { return };
        let midnight = now - hnow.num_seconds_from_midnight() as i64;
        let sel = (hnow.hour() as i32 + self.planner.unwrap_or(0)).rem_euclid(24) as usize;
        let s = &self.store.data.settings;

        let mut rows: Vec<&'static City> = vec![home];
        rows.extend(self.world_cities().into_iter().filter(|c| c.name != home.name));
        let name_w: u16 = 15;
        let cell_w = ((inner.width.saturating_sub(name_w + 1)) / 24).clamp(2, 4);
        let cell = |text: String| format!("{:^w$}", text, w = cell_w as usize);

        let local_hour = |c: &City, col: usize| -> (u32, u32, bool) {
            let at = midnight + col as i64 * 3600;
            let t = DateTime::from_timestamp(at, 0).unwrap_or_default().with_timezone(&c.zone());
            (t.hour(), t.minute(), t.hour() == 0)
        };
        let hour_text = |h: u32| {
            if s.use_24h || cell_w < 3 {
                format!("{:02}", if s.use_24h { h } else if h % 12 == 0 { 12 } else { h % 12 })
            } else {
                format!("{}{}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "a" } else { "p" })
            }
        };

        let mut lines = Vec::new();
        // "now" marker row
        let mut marker = vec![Span::raw(" ".repeat(name_w as usize + 1))];
        for col in 0..24 {
            let txt = if col == hnow.hour() as usize { "▼now" } else { "" };
            marker.push(Span::styled(format!("{:<w$}", widgets::truncate(txt, cell_w as usize), w = cell_w as usize), Style::default().fg(Color::Yellow)));
        }
        lines.push(Line::from(marker));

        for (ri, c) in rows.iter().enumerate() {
            let highlighted = ri > 0 && self.selected_city().is_some_and(|s| s.name == c.name);
            let label = if ri == 0 { format!("⌂ {}", c.name) } else { c.name.to_string() };
            let label_style = if ri == 0 || highlighted { Style::default().fg(pal.accent).add_modifier(Modifier::BOLD) } else { Style::default().fg(Color::White) };
            let mut spans = vec![Span::styled(format!("{:<w$} ", widgets::truncate(&label, name_w as usize), w = name_w as usize), label_style)];
            for col in 0..24 {
                let (h, _m, midnight_cell) = local_hour(c, col);
                let at = midnight + col as i64 * 3600;
                let text = if midnight_cell {
                    let t = DateTime::from_timestamp(at, 0).unwrap_or_default().with_timezone(&c.zone());
                    t.format("%a").to_string().chars().take(cell_w as usize).collect()
                } else {
                    hour_text(h)
                };
                let mut style = Style::default().fg(Color::White).bg(hour_color(h));
                if midnight_cell {
                    style = style.add_modifier(Modifier::BOLD).fg(Color::Yellow);
                }
                if col == sel {
                    style = Style::default().fg(Color::Black).bg(pal.accent).add_modifier(Modifier::BOLD);
                }
                spans.push(Span::styled(cell(text), style));
            }
            lines.push(Line::from(spans));
        }
        lines.push(Line::raw(""));

        // What the chosen hour means everywhere
        let at = midnight + sel as i64 * 3600;
        let mut summary = vec![Span::styled(format!("{:02}:00 {} → ", sel, home.name), Style::default().fg(pal.accent).add_modifier(Modifier::BOLD))];
        let others: Vec<String> = rows
            .iter()
            .skip(1)
            .map(|c| {
                let t = DateTime::from_timestamp(at, 0).unwrap_or_default().with_timezone(&c.zone());
                let day = match (t.date_naive() - hnow.date_naive()).num_days() {
                    1 => " +1d",
                    -1 => " −1d",
                    _ => "",
                };
                format!("{} {}{}", c.name, widgets::fmt_time(&t, s.use_24h), day)
            })
            .collect();
        summary.push(Span::styled(if others.is_empty() { "add cities to compare".into() } else { others.join(" · ") }, Style::default().fg(TEXT)));
        lines.push(Line::from(summary));

        // Best overlap of working hours (09–17 local)
        let counts: Vec<usize> = (0..24).map(|col| rows.iter().filter(|c| (9..17).contains(&local_hour(c, col).0)).count()).collect();
        let best = counts.iter().copied().max().unwrap_or(0);
        if rows.len() > 1 && best > 0 {
            let mut ranges = Vec::new();
            let mut col = 0;
            while col < 24 {
                if counts[col] == best {
                    let start = col;
                    while col < 24 && counts[col] == best {
                        col += 1;
                    }
                    ranges.push(format!("{:02}:00–{:02}:00", start, col % 24));
                } else {
                    col += 1;
                }
            }
            let who = if best == rows.len() { "everyone is".to_string() } else { format!("{} of {} cities are", best, rows.len()) };
            lines.push(Line::from(vec![
                Span::styled("★ Best overlap ", Style::default().fg(Color::Yellow)),
                Span::styled(ranges.join(", "), Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
                dim(format!(" ({} time) — {} in working hours", home.name, who)),
            ]));
        }
        lines.push(Line::from(vec![
            Span::styled("  ", Style::default().bg(WORK)),
            dim(" work 9–17  "),
            Span::styled("  ", Style::default().bg(SHOULDER)),
            dim(" early/evening  "),
            Span::styled("  ", Style::default().bg(NIGHT)),
            dim(" night  "),
            Span::styled("Mon", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
            dim(" = midnight, new day"),
        ]));
        frame.render_widget(Paragraph::new(lines), inner);
    }
}
