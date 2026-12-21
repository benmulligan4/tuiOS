//! Clock — shared drawing helpers: theme colours, formatting, blocks, bars,
//! the progress ring, the moon disc and the month calendar.

use super::model::Theme;
use chrono::{Datelike, NaiveDate};
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::canvas::{Canvas, Points};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};
use ratatui::Frame;
use std::f64::consts::PI;

pub const DIM: Color = Color::DarkGray;
pub const TEXT: Color = Color::Gray;

// ---------------------------------------------------------------------------
// Colours
// ---------------------------------------------------------------------------

pub fn hsv(h: f64, s: f64, v: f64) -> Color {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |f: f64| ((f + m) * 255.0).round() as u8;
    Color::Rgb(to(r), to(g), to(b))
}

pub fn lerp(a: Color, b: Color, t: f64) -> Color {
    match (a, b) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let t = t.clamp(0.0, 1.0);
            let mix = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round() as u8;
            Color::Rgb(mix(r1, r2), mix(g1, g2), mix(b1, b2))
        }
        _ if t < 0.5 => a,
        _ => b,
    }
}

/// Colours for the current theme at the current moment (the rainbow drifts).
#[derive(Clone, Copy)]
pub struct Palette {
    pub theme: Theme,
    /// Main highlight colour.
    pub accent: Color,
    /// Secondary, quieter colour.
    pub soft: Color,
    /// Unlit LCD segments, tracks of progress bars.
    pub ghost: Color,
    from: Color,
    to: Color,
    hue: f64,
}

impl Palette {
    pub fn new(theme: Theme, now_ms: i64) -> Self {
        let rgb = Color::Rgb;
        let hue = (now_ms as f64 / 60.0).rem_euclid(360.0);
        let (from, to, soft, ghost) = match theme {
            Theme::Cyan => (rgb(80, 220, 255), rgb(120, 150, 255), rgb(60, 150, 180), rgb(22, 48, 58)),
            Theme::Amber => (rgb(255, 190, 40), rgb(255, 130, 20), rgb(190, 120, 30), rgb(58, 38, 8)),
            Theme::Matrix => (rgb(60, 255, 120), rgb(0, 200, 90), rgb(40, 160, 80), rgb(10, 48, 22)),
            Theme::Violet => (rgb(200, 140, 255), rgb(255, 120, 210), rgb(150, 100, 210), rgb(44, 30, 66)),
            Theme::Sunset => (rgb(255, 95, 110), rgb(255, 200, 110), rgb(220, 120, 100), rgb(64, 30, 32)),
            Theme::Rainbow => (hsv(hue, 0.75, 1.0), hsv(hue + 120.0, 0.75, 1.0), hsv(hue + 60.0, 0.5, 0.8), rgb(42, 42, 48)),
        };
        Self { theme, accent: lerp(from, to, 0.3), soft, ghost, from, to, hue }
    }

    /// Colour of column `x` of something `width` wide (a left→right gradient).
    pub fn at(&self, x: u16, width: u16) -> Color {
        let t = x as f64 / width.max(1) as f64;
        if self.theme == Theme::Rainbow {
            hsv(self.hue + t * 300.0, 0.75, 1.0)
        } else {
            lerp(self.from, self.to, t)
        }
    }
}

// ---------------------------------------------------------------------------
// Formatting
// ---------------------------------------------------------------------------

/// "14:05" / "2:05" (12-hour has no leading zero) plus "AM"/"PM" in 12-hour mode.
pub fn clock_digits(h: u32, m: u32, s: u32, use_24h: bool, secs: bool) -> (String, Option<&'static str>) {
    let (hh, suffix) = if use_24h {
        (format!("{:02}", h), None)
    } else {
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        (format!("{}", h12), Some(if h < 12 { "AM" } else { "PM" }))
    };
    let mut s_out = format!("{}:{:02}", hh, m);
    if secs {
        s_out.push_str(&format!(":{:02}", s));
    }
    (s_out, suffix)
}

