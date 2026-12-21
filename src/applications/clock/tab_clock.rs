//! Clock — the main tab: a big clock face, how far through the day/week/month/year
//! we are, and a stack of info cards (today, calendar, sun, moon, time facts).

use chrono::{DateTime, Datelike, Local, NaiveDate, Offset, TimeZone, Timelike, Utc};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;

use super::astro::{self, DayKind};
use super::faces::{self, FaceCtx};
use super::widgets::{self, dim, Palette, DIM, TEXT};
use super::{nav_of, Act, ClockApp, ClockKeyResult, Nav};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Card {
    Today,
    Calendar,
    Sun,
    Moon,
    Facts,
}

const CARDS: [Card; 5] = [Card::Today, Card::Calendar, Card::Sun, Card::Moon, Card::Facts];

impl Card {
    fn title(self) -> &'static str {
        match self {
            Card::Today => "Today",
            Card::Calendar => "Calendar",
            Card::Sun => "Sun",
            Card::Moon => "Moon",
            Card::Facts => "Time facts",
        }
    }

    /// Rows needed, including the border.
    fn height(self) -> u16 {
        match self {
            Card::Today => 7,
            Card::Calendar => 10,
            Card::Sun => 10,
            Card::Moon => 7,
            Card::Facts => 9,
        }
    }
}

const SIDE_W: u16 = 38;

impl ClockApp {
    pub(super) fn clock_key(&mut self, key: KeyEvent) -> ClockKeyResult {
        match (key.code, nav_of(&key)) {
            (KeyCode::Char('f'), _) | (_, Some(Nav::Down)) => self.run(Act::NextFace),
            (_, Some(Nav::Up)) => {
                let s = &mut self.store.data.settings;
                s.face = s.face.prev();
                let msg = format!("Face: {}", s.face.label());
                self.save();
                self.set_status(msg);
            }
            (KeyCode::Char('g'), _) => self.run(Act::NextDigits),
            (KeyCode::Char('t'), _) => self.run(Act::NextTheme),
            (KeyCode::Char('h'), _) => self.run(Act::Toggle24h),
            (KeyCode::Char('i'), _) => self.run(Act::NextCard),
            (KeyCode::Char(' '), _) | (_, Some(Nav::Select)) => {
                let s = &self.store.data.settings;
                let items = vec![
                    (Act::NextFace, format!("Face: {}  →", s.face.label())),
                    (Act::NextDigits, format!("Digits: {}  →", s.digits.label())),
                    (Act::NextTheme, format!("Theme: {}  →", s.theme.label())),
                    (Act::Toggle24h, if s.use_24h { "Use 12-hour time".into() } else { "Use 24-hour time".into() }),
                    (Act::ToggleSeconds, if s.show_seconds { "Hide seconds".into() } else { "Show seconds".into() }),
                    (Act::NextCard, "Next info card".into()),
                    (Act::Help, "Keyboard help".into()),
                ];
                self.open_menu("Clock", items);
            }
            _ => return ClockKeyResult::Ignored,
        }
        ClockKeyResult::Handled
    }

