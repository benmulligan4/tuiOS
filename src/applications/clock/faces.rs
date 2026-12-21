//! Clock — the four clock faces: digital, analog, binary and word clock.

use super::bigfont;
use super::model::{Face, Settings};
use super::widgets::{self, clock_digits, Palette, DIM, TEXT};
use chrono::{DateTime, Datelike, Local, Timelike};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::canvas::{Canvas, Circle, Line as CLine, Points};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use std::f64::consts::PI;

pub struct FaceCtx<'a> {
    pub now: DateTime<Local>,
    pub settings: &'a Settings,
    pub pal: Palette,
}

impl FaceCtx<'_> {
    fn millis(&self) -> u32 {
        self.now.timestamp_subsec_millis()
    }
}

pub fn draw(frame: &mut Frame, area: Rect, ctx: &FaceCtx) {
    if area.width < 4 || area.height < 1 {
        return;
    }
    match ctx.settings.face {
        Face::Digital => digital(frame, area, ctx),
        Face::Analog => analog(frame, area, ctx),
        Face::Binary => binary(frame, area, ctx),
        Face::Words => words(frame, area, ctx),
    }
}

fn date_line(ctx: &FaceCtx) -> String {
    ctx.now.format("%A, %-d %B %Y").to_string()
}

// ---------------------------------------------------------------------------
// Digital
// ---------------------------------------------------------------------------

fn digital(frame: &mut Frame, area: Rect, ctx: &FaceCtx) {
    let s = ctx.settings;
    let (h, m, sec) = (ctx.now.hour(), ctx.now.minute(), ctx.now.second());
    let colon_on = ctx.millis() < 500;
    // Leave room below for the seconds sweep and the date
    let below = if area.height >= 9 { 3 } else if area.height >= 4 { 1 } else { 0 };
    let room = Rect { height: area.height - below, ..area };

    let mut chosen = None;
    for secs in [s.show_seconds, false] {
        let (text, ampm) = clock_digits(h, m, sec, s.use_24h, secs);
        let ampm_w = if ampm.is_some() { 4 } else { 0 };
        if let Some(scale) = bigfont::fit(&text, room.width.saturating_sub(ampm_w), room.height) {
            chosen = Some((text, ampm, scale));
            break;
        }
        if !s.show_seconds {
            break;
        }
    }
    let Some((text, ampm, scale)) = chosen else {
        let (text, ampm) = clock_digits(h, m, sec, s.use_24h, s.show_seconds);
        let line = Line::from(vec![
            Span::styled(text, Style::default().fg(ctx.pal.accent).add_modifier(Modifier::BOLD)),
            Span::raw(ampm.map(|a| format!(" {}", a)).unwrap_or_default()),
        ]);
        frame.render_widget(widgets::paragraph_center(vec![line]), area);
        return;
    };

    let w = scale.width(&text);
    let ampm_w = if ampm.is_some() { 4 } else { 0 };
    let used_h = scale.height() + below;
    let top = area.y + (area.height - used_h) / 2;
    let left = area.x + (area.width - w - ampm_w) / 2;
    let pal = ctx.pal;
    let lines = bigfont::render(&text, scale, s.digits, colon_on, &|x, width| pal.at(x, width), pal.ghost);
    frame.render_widget(Paragraph::new(lines), Rect::new(left, top, w, scale.height()));
    if let Some(ampm) = ampm {
        let y = if scale.height() > 2 { top + scale.height() - 1 } else { top };
        frame.render_widget(
            Paragraph::new(Span::styled(ampm, Style::default().fg(pal.soft).add_modifier(Modifier::BOLD))),
            Rect::new(left + w + 1, y, 3, 1),
        );
    }
    let mut y = top + scale.height();
    if below >= 3 {
        // A thin bar sweeping across under the digits once a minute
        let frac = (sec as f64 * 1000.0 + ctx.millis() as f64) / 60_000.0;
        let bar_w = w + ampm_w;
        frame.render_widget(Paragraph::new(Line::from(widgets::bar(bar_w, frac, pal.soft, Color::Reset))), Rect::new(left, y + 1, bar_w, 1));
        y += 2;
    }
    if below >= 1 {
        let date = Line::from(Span::styled(date_line(ctx), Style::default().fg(TEXT)));
        frame.render_widget(widgets::paragraph_center(vec![date]), Rect::new(area.x, y, area.width, 1));
    }
}