pub fn fmt_hm(h: u32, m: u32, use_24h: bool) -> String {
    match clock_digits(h, m, 0, use_24h, false) {
        (t, Some(ampm)) => format!("{} {}", t, ampm.to_lowercase()),
        (t, None) => t,
    }
}

pub fn fmt_time<T: chrono::Timelike>(t: &T, use_24h: bool) -> String {
    fmt_hm(t.hour(), t.minute(), use_24h)
}

/// Stopwatch style: "04:07.38" or "1:04:07.38".
pub fn fmt_stopwatch(ms: i64) -> String {
    let ms = ms.max(0);
    let (h, m, s, cs) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms / 10 % 100);
    if h > 0 { format!("{}:{:02}:{:02}.{:02}", h, m, s, cs) } else { format!("{:02}:{:02}.{:02}", m, s, cs) }
}

/// Countdown style, rounded up so it shows 0:00 only at the very end: "4:59", "1:04:59".
pub fn fmt_countdown(ms: i64) -> String {
    let total = (ms.max(0) + 999) / 1000;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 { format!("{}:{:02}:{:02}", h, m, s) } else { format!("{:02}:{:02}", m, s) }
}

/// "1 h 5 min", "3 min", "45 s", "1 min 30 s".
pub fn fmt_duration_words(ms: i64) -> String {
    let total = ms.max(0) / 1000;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{} h", h));
    }
    if m > 0 {
        parts.push(format!("{} min", m));
    }
    if s > 0 && h == 0 {
        parts.push(format!("{} s", s));
    }
    if parts.is_empty() { "0 s".into() } else { parts.join(" ") }
}

/// "in 7 h 12 min", "in 3 min", "in under a minute", "in 2 days 3 h".
pub fn fmt_until(secs: i64) -> String {
    if secs < 60 {
        return "in under a minute".into();
    }
    let mins = (secs + 59) / 60;
    let (d, h, m) = (mins / 1440, mins / 60 % 24, mins % 60);
    let mut parts = Vec::new();
    if d > 0 {
        parts.push(format!("{} day{}", d, if d == 1 { "" } else { "s" }));
    }
    if h > 0 {
        parts.push(format!("{} h", h));
    }
    if m > 0 && d == 0 {
        parts.push(format!("{} min", m));
    }
    format!("in {}", parts.join(" "))
}

fn hm_offset(secs: i32) -> String {
    let sign = if secs < 0 { '−' } else { '+' };
    let a = secs.unsigned_abs();
    if a % 3600 == 0 { format!("{}{}", sign, a / 3600) } else { format!("{}{}:{:02}", sign, a / 3600, a / 60 % 60) }
}

/// "UTC+5:45", "UTC−3", "UTC".
pub fn fmt_utc_offset(secs: i32) -> String {
    if secs == 0 { "UTC".into() } else { format!("UTC{}", hm_offset(secs)) }
}

/// Difference from home: "+5:45 h", "−3 h", "same".
pub fn fmt_diff(secs: i32) -> String {
    if secs == 0 { "same".into() } else { format!("{} h", hm_offset(secs)) }
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else if max == 0 {
        String::new()
    } else {
        let mut out: String = s.chars().take(max - 1).collect();
        out.push('…');
        out
    }
}

pub fn ordinal(n: u32) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{}{}", n, suffix)
}

// ---------------------------------------------------------------------------
// Layout and widgets
// ---------------------------------------------------------------------------

pub fn pane(title: &str, color: Color) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(color))
        .title(Span::styled(format!(" {} ", title), Style::default().fg(color).add_modifier(Modifier::BOLD)))
}

/// A pane for plain text, with a column of breathing room on each side.
pub fn text_pane(title: &str, color: Color) -> Block<'static> {
    pane(title, color).padding(Padding::horizontal(1))
}

pub fn dialog(title: &str, color: Color) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(color))
        .style(Style::default().bg(Color::Black))
        .title(Span::styled(format!(" {} ", title), Style::default().fg(color).add_modifier(Modifier::BOLD)))
}

pub fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h)
}

pub fn button(label: &str, selected: bool, color: Color) -> Span<'static> {
    if selected {
        Span::styled(format!(" {} ", label), Style::default().fg(Color::Black).bg(color).add_modifier(Modifier::BOLD))
    } else {
        Span::styled(format!("[{}]", label), Style::default().fg(color))
    }
}