    pub(super) fn render_clock_tab(&self, frame: &mut Frame, area: Rect) {
        let pal = self.palette();
        let now = self.now_local();
        let wide = area.width >= 72 && area.height >= 12;
        let (face_area, side) = if wide {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Fill(1), Constraint::Length(SIDE_W)])
                .split(area);
            (cols[0], Some(cols[1]))
        } else if area.height >= 18 {
            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Fill(1), Constraint::Length(6)])
                .split(area);
            self.render_progress(frame, rows[1], &now, &pal);
            (rows[0], None)
        } else {
            (area, None)
        };

        let s = &self.store.data.settings;
        let home = self.home_city();
        let abbr = home.abbreviation(now.timestamp());
        let zone = if abbr.is_empty() { widgets::fmt_utc_offset(now.offset().local_minus_utc()) } else { abbr };
        let block = widgets::pane(s.face.label(), pal.soft).title_bottom(
            Line::from(Span::styled(format!(" {} · {} ", home.name, zone), Style::default().fg(DIM))).right_aligned(),
        );
        let inner = block.inner(face_area);
        frame.render_widget(block, face_area);
        faces::draw(frame, inner, &FaceCtx { now, settings: s, pal });

        let Some(side) = side else { return };
        let progress_h = 6.min(side.height);
        self.render_progress(frame, Rect { height: progress_h, ..side }, &now, &pal);
        let mut y = side.y + progress_h;
        let start = self.info_page % CARDS.len();
        let mut shown = 0;
        for i in 0..CARDS.len() {
            let card = CARDS[(start + i) % CARDS.len()];
            let h = card.height();
            if y + h > side.bottom() {
                // Stretch the last card shown into the leftover space
                break;
            }
            let mut r = Rect { y, height: h, ..side };
            let next_fits = (i + 1 < CARDS.len()) && {
                let next = CARDS[(start + i + 1) % CARDS.len()];
                y + h + next.height() <= side.bottom()
            };
            if !next_fits {
                r.height = side.bottom() - y;
            }
            self.render_card(frame, r, card, &now, &pal, (start + i) % CARDS.len());
            y += r.height;
            shown += 1;
        }
        if shown == 0 && y < side.bottom() {
            let r = Rect { y, height: side.bottom() - y, ..side };
            self.render_card(frame, r, CARDS[start], &now, &pal, start);
        }
    }

    fn render_progress(&self, frame: &mut Frame, area: Rect, now: &DateTime<Local>, pal: &Palette) {
        let block = widgets::pane("Progress", pal.soft);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height == 0 || inner.width < 16 {
            return;
        }
        let secs = now.num_seconds_from_midnight() as f64 + now.timestamp_subsec_millis() as f64 / 1000.0;
        let day = secs / 86_400.0;
        let week = (now.weekday().num_days_from_monday() as f64 + day) / 7.0;
        let month_days = days_in_month(now.year(), now.month()) as f64;
        let month = (now.day0() as f64 + day) / month_days;
        let year_days = if NaiveDate::from_ymd_opt(now.year(), 12, 31).map(|d| d.ordinal()) == Some(366) { 366.0 } else { 365.0 };
        let year = (now.ordinal0() as f64 + day) / year_days;
        let bar_w = inner.width.saturating_sub(13);
        let rows = [("Day", day), ("Week", week), ("Month", month), ("Year", year)];
        let lines: Vec<Line> = rows
            .iter()
            .take(inner.height as usize)
            .enumerate()
            .map(|(i, (name, frac))| {
                let mut spans = vec![Span::styled(format!(" {:<6}", name), Style::default().fg(TEXT))];
                spans.extend(widgets::bar(bar_w, *frac, pal.at(i as u16 * 3, 12), pal.ghost));
                spans.push(Span::styled(format!(" {:>3.0}%", frac * 100.0), Style::default().fg(pal.accent)));
                Line::from(spans)
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn render_card(&self, frame: &mut Frame, area: Rect, card: Card, now: &DateTime<Local>, pal: &Palette, index: usize) {
        let block = widgets::text_pane(card.title(), pal.soft).title_top(
            Line::from(Span::styled(format!(" i {}/{} ", index + 1, CARDS.len()), Style::default().fg(DIM))).right_aligned(),
        );
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height == 0 {
            return;
        }
        let lines = match card {
            Card::Today => self.today_lines(now, pal),
            Card::Calendar => {
                let today = now.date_naive();
                let alarms = &self.store.data.alarms;
                let marked = |d: NaiveDate| {
                    alarms.iter().filter(|a| a.enabled).any(|a| {
                        if a.days == 0 {
                            a.effective_ring()
                                .and_then(|t| Local.timestamp_opt(t, 0).single())
                                .is_some_and(|t| t.date_naive() == d)
                        } else {
                            a.days & super::alarm::day_bit(d.weekday()) != 0 && d >= today
                        }
                    })
                };
                let mut lines: Vec<Line> = widgets::month_lines(today, today, pal.accent, &marked)
                    .into_iter()
                    .map(|l| l.centered())
                    .collect();
                if lines.len() < inner.height as usize {
                    lines.push(Line::from(dim("underlined = alarm day")).centered());
                }
                lines
            }
            Card::Sun => self.sun_lines(now, pal, inner.width),
            Card::Moon => {
                let m = astro::moon_phase(now.timestamp() as f64);
                let disc_w = (inner.height * 2).min(inner.width / 3);
                let disc = Rect { width: disc_w, ..inner };
                widgets::moon(frame, disc, m.phase, Color::Rgb(240, 232, 200), Color::Rgb(45, 45, 60));
                let text = Rect { x: inner.x + disc_w + 1, width: inner.width.saturating_sub(disc_w + 1), ..inner };
                let lines = vec![
                    Line::from(Span::styled(m.name(), Style::default().fg(Color::White).add_modifier(Modifier::BOLD))),
                    Line::from(Span::styled(
                        format!("{:.0}% lit · day {:.1}", m.illumination * 100.0, m.age_days),
                        Style::default().fg(TEXT),
                    )),
                    Line::from(dim(format!("Full in {}", days_words(m.days_to_full())))),
                    Line::from(dim(format!("New in {}", days_words(m.days_to_new())))),
                ];
                frame.render_widget(Paragraph::new(lines), text);
                return;
            }
            Card::Facts => self.fact_lines(now, pal),
        };
        let mut text = Paragraph::new(lines);
        // The calendar grid is better clipped than wrapped
        if card != Card::Calendar {
            text = text.wrap(Wrap { trim: true });
        }
        frame.render_widget(text, inner);
    }

    fn today_lines(&self, now: &DateTime<Local>, pal: &Palette) -> Vec<Line<'static>> {
        let year_days = if NaiveDate::from_ymd_opt(now.year(), 12, 31).map(|d| d.ordinal()) == Some(366) { 366 } else { 365 };
        let left = year_days - now.ordinal();
        let week = now.iso_week().week();
        let now_s = now.timestamp();
        let next_alarm = self.store.data.alarms.iter().filter_map(|a| a.effective_ring().map(|t| (t, a))).min_by_key(|(t, _)| *t);
        let alarm_lines = match next_alarm {
            Some((t, a)) => {
                let day = Local.timestamp_opt(t, 0).single().map(|d| d.format("%a").to_string()).unwrap_or_default();
                vec![
                    Line::from(vec![
                        Span::styled("♪ ", Style::default().fg(Color::Yellow)),
                        Span::styled(format!("{} {} ", day, self.fmt_local(t)), Style::default().fg(Color::White)),
                        Span::styled(widgets::truncate(a.title(), 16), Style::default().fg(TEXT)),
                    ]),
                    Line::from(dim(format!("  rings {}", widgets::fmt_until(t - now_s)))),
                ]
            }
            None => vec![Line::from(dim("♪ No alarms set"))],
        };
        let mut lines = vec![
            Line::from(Span::styled(
                format!("{}, {} {}", now.format("%A"), widgets::ordinal(now.day()), now.format("%B")),
                Style::default().fg(pal.accent).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled(format!("Day {} of {}", now.ordinal(), year_days), Style::default().fg(TEXT)),
                dim(format!(" · week {} · Q{}", week, now.month0() / 3 + 1)),
            ]),
            Line::from(dim(format!("{} day{} left in {}", left, if left == 1 { "" } else { "s" }, now.year()))),
        ];
        lines.extend(alarm_lines);
        lines
    }

    fn sun_lines(&self, now: &DateTime<Local>, pal: &Palette, width: u16) -> Vec<Line<'static>> {
        let city = self.home_city();
        let tz = city.zone();
        let local = now.with_timezone(&tz);
        let date = local.date_naive();
        let day = astro::sun_day(date, city.lat, city.lon);
        let yesterday = astro::sun_day(date - chrono::Duration::days(1), city.lat, city.lon);
        let use_24h = self.store.data.settings.use_24h;
        let t = |unix: Option<i64>| match unix.and_then(|u| DateTime::from_timestamp(u, 0)) {
            Some(d) => widgets::fmt_time(&d.with_timezone(&tz), use_24h),
            None => "—".into(),
        };
        let mut lines = vec![Line::from(vec![
            Span::styled("☼ ", Style::default().fg(Color::Yellow)),
            Span::styled(city.name.to_string(), Style::default().fg(pal.accent).add_modifier(Modifier::BOLD)),
            dim(format!("  {:.1}°{} {:.1}°{}", city.lat.abs(), if city.lat >= 0.0 { 'N' } else { 'S' }, city.lon.abs(), if city.lon >= 0.0 { 'E' } else { 'W' })),
        ])];
        match day.sun.kind {
            DayKind::Normal => {
                lines.push(Line::from(vec![
                    dim("Rise "),
                    Span::styled(format!("{:<9}", t(day.sun.rise)), Style::default().fg(Color::Rgb(255, 200, 90))),
                    dim("Set "),
                    Span::styled(t(day.sun.set), Style::default().fg(Color::Rgb(255, 140, 80))),
                ]));
            }
            DayKind::AlwaysUp => lines.push(Line::from(Span::styled("Midnight sun — up all day", Style::default().fg(Color::Yellow)))),
            DayKind::AlwaysDown => lines.push(Line::from(Span::styled("Polar night — no sunrise", Style::default().fg(Color::LightBlue)))),
        }
        let len = day.day_length_secs();
        let delta = len - yesterday.day_length_secs();
        let delta_txt = match delta {
            d if d.abs() < 30 => String::new(),
            d if d.abs() < 60 => format!(" ({}{} s)", if d > 0 { '+' } else { '−' }, d.abs()),
            d => format!(" ({}{} min)", if d > 0 { '+' } else { '−' }, (d.abs() + 30) / 60),
        };
        lines.push(Line::from(vec![
            dim("Day  "),
            Span::styled(format!("{} h {:02} min", len / 3600, len / 60 % 60), Style::default().fg(TEXT)),
            dim(delta_txt),
        ]));
        lines.push(Line::from(vec![dim("Noon "), Span::styled(t(Some(day.noon)), Style::default().fg(TEXT))]));
        if day.golden.kind == DayKind::Normal {
            lines.push(Line::from(vec![dim("Golden hour "), Span::styled(format!("from {}", t(day.golden.set)), Style::default().fg(Color::Rgb(255, 190, 60)))]));
        }
        if day.civil.kind == DayKind::Normal {
            lines.push(Line::from(vec![dim("Dawn "), Span::styled(format!("{:<9}", t(day.civil.rise)), Style::default().fg(TEXT)), dim("Dusk "), Span::styled(t(day.civil.set), Style::default().fg(TEXT))]));
        }
        lines.push(day_strip(&day, now.timestamp(), width, &tz));
        let (name, at, season) = astro::next_season(now.timestamp(), city.lat < 0.0);
        let days = (at - now.timestamp()) as f64 / 86_400.0;
        lines.push(Line::from(dim(format!("{} in {} → {}", name, days_words(days), season.to_lowercase()))));
        lines
    }

    fn fact_lines(&self, now: &DateTime<Local>, pal: &Palette) -> Vec<Line<'static>> {
        let unix = now.timestamp();
        let utc = now.with_timezone(&Utc);
        let iso = now.iso_week();
        let jd = astro::julian_day(unix as f64 + now.timestamp_subsec_millis() as f64 / 1000.0);
        let beats = astro::swatch_beats(unix as f64);
        let zone = super::cities::local_tz_name().unwrap_or("local time");
        let row = |k: &str, v: String| {
            Line::from(vec![Span::styled(format!("{:<8}", k), Style::default().fg(DIM)), Span::styled(v, Style::default().fg(TEXT))])
        };
        vec![
            row("Unix", unix.to_string()),
            row("UTC", utc.format("%Y-%m-%d %H:%M:%S").to_string()),
            row("ISO", format!("{}-W{:02}-{}", iso.year(), iso.week(), now.weekday().number_from_monday())),
            row("Julian", format!("{:.5}", jd)),
            Line::from(vec![Span::styled(format!("{:<8}", "Swatch"), Style::default().fg(DIM)), Span::styled(format!("@{:06.2}", beats), Style::default().fg(pal.accent))]),
            row("Zone", format!("{} ({})", zone, widgets::fmt_utc_offset(now.offset().fix().local_minus_utc()))),
            row("Epoch", format!("{} days since 1970", unix.div_euclid(86_400))),
        ]
    }
}