// ---------------------------------------------------------------------------
// Analog
// ---------------------------------------------------------------------------

fn analog(frame: &mut Frame, area: Rect, ctx: &FaceCtx) {
    let caption = area.height >= 12;
    let face_area = Rect { height: area.height - u16::from(caption), ..area };
    let rows = face_area.height.min(face_area.width / 2);
    if rows < 5 {
        return digital(frame, area, ctx);
    }
    let sq = widgets::centered(face_area, rows * 2, rows);
    let (h, m, s) = (ctx.now.hour() as f64, ctx.now.minute() as f64, ctx.now.second() as f64);
    let ms = ctx.millis() as f64;
    let sec_frac = (s + ms / 1000.0) / 60.0;
    let min_frac = (m + sec_frac) / 60.0;
    let hour_frac = ((h % 12.0) + min_frac) / 12.0;
    let pal = ctx.pal;
    let show_seconds = ctx.settings.show_seconds;
    let day = ctx.now.day();
    let weekday = ctx.now.format("%a").to_string().to_uppercase();
    let numerals: &[(u32, &str)] = if rows >= 22 {
        &[(12, "12"), (1, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5"), (6, "6"), (7, "7"), (8, "8"), (9, "9"), (10, "10"), (11, "11")]
    } else if rows >= 11 {
        &[(12, "12"), (3, "3"), (6, "6"), (9, "9")]
    } else {
        &[]
    };
    let at = |frac: f64, r: f64| {
        let a = PI / 2.0 - 2.0 * PI * frac;
        (r * a.cos(), r * a.sin())
    };
    let canvas = Canvas::default()
        .marker(Marker::Braille)
        .x_bounds([-1.08, 1.08])
        .y_bounds([-1.08, 1.08])
        .paint(move |c| {
            let minute_ticks: Vec<(f64, f64)> = (0..60).filter(|i| i % 5 != 0).map(|i| at(i as f64 / 60.0, 0.97)).collect();
            c.draw(&Points { coords: &minute_ticks, color: DIM });
            c.draw(&Circle { x: 0.0, y: 0.0, radius: 1.04, color: pal.ghost });
            for i in 0..12 {
                let inner = if i % 3 == 0 { 0.82 } else { 0.88 };
                let (x1, y1) = at(i as f64 / 12.0, inner);
                let (x2, y2) = at(i as f64 / 12.0, 1.0);
                c.draw(&CLine::new(x1, y1, x2, y2, if i % 3 == 0 { pal.accent } else { pal.soft }));
            }
            for &(n, label) in numerals {
                let (x, y) = at(n as f64 / 12.0, 0.7);
                let x = x - 0.045 * label.len() as f64;
                c.print(x, y, Span::styled(label, Style::default().fg(TEXT).add_modifier(Modifier::BOLD)));
            }
            if rows >= 14 {
                c.print(0.3, -0.02, Span::styled(format!("{} {}", weekday, day), Style::default().fg(pal.soft)));
            }
            c.layer();
            let hand = |c: &mut ratatui::widgets::canvas::Context, frac: f64, len: f64, tail: f64, width: f64, color: Color| {
                let (dx, dy) = at(frac, 1.0);
                let (px, py) = (-dy, dx);
                let steps = if width > 0.0 { 2 } else { 0 };
                for k in -steps..=steps {
                    let o = width * k as f64 / steps.max(1) as f64;
                    c.draw(&CLine::new(-dx * tail + px * o, -dy * tail + py * o, dx * len + px * o, dy * len + py * o, color));
                }
            };
            hand(c, hour_frac, 0.5, 0.08, 0.035, pal.accent);
            hand(c, min_frac, 0.8, 0.1, 0.018, TEXT);
            if show_seconds {
                hand(c, sec_frac, 0.9, 0.2, 0.0, Color::Rgb(255, 85, 85));
            }
            c.draw(&Circle { x: 0.0, y: 0.0, radius: 0.04, color: Color::Rgb(255, 85, 85) });
        });
    frame.render_widget(canvas, sq);
    if caption {
        let (text, ampm) = clock_digits(ctx.now.hour(), ctx.now.minute(), ctx.now.second(), ctx.settings.use_24h, show_seconds);
        let line = Line::from(vec![
            Span::styled(text, Style::default().fg(pal.accent).add_modifier(Modifier::BOLD)),
            Span::styled(ampm.map(|a| format!(" {}", a)).unwrap_or_default(), Style::default().fg(pal.soft)),
            Span::styled(format!("  ·  {}", date_line(ctx)), Style::default().fg(DIM)),
        ]);
        frame.render_widget(widgets::paragraph_center(vec![line]), Rect::new(area.x, area.bottom() - 1, area.width, 1));
    }
}

// ---------------------------------------------------------------------------
// Binary (binary-coded decimal, one column per digit)
// ---------------------------------------------------------------------------

fn binary(frame: &mut Frame, area: Rect, ctx: &FaceCtx) {
    let (h, m, s) = (ctx.now.hour(), ctx.now.minute(), ctx.now.second());
    let secs = ctx.settings.show_seconds;
    let mut cols: Vec<(u32, u32)> = vec![(h / 10, 2), (h % 10, 4), (m / 10, 3), (m % 10, 4)];
    if secs {
        cols.extend([(s / 10, 3), (s % 10, 4)]);
    }
    let groups = cols.len() as u16 / 2;
    // Pick the biggest bit size that fits: (cell width, cell height, row gap)
    let sizes = [(6u16, 3u16, 1u16), (4, 2, 1), (4, 1, 1), (2, 1, 0)];
    let width_of = |bw: u16| 3 + cols.len() as u16 * bw + groups + (groups - 1) * 3;
    let height_of = |bh: u16, gap: u16| 4 * bh + 3 * gap + 2;
    let extra = 2; // pure-binary line + spacer
    let Some(&(bw, bh, gap)) = sizes.iter().find(|&&(bw, bh, gap)| width_of(bw) <= area.width && height_of(bh, gap) + extra <= area.height)
        .or_else(|| sizes.iter().find(|&&(bw, bh, gap)| width_of(bw) <= area.width && height_of(bh, gap) <= area.height))
    else {
        return digital(frame, area, ctx);
    };
    let total_h = height_of(bh, gap);
    let show_pure = total_h + extra <= area.height;
    let full_h = total_h + if show_pure { extra } else { 0 };
    let w = width_of(bw);
    let x0 = area.x + (area.width - w) / 2;
    let y0 = area.y + (area.height - full_h) / 2;
    let pal = ctx.pal;
    let mut lines: Vec<Line> = Vec::new();
    for (bit_idx, bit) in [8u32, 4, 2, 1].iter().enumerate() {
        for sub in 0..bh {
            let label = if sub == bh / 2 { format!("{:>2} ", bit) } else { "   ".into() };
            let mut spans = vec![widgets::dim(label)];
            for (i, &(digit, bits)) in cols.iter().enumerate() {
                let exists = (4 - bit_idx as u32) <= bits;
                let color = pal.at(i as u16, cols.len() as u16);
                let cell = if !exists {
                    Span::raw(" ".repeat(bw as usize))
                } else if digit & bit != 0 {
                    Span::styled("█".repeat(bw as usize), Style::default().fg(color))
                } else {
                    Span::styled("█".repeat(bw as usize), Style::default().fg(pal.ghost))
                };
                spans.push(cell);
                if i + 1 < cols.len() {
                    spans.push(Span::raw(if i % 2 == 1 { "   " } else { " " }));
                }
            }
            lines.push(Line::from(spans));
        }
        if bit_idx < 3 {
            for _ in 0..gap {
                lines.push(Line::from(""));
            }
        }
    }
    lines.push(Line::from(""));
    let mut digits = vec![Span::raw("   ")];
    for (i, &(digit, _)) in cols.iter().enumerate() {
        digits.push(Span::styled(format!("{:^width$}", digit, width = bw as usize), Style::default().fg(TEXT)));
        if i + 1 < cols.len() {
            digits.push(Span::styled(if i % 2 == 1 { " : " } else { " " }, Style::default().fg(DIM)));
        }
    }
    lines.push(Line::from(digits));
    frame.render_widget(Paragraph::new(lines), Rect::new(x0, y0, w, total_h));
    if show_pure {
        let mut pure = format!("{:05b} : {:06b}", h, m);
        if secs {
            pure.push_str(&format!(" : {:06b}", s));
        }
        let line = Line::from(vec![widgets::dim("pure binary  "), Span::styled(pure, Style::default().fg(pal.soft))]);
        frame.render_widget(widgets::paragraph_center(vec![line]), Rect::new(area.x, y0 + total_h + 1, area.width, 1));
    }
}

// ---------------------------------------------------------------------------
// Word clock
// ---------------------------------------------------------------------------

const GRID: [&str; 10] = [
    "ITLISASAMPM",
    "ACQUARTERDC",
    "TWENTYFIVEX",
    "HALFSTENFTO",
    "PASTERUNINE",
    "ONESIXTHREE",
    "FOURFIVETWO",
    "EIGHTELEVEN",
    "SEVENTWELVE",
    "TENSEOCLOCK",
];

/// (row, start, end) of each word to light for `h:m`, and the phrase in plain English.
pub fn word_cells(h: u32, m: u32, twelve_hour: bool) -> (Vec<(usize, usize, usize)>, String) {
    const HOURS: [(usize, usize, usize, &str); 12] = [
        (8, 5, 11, "twelve"),
        (5, 0, 3, "one"),
        (6, 8, 11, "two"),
        (5, 6, 11, "three"),
        (6, 0, 4, "four"),
        (6, 4, 8, "five"),
        (5, 3, 6, "six"),
        (8, 0, 5, "seven"),
        (7, 0, 5, "eight"),
        (4, 7, 11, "nine"),
        (9, 0, 3, "ten"),
        (7, 5, 11, "eleven"),
    ];
    let five = (2, 6, 10);
    let ten = (3, 5, 8);
    let quarter = [(1, 0, 1), (1, 2, 9)];
    let twenty = (2, 0, 6);
    let half = (3, 0, 4);
    let past = (4, 0, 4);
    let to = (3, 9, 11);
    let m5 = m / 5;
    let mut cells = vec![(0, 0, 2), (0, 3, 5)];
    let (mins, rel): (Vec<(usize, usize, usize)>, &str) = match m5 {
        0 => (vec![], ""),
        1 => (vec![five], "five past"),
        2 => (vec![ten], "ten past"),
        3 => (quarter.to_vec(), "quarter past"),
        4 => (vec![twenty], "twenty past"),
        5 => (vec![twenty, five], "twenty-five past"),
        6 => (vec![half], "half past"),
        7 => (vec![twenty, five], "twenty-five to"),
        8 => (vec![twenty], "twenty to"),
        9 => (quarter.to_vec(), "quarter to"),
        10 => (vec![ten], "ten to"),
        _ => (vec![five], "five to"),
    };
    cells.extend(mins);
    if m5 > 0 {
        cells.push(if m5 <= 6 { past } else { to });
    }
    let hour = if m5 > 6 { (h + 1) % 12 } else { h % 12 };
    let (r, a, b, name) = HOURS[hour as usize];
    cells.push((r, a, b));
    if m5 == 0 {
        cells.push((9, 5, 11));
    }
    if twelve_hour {
        cells.push(if h < 12 { (0, 7, 9) } else { (0, 9, 11) });
    }
    let phrase = if m5 == 0 { format!("It is {} o'clock", name) } else { format!("It is {} {}", rel, name) };
    (cells, phrase)
}

fn words(frame: &mut Frame, area: Rect, ctx: &FaceCtx) {
    let (h, m) = (ctx.now.hour(), ctx.now.minute());
    let (cells, phrase) = word_cells(h, m, !ctx.settings.use_24h);
    let lit = |r: usize, c: usize| cells.iter().any(|&(row, a, b)| row == r && (a..b).contains(&c));
    let reserve = if area.height >= 13 { 3 } else { 0 };
    let avail_h = area.height - reserve;
    let sx = [4u16, 3, 2, 1].into_iter().find(|sx| 11 * sx - (sx - 1) <= area.width).unwrap_or(1);
    let sy = if avail_h >= 19 { 2u16 } else { 1 };
    if avail_h < 10 {
        let line = Line::from(Span::styled(phrase, Style::default().fg(ctx.pal.accent).add_modifier(Modifier::BOLD)));
        frame.render_widget(widgets::paragraph_center(vec![line]), area);
        return;
    }
    let grid_w = 11 * sx - (sx - 1);
    let grid_h = 10 * sy - (sy - 1);
    let x0 = area.x + (area.width - grid_w) / 2;
    let y0 = area.y + (area.height - grid_h - reserve) / 2;
    let pal = ctx.pal;
    let mut lines = Vec::new();
    for (r, row) in GRID.iter().enumerate() {
        let mut spans = Vec::new();
        for (c, ch) in row.chars().enumerate() {
            let style = if lit(r, c) {
                Style::default().fg(pal.at(c as u16, 11)).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(pal.ghost)
            };
            spans.push(Span::styled(ch.to_string(), style));
            if c < 10 {
                spans.push(Span::raw(" ".repeat(sx as usize - 1)));
            }
        }
        lines.push(Line::from(spans));
        if r < 9 {
            for _ in 1..sy {
                lines.push(Line::from(""));
            }
        }
    }
    frame.render_widget(Paragraph::new(lines), Rect::new(x0, y0, grid_w, grid_h));
    if reserve > 0 {
        // Minute dots: the minutes past the last five
        let extra = (m % 5) as usize;
        let dots: Vec<Span> = (0..4)
            .map(|i| Span::styled(if i < extra { "● " } else { "○ " }, Style::default().fg(if i < extra { pal.accent } else { pal.ghost })))
            .collect();
        frame.render_widget(widgets::paragraph_center(vec![Line::from(dots)]), Rect::new(area.x, y0 + grid_h + 1, area.width, 1));
        let text = Line::from(Span::styled(format!("{} · {}", phrase, date_line(ctx)), Style::default().fg(DIM)));
        frame.render_widget(widgets::paragraph_center(vec![text]), Rect::new(area.x, y0 + grid_h + 2, area.width, 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit_words(h: u32, m: u32) -> Vec<String> {
        word_cells(h, m, false).0.iter().map(|&(r, a, b)| GRID[r][a..b].to_string()).collect()
    }

    #[test]
    fn word_clock_phrases() {
        assert_eq!(lit_words(9, 0), ["IT", "IS", "NINE", "OCLOCK"]);
        assert_eq!(lit_words(9, 27), ["IT", "IS", "TWENTY", "FIVE", "PAST", "NINE"]);
        assert_eq!(lit_words(9, 45), ["IT", "IS", "A", "QUARTER", "TO", "TEN"]);
        assert_eq!(lit_words(23, 58), ["IT", "IS", "FIVE", "TO", "TWELVE"]);
        assert_eq!(word_cells(12, 30, false).1, "It is half past twelve");
        assert_eq!(word_cells(14, 10, true).0.last().map(|&(r, a, b)| &GRID[r][a..b]), Some("PM"));
    }
}