pub fn key(k: &str) -> Span<'static> {
    Span::styled(k.to_string(), Style::default().fg(Color::Yellow))
}

pub fn dim(s: impl Into<String>) -> Span<'static> {
    Span::styled(s.into(), Style::default().fg(DIM))
}

/// A smooth horizontal bar using eighth blocks.
pub fn bar(width: u16, frac: f64, color: Color, track: Color) -> Vec<Span<'static>> {
    const EIGHTHS: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let width = width as usize;
    let eighths = ((frac.clamp(0.0, 1.0) * width as f64 * 8.0).round()) as usize;
    let full = (eighths / 8).min(width);
    let part = if full < width { EIGHTHS[eighths % 8] } else { "" };
    let rest = width - full - usize::from(!part.is_empty());
    let mut spans = vec![Span::styled("█".repeat(full), Style::default().fg(color))];
    if !part.is_empty() {
        spans.push(Span::styled(part, Style::default().fg(color).bg(track)));
    }
    spans.push(Span::styled(" ".repeat(rest), Style::default().bg(track)));
    spans
}

/// A circular progress ring filling clockwise from 12 o'clock, drawn as the
/// largest circle that fits in `area`. Returns the inner area for a label.
pub fn ring(frame: &mut Frame, area: Rect, frac: f64, color: Color, track: Color) -> Rect {
    let rows = area.height.min(area.width / 2);
    if rows < 3 {
        return area;
    }
    let sq = centered(area, rows * 2, rows);
    let frac = frac.clamp(0.0, 1.0);
    let steps = (rows as usize * 40).max(120);
    let mut lit = Vec::with_capacity(steps * 3);
    let mut dark = Vec::with_capacity(steps * 3);
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let a = PI / 2.0 - 2.0 * PI * t;
        for r in [0.86, 0.93, 1.0] {
            let p = (r * a.cos(), r * a.sin());
            if t <= frac { lit.push(p) } else { dark.push(p) }
        }
    }
    let canvas = Canvas::default()
        .marker(Marker::Braille)
        .x_bounds([-1.05, 1.05])
        .y_bounds([-1.05, 1.05])
        .paint(move |ctx| {
            ctx.draw(&Points { coords: &dark, color: track });
            ctx.layer();
            ctx.draw(&Points { coords: &lit, color });
        });
    frame.render_widget(canvas, sq);
    let inner_h = (rows as f64 * 0.62) as u16;
    centered(sq, (rows as f64 * 2.0 * 0.66) as u16, inner_h.max(1))
}

/// The moon as a lit/unlit braille disc for `phase` (0 new → 0.5 full → 1).
pub fn moon(frame: &mut Frame, area: Rect, phase: f64, lit: Color, unlit: Color) {
    let rows = area.height.min(area.width / 2);
    if rows == 0 {
        return;
    }
    let sq = centered(area, rows * 2, rows);
    let (dots_x, dots_y) = (sq.width as i32 * 2, sq.height as i32 * 4);
    let k = (2.0 * PI * phase).cos();
    let (mut on, mut off) = (Vec::new(), Vec::new());
    for iy in 0..dots_y {
        for ix in 0..dots_x {
            let x = (ix as f64 + 0.5) / dots_x as f64 * 2.0 - 1.0;
            let y = (iy as f64 + 0.5) / dots_y as f64 * 2.0 - 1.0;
            if x * x + y * y > 1.0 {
                continue;
            }
            let edge = (1.0 - y * y).sqrt();
            let is_lit = if phase < 0.5 { x > k * edge } else { x < -k * edge };
            if is_lit { on.push((x, y)) } else { off.push((x, y)) }
        }
    }
    let canvas = Canvas::default()
        .marker(Marker::Braille)
        .x_bounds([-1.0, 1.0])
        .y_bounds([-1.0, 1.0])
        .paint(move |ctx| {
            ctx.draw(&Points { coords: &off, color: unlit });
            ctx.layer();
            ctx.draw(&Points { coords: &on, color: lit });
        });
    frame.render_widget(canvas, sq);
}