/// A 24-hour strip for the home city: night, twilight and daylight, with the sun now.
fn day_strip(day: &astro::SunDay, now: i64, width: u16, tz: &chrono_tz::Tz) -> Line<'static> {
    let w = width.saturating_sub(2).max(10) as i64;
    let Some(local_now) = DateTime::from_timestamp(now, 0).map(|d| d.with_timezone(tz)) else { return Line::raw("") };
    let midnight = tz
        .from_local_datetime(&local_now.date_naive().and_hms_opt(0, 0, 0).unwrap_or_default())
        .earliest()
        .map(|d| d.timestamp())
        .unwrap_or(now);
    let within = |e: &astro::SunEvent, t: i64| match e.kind {
        DayKind::AlwaysUp => true,
        DayKind::AlwaysDown => false,
        DayKind::Normal => e.rise.is_some_and(|r| t >= r) && e.set.is_some_and(|s| t < s),
    };
    let now_col = ((now - midnight) * w / 86_400).clamp(0, w - 1);
    let mut spans = vec![Span::raw(" ")];
    for col in 0..w {
        let t = midnight + col * 86_400 / w + 86_400 / w / 2;
        let (ch, color) = if within(&day.golden, t) {
            ("━", Color::Rgb(255, 210, 90))
        } else if within(&day.sun, t) {
            ("━", Color::Rgb(255, 150, 60))
        } else if within(&day.civil, t) {
            ("─", Color::Rgb(150, 110, 170))
        } else {
            ("·", Color::Rgb(70, 80, 130))
        };
        if col == now_col {
            let up = within(&day.sun, now);
            spans.push(Span::styled(if up { "☼" } else { "☾" }, Style::default().fg(if up { Color::Yellow } else { Color::LightBlue }).add_modifier(Modifier::BOLD)));
        } else {
            spans.push(Span::styled(ch, Style::default().fg(color)));
        }
    }
    Line::from(spans)
}

fn days_words(days: f64) -> String {
    match days {
        d if d < 1.0 => format!("{:.0} h", (d * 24.0).max(1.0)),
        d if d < 1.5 => "1 day".into(),
        d => format!("{:.0} days", d),
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(30)
}
