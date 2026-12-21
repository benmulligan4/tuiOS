//! Clock — big digits for the digital face, stopwatch and timers.
//!
//! Glyphs are 3×5 pixel bitmaps drawn with half blocks, so one terminal row holds
//! two pixel rows. The renderer picks the largest scale that fits the space.

use super::model::DigitStyle;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

const H: usize = 5;

fn glyph(c: char) -> &'static [&'static str; H] {
    match c {
        '0' => &["###", "#.#", "#.#", "#.#", "###"],
        '1' => &["..#", "..#", "..#", "..#", "..#"],
        '2' => &["###", "..#", "###", "#..", "###"],
        '3' => &["###", "..#", "###", "..#", "###"],
        '4' => &["#.#", "#.#", "###", "..#", "..#"],
        '5' => &["###", "#..", "###", "..#", "###"],
        '6' => &["###", "#..", "###", "#.#", "###"],
        '7' => &["###", "..#", "..#", "..#", "..#"],
        '8' => &["###", "#.#", "###", "#.#", "###"],
        '9' => &["###", "#.#", "###", "..#", "###"],
        '-' => &["...", "...", "###", "...", "..."],
        ':' => &[".", "#", ".", "#", "."],
        '.' => &[".", ".", ".", ".", "#"],
        _ => &[".", ".", ".", ".", "."],
    }
}

/// Pixels that an LCD would show faintly: segments of "8" this glyph doesn't use.
fn ghost(c: char, row: usize, col: usize) -> bool {
    (c.is_ascii_digit() || c == '-') && glyph('8')[row].as_bytes()[col] == b'#'
}

fn glyph_w(c: char) -> usize {
    glyph(c)[0].len()
}

/// Size of one font pixel: `w` terminal columns by `h` half-rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scale {
    pub w: u16,
    pub h: u16,
}

/// Largest first.
pub const SCALES: [Scale; 7] = [
    Scale { w: 8, h: 8 },
    Scale { w: 6, h: 6 },
    Scale { w: 4, h: 4 },
    Scale { w: 3, h: 3 },
    Scale { w: 2, h: 2 },
    Scale { w: 2, h: 1 },
    Scale { w: 1, h: 1 },
];

impl Scale {
    fn gap(self) -> u16 {
        (self.w / 2).max(1)
    }

    pub fn width(self, text: &str) -> u16 {
        let n = text.chars().count() as u16;
        let pixels: u16 = text.chars().map(|c| glyph_w(c) as u16 * self.w).sum();
        pixels + self.gap() * n.saturating_sub(1)
    }

    pub fn height(self) -> u16 {
        (H as u16 * self.h).div_ceil(2)
    }
}

/// The biggest scale at which `text` fits in `w`×`h` cells.
pub fn fit(text: &str, w: u16, h: u16) -> Option<Scale> {
    SCALES.into_iter().find(|s| s.width(text) <= w && s.height() <= h)
}

#[derive(Clone, Copy, PartialEq)]
enum Px {
    Off,
    On,
    Ghost,
}

/// Render `text`. `paint(x, width)` gives the colour for column `x` (for gradients);
/// colons are drawn only when `colon_on` (so they can blink).
pub fn render(
    text: &str,
    scale: Scale,
    style: DigitStyle,
    colon_on: bool,
    paint: &dyn Fn(u16, u16) -> Color,
    ghost_color: Color,
) -> Vec<Line<'static>> {
    let width = scale.width(text) as usize;
    let half_rows = H * scale.h as usize;
    let mut grid = vec![vec![Px::Off; width]; half_rows + 1];
    let mut x0 = 0usize;
    for c in text.chars() {
        let g = glyph(c);
        for (row, bits) in g.iter().enumerate() {
            for (col, b) in bits.bytes().enumerate() {
                let px = if b == b'#' && (c != ':' || colon_on) {
                    Px::On
                } else if style == DigitStyle::Lcd && ghost(c, row, col) {
                    Px::Ghost
                } else {
                    Px::Off
                };
                for dy in 0..scale.h as usize {
                    for dx in 0..scale.w as usize {
                        grid[row * scale.h as usize + dy][x0 + col * scale.w as usize + dx] = px;
                    }
                }
            }
        }
        x0 += glyph_w(c) * scale.w as usize + scale.gap() as usize;
    }

    let rows = half_rows.div_ceil(2);
    (0..rows)
        .map(|r| {
            let spans: Vec<Span> = (0..width)
                .map(|x| {
                    let (top, bottom) = (grid[2 * r][x], grid[2 * r + 1][x]);
                    let fg = paint(x as u16, width as u16);
                    cell(top, bottom, style, fg, ghost_color)
                })
                .collect();
            Line::from(spans)
        })
        .collect()
}

fn cell(top: Px, bottom: Px, style: DigitStyle, fg: Color, ghost: Color) -> Span<'static> {
    let color = |p: Px| if p == Px::On { fg } else { ghost };
    if style == DigitStyle::Dots {
        let on = |p: Px| p != Px::Off;
        let lit = if top == Px::On || bottom == Px::On { fg } else { ghost };
        let symbol = match (on(top), on(bottom)) {
            (true, true) => "⣿",
            (true, false) => "⠛",
            (false, true) => "⣤",
            (false, false) => " ",
        };
        return Span::styled(symbol, Style::default().fg(lit));
    }
    match (top, bottom) {
        (Px::Off, Px::Off) => Span::raw(" "),
        (t, b) if t == b => Span::styled("█", Style::default().fg(color(t))),
        (t, Px::Off) => Span::styled("▀", Style::default().fg(color(t))),
        (Px::Off, b) => Span::styled("▄", Style::default().fg(color(b))),
        (t, b) => Span::styled("▀", Style::default().fg(color(t)).bg(color(b))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line]) -> String {
        lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn half_block_rendering() {
        let lines = render("1:0", Scale { w: 1, h: 1 }, DigitStyle::Solid, true, &|_, _| Color::White, Color::DarkGray);
        assert_eq!(text(&lines), "  █ ▄ █▀█\n  █ ▄ █ █\n  ▀   ▀▀▀");
        let blink = render("1:0", Scale { w: 1, h: 1 }, DigitStyle::Solid, false, &|_, _| Color::White, Color::DarkGray);
        assert!(!text(&blink).contains('▄'), "colon hidden on the off beat");
    }

    #[test]
    fn fit_picks_the_largest_scale_that_fits() {
        assert_eq!(fit("12:34", 200, 40), Some(SCALES[0]));
        let s = fit("12:34:56", 60, 10).unwrap();
        assert!(s.width("12:34:56") <= 60 && s.height() <= 10);
        assert_eq!(fit("12:34:56", 5, 1), None);
    }

    #[test]
    fn lcd_shows_ghost_segments() {
        let lines = render("1", Scale { w: 1, h: 2 }, DigitStyle::Lcd, true, &|_, _| Color::White, Color::DarkGray);
        assert_eq!(text(&lines).lines().next().unwrap(), "███", "unlit segments of 8 are drawn as ghosts");
    }
}