/// A month calendar (with ISO week numbers) highlighting `today`. 23 columns wide.
pub fn month_lines(month_of: NaiveDate, today: NaiveDate, accent: Color, marked: &dyn Fn(NaiveDate) -> bool) -> Vec<Line<'static>> {
    let first = month_of.with_day(1).unwrap_or(month_of);
    let title = first.format("%B %Y").to_string();
    let mut lines = vec![
        Line::from(Span::styled(format!("{:^23}", title), Style::default().fg(accent).add_modifier(Modifier::BOLD))),
        Line::from(vec![dim("Wk "), Span::styled("Mo Tu We Th Fr ", Style::default().fg(TEXT)), dim("Sa Su")]),
    ];
    let mut day = first - chrono::Duration::days(first.weekday().num_days_from_monday() as i64);
    while day.month() == first.month() || day < first {
        let mut spans = vec![dim(format!("{:>2} ", day.iso_week().week()))];
        for i in 0..7 {
            let d = day + chrono::Duration::days(i);
            let text = if d.month() == first.month() { format!("{:>2}", d.day()) } else { "  ".into() };
            let mut style = Style::default().fg(if i >= 5 { DIM } else { TEXT });
            if d.month() == first.month() && marked(d) {
                style = style.fg(accent).add_modifier(Modifier::UNDERLINED);
            }
            if d == today {
                style = Style::default().fg(Color::Black).bg(accent).add_modifier(Modifier::BOLD);
            }
            spans.push(Span::styled(text, style));
            if i < 6 {
                spans.push(Span::raw(" "));
            }
        }
        lines.push(Line::from(spans));
        day += chrono::Duration::days(7);
    }
    lines
}

pub fn paragraph_center(lines: Vec<Line<'static>>) -> Paragraph<'static> {
    Paragraph::new(lines).alignment(Alignment::Center)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting() {
        assert_eq!(clock_digits(0, 5, 9, false, true), ("12:05:09".into(), Some("AM")));
        assert_eq!(clock_digits(13, 5, 9, true, false), ("13:05".into(), None));
        assert_eq!(fmt_hm(15, 30, false), "3:30 pm");
        assert_eq!(fmt_stopwatch(3_723_456), "1:02:03.45");
        assert_eq!(fmt_stopwatch(61_230), "01:01.23");
        assert_eq!(fmt_countdown(299_001), "05:00");
        assert_eq!(fmt_countdown(0), "00:00");
        assert_eq!(fmt_duration_words(90_000), "1 min 30 s");
        assert_eq!(fmt_duration_words(3_900_000), "1 h 5 min");
        assert_eq!(fmt_until(7 * 3600 + 11 * 60 + 30), "in 7 h 12 min");
        assert_eq!(fmt_utc_offset(5 * 3600 + 45 * 60), "UTC+5:45");
        assert_eq!(fmt_diff(-3 * 3600), "−3 h");
        assert_eq!(ordinal(22), "22nd");
        assert_eq!(ordinal(13), "13th");
    }

    #[test]
    fn bar_fills_with_eighths() {
        let text: String = bar(4, 0.5, Color::White, Color::Black).iter().map(|s| s.content.to_string()).collect();
        assert_eq!(text, "██  ");
        let text: String = bar(4, 0.53, Color::White, Color::Black).iter().map(|s| s.content.to_string()).collect();
        assert_eq!(text, "██▏ ");
        assert_eq!(bar(4, 1.0, Color::White, Color::Black).iter().map(|s| s.content.chars().count()).sum::<usize>(), 4);
    }

    #[test]
    fn calendar_has_week_numbers_and_all_days() {
        let d = NaiveDate::from_ymd_opt(2026, 3, 15).unwrap();
        let lines = month_lines(d, d, Color::Cyan, &|_| false);
        let text: Vec<String> = lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
        assert!(text[0].contains("March 2026"));
        assert!(text.iter().any(|l| l.contains("31")), "{:?}", text);
        assert!(text.iter().all(|l| l.chars().count() <= 23));
    }
}
