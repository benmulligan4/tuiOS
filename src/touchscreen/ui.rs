//! The pieces the Touchscreen page is built from: tabs, cards, buttons, pages and the dock.
//!
//! Everything sits on neutral greys. Colour is kept for what it says: the accent for what
//! is selected, green for running, red for anything that ends something.

use std::collections::HashSet;
use std::ops::Range;

use ratatui::{
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
    Frame,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app_store::page::wrap_text;
use crate::tuios::app::action_key;

use super::library::Tile;
use super::state::{Screen, TouchscreenState, TsTap};

const GAP: u16 = 1;
const SURFACE: Color = Color::Indexed(235);
const SURFACE_ALT: Color = Color::Indexed(234);
const RAISED: Color = Color::Indexed(238);
pub(super) const RULE: Color = Color::Indexed(238);
const FAINT: Color = Color::Indexed(241);
pub(super) const DIM: Color = Color::Indexed(246);
const TEXT: Color = Color::Indexed(254);
pub(super) const GREEN: Color = Color::Indexed(114);
const RED: Color = Color::Indexed(203);

pub(super) fn plain(colour: Color) -> Style {
    Style::default().fg(colour)
}

pub(super) fn bold(colour: Color) -> Style {
    plain(colour).add_modifier(Modifier::BOLD)
}

/// `text` cut to `width` columns, with an ellipsis when some of it is missing.
fn fit_text(text: &str, width: u16) -> String {
    let width = width as usize;
    if text.width() <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        if out.width() + c.width().unwrap_or(0) + 1 > width {
            break;
        }
        out.push(c);
    }
    if width > 0 {
        out.push('…');
    }
    out
}

/// Share a row out in proportion to `widths`, with a gap between neighbours.
fn spread(area: Rect, widths: &[u16]) -> Vec<Rect> {
    let total = widths.iter().map(|w| *w as u32).sum::<u32>().max(1);
    let room = area.width.saturating_sub(GAP * (widths.len() as u16).saturating_sub(1)) as u32;
    let edge = |taken: u32| (taken * room / total) as u16;
    let mut taken = 0;
    widths
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let start = edge(taken);
            taken += *w as u32;
            let x = area.x + start + i as u16 * GAP;
            Rect { x, width: edge(taken) - start, ..area }.intersection(area)
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Tone {
    Plain,
    /// The main thing to do here.
    Primary,
    /// Ends or undoes something.
    Danger,
}

pub(super) struct Button {
    label: String,
    tap: TsTap,
    tone: Tone,
    enabled: bool,
    /// Just the label, for rows with other buttons right above or below.
    flat: bool,
}

impl Button {
    pub fn new(label: impl Into<String>, tap: TsTap, tone: Tone) -> Self {
        Self { label: label.into(), tap, tone, enabled: true, flat: false }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    fn flat(self, flat: bool) -> Self {
        Self { flat, ..self }
    }

    fn width(&self) -> u16 {
        self.label.width() as u16 + 4
    }
}

/// The Edit button of the screens that can be arranged.
pub(super) fn edit_button(editing: bool) -> Button {
    match editing {
        true => Button::new("Done", TsTap::Edit, Tone::Primary),
        false => Button::new("Edit", TsTap::Edit, Tone::Plain),
    }
}

/// How a screen is divided up, to suit its height.
pub(super) struct Zones {
    pub tabs: Rect,
    pub heading: Rect,
    pub main: Rect,
    pub footer: Rect,
}

impl Zones {
    /// `heading` is how many rows it would like when there is plenty of room.
    pub fn new(area: Rect, heading: u16) -> Self {
        let (tabs, footer) = match area.height {
            0..=7 => (1, 0),
            8..=13 => (2, 1),
            14..=19 => (2, 2),
            _ => (3, 4),
        };
        let heading = if area.height >= 24 { heading } else { heading.min(1) };
        let main = Rect {
            y: area.y + tabs + heading,
            height: area.height.saturating_sub(tabs + heading + footer),
            ..area
        };
        Self {
            tabs: Rect { height: tabs, ..area },
            heading: Rect { y: area.y + tabs, height: heading, ..area },
            main,
            footer: Rect { y: main.bottom(), height: footer, ..area },
        }
    }
}

/// Cards in rows and columns that use the full width.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grid {
    area: Rect,
    cols: u16,
    rows: u16,
    height: u16,
}

/// Card sizes to try, roomiest first: a name with two lines about it, with one, then bare
/// names.
const CARDS: [(u16, u16); 4] = [(30, 5), (24, 4), (18, 3), (12, 1)];

impl Grid {
    /// As many cards of at least `width` columns as there is room for.
    fn new(area: Rect, (width, height): (u16, u16)) -> Self {
        let cols = ((area.width + GAP) / (width + GAP)).max(1);
        Self { area, cols, rows: (area.height / height).max(1), height }
    }

    pub fn exactly(area: Rect, cols: u16, rows: u16) -> Self {
        Self { area, cols, rows, height: area.height / rows }
    }

    /// The roomiest cards that get `want` of them on a page.
    fn card_size(area: Rect, want: usize) -> (u16, u16) {
        let holds = |size: (u16, u16)| {
            let fits = area.width >= size.0 && area.height >= size.1;
            if fits { Self::new(area, size).per_page() } else { 0 }
        };
        let [roomy @ .., names] = CARDS;
        roomy
            .into_iter()
            .find(|size| holds(*size) >= want)
            .or_else(|| roomy.into_iter().rev().find(|size| holds(*size) >= want.min(6)))
            .unwrap_or(names)
    }

    fn per_page(&self) -> usize {
        self.cols as usize * self.rows as usize
    }

    /// Where the `i`th card of a page goes.
    pub fn rect(&self, i: usize) -> Rect {
        let (col, row) = (i as u32 % self.cols as u32, i as u16 / self.cols);
        let edge = |col: u32| self.area.x + (col * (self.area.width + GAP) as u32 / self.cols as u32) as u16;
        let x = edge(col);
        let width = (edge(col + 1) - x).saturating_sub(GAP);
        Rect { x, y: self.area.y + row * self.height, width, height: self.height }.intersection(self.area)
    }
}

pub(super) struct Card {
    pub tap: TsTap,
    pub title: String,
    pub about: String,
    pub favourite: bool,
    pub running: bool,
    /// Hidden from the page, and only listed while arranging.
    pub hidden: bool,
    /// In hand while arranging, or the current choice in a list.
    pub held: bool,
}

impl Card {
    pub fn new(tap: TsTap, title: impl Into<String>, about: impl Into<String>) -> Self {
        let (title, about) = (title.into(), about.into());
        Self { tap, title, about, favourite: false, running: false, hidden: false, held: false }
    }

    /// The card for a tile, which opens it or picks it up.
    pub fn for_tile(tile: &Tile, ts: &TouchscreenState, about: String, live: &HashSet<String>) -> Self {
        let action = tile.action.clone();
        Self {
            favourite: tile.favourite,
            running: live.contains(action_key(&tile.action)),
            hidden: tile.hidden,
            held: ts.picked.as_ref() == Some(&tile.action),
            ..Self::new(if ts.editing { TsTap::Pick(action) } else { TsTap::Open(action) }, &tile.label, about)
        }
    }
}

/// What a frame is drawn with.
pub(super) struct Ui<'a, 'b> {
    pub frame: &'a mut Frame<'b>,
    pub ts: &'a mut TouchscreenState,
    pub accent: Color,
}

impl Ui<'_, '_> {
    pub fn text(&mut self, area: Rect, text: &str, style: Style, align: Alignment) {
        if !area.is_empty() {
            let text = fit_text(text, area.width);
            self.frame.render_widget(Paragraph::new(text).style(style).alignment(align), area);
        }
    }

    fn rule(&mut self, row: Rect) {
        self.text(row, &"─".repeat(row.width as usize), plain(RULE), Alignment::Left);
    }

    /// Fill `rect` and return the rows for text. From three rows up, the first and last are
    /// half as tall, which pads the text and keeps stacked neighbours apart.
    fn surface(&mut self, rect: Rect, fill: Color) -> Rect {
        let mut face = rect;
        if rect.height >= 3 {
            let edge = |half: &str| Paragraph::new(half.repeat(rect.width as usize)).style(plain(fill));
            self.frame.render_widget(edge("▄"), Rect { height: 1, ..rect });
            self.frame.render_widget(edge("▀"), Rect { y: rect.bottom() - 1, height: 1, ..rect });
            face = Rect { y: rect.y + 1, height: rect.height - 2, ..rect };
        }
        self.frame.render_widget(Block::default().style(Style::default().bg(fill)), face);
        face
    }

    pub fn button(&mut self, rect: Rect, b: &Button) {
        let (ink, fill) = if !b.enabled {
            (FAINT, SURFACE_ALT)
        } else if self.ts.focused(&b.tap) {
            (Color::Black, self.accent)
        } else {
            let ink = match b.tone {
                Tone::Plain => TEXT,
                Tone::Primary => self.accent,
                Tone::Danger => RED,
            };
            (ink, RAISED)
        };
        let focused = b.enabled && self.ts.focused(&b.tap);
        let face = if b.flat && !focused { rect } else { self.surface(rect, fill) };
        let row = Rect { y: face.y + face.height / 2, height: face.height.min(1), ..face };
        self.text(row, &b.label, bold(ink), Alignment::Center);
        if b.enabled {
            self.ts.control(rect, b.tap.clone());
        }
    }

    /// Buttons across the full width, each as wide as its label deserves.
    pub fn button_row(&mut self, area: Rect, buttons: &[Button]) {
        let widths: Vec<u16> = buttons.iter().map(Button::width).collect();
        for (rect, b) in spread(area, &widths).into_iter().zip(buttons) {
            self.button(rect, b);
        }
    }

    /// The screens, with what can be done to the current one on the right.
    pub fn tabs(&mut self, area: Rect, running: usize, action: Option<Button>) {
        let labels = Screen::ALL.map(|screen| match (screen, running) {
            (Screen::Apps, _) => "Apps".to_string(),
            (Screen::System, _) => "System".into(),
            (Screen::Running, 0) => "Running".into(),
            (Screen::Running, n) => format!("Running {}", n),
        });
        let mut widths: Vec<u16> = labels.iter().map(|l| l.width() as u16 + 4).collect();
        let tabs_w: u16 = widths.iter().sum();
        let action_w = action.as_ref().map_or(0, |b| b.width() + GAP);
        // The space between the tabs and the action, when there is any
        let mut slack = area.width.saturating_sub(tabs_w + action_w + 2 * GAP);
        if let Some(b) = &action {
            widths.push(b.width());
        }
        let used = widths.iter().sum::<u16>() + GAP * (widths.len() as u16 - 1);
        let packed = Rect { width: used.min(area.width), ..area };
        slack = slack.min(area.width - packed.width);
        let rects = spread(packed, &widths);

        let label_y = if area.height >= 2 { area.bottom() - 2 } else { area.y };
        let rule = Rect { y: area.bottom().saturating_sub(1), height: 1, ..area };
        if area.height >= 2 {
            self.rule(rule);
        }
        for ((screen, label), rect) in Screen::ALL.into_iter().zip(&labels).zip(&rects) {
            let tap = TsTap::Screen(screen);
            let on = self.ts.screen == screen;
            let style = if self.ts.focused(&tap) {
                bold(Color::Black).bg(self.accent)
            } else if on {
                bold(self.accent)
            } else {
                plain(DIM)
            };
            let row = Rect { y: label_y, height: 1, ..*rect };
            self.text(row, label, style, Alignment::Center);
            if on && area.height >= 2 {
                let line = "━".repeat(rect.width as usize);
                self.text(Rect { y: rule.y, ..row }, &line, plain(self.accent), Alignment::Left);
            }
            self.ts.control(*rect, tap);
        }
        if let (Some(b), Some(rect)) = (action, rects.get(labels.len())) {
            let rect = Rect { x: rect.x + slack, ..*rect };
            let row = Rect { y: label_y, height: 1, ..rect };
            self.button(row, &b);
            // The rows around it count too, being easy to hit by mistake otherwise
            self.ts.enlarge_last(rect);
        }
    }

    /// A title with a quieter note after it, on the last row of `area`.
    pub fn heading(&mut self, area: Rect, title: &str, note: &str) {
        if area.is_empty() {
            return;
        }
        let row = Rect { y: area.bottom() - 1, height: 1, ..area };
        let line = Line::from(vec![Span::styled(title, bold(TEXT)), Span::raw("  "), Span::styled(note, plain(DIM))]);
        self.frame.render_widget(Paragraph::new(line), row);
    }

    /// A field showing the current choice, which opens a list of the others.
    pub fn select(&mut self, area: Rect, value: &str, note: &str, tap: TsTap) {
        let lit = self.ts.focused(&tap);
        let face = self.surface(area, if lit { RAISED } else { SURFACE });
        let row = Rect { x: face.x + 1, width: face.width.saturating_sub(2), height: face.height.min(1), ..face };
        let end = fit_text(&format!("{}  ▾", note), row.width);
        let end_w = end.width() as u16;
        self.text(row, &end, plain(if lit { self.accent } else { DIM }), Alignment::Right);
        let value_row = Rect { width: row.width.saturating_sub(end_w + 1), ..row };
        self.text(value_row, value, bold(if lit { self.accent } else { TEXT }), Alignment::Left);
        self.ts.control(area, tap);
    }

    /// Cards over as many pages as it takes, trying for `want` on each.
    pub fn cards(&mut self, area: Rect, cards: &[Card], want: usize) {
        if area.is_empty() {
            return;
        }
        let mut size = Grid::card_size(area, want.min(cards.len()));
        let line_w = Grid::new(area, size).rect(0).width.saturating_sub(3) as usize;
        if size == CARDS[0] && cards.iter().all(|c| c.about.width() <= line_w) {
            size.1 -= 1;
        }
        let (grid, shown) = self.pages(area, cards.len(), |area| Grid::new(area, size));
        for (i, card) in cards[shown].iter().enumerate() {
            let odd = (i / grid.cols as usize) % 2 == 1;
            self.card(grid.rect(i), card, odd);
        }
    }

    fn card(&mut self, rect: Rect, card: &Card, odd: bool) {
        let focused = self.ts.focused(&card.tap);
        let fill = if card.held {
            self.accent
        } else if focused {
            RAISED
        } else if card.hidden || (rect.height < 3 && odd) {
            // Alternate shades tell rows apart when there is no room for a gap
            SURFACE_ALT
        } else {
            SURFACE
        };
        let (title, about) = match (card.held, card.hidden) {
            (true, _) => (Color::Black, Color::Black),
            (_, true) => (FAINT, FAINT),
            _ if focused => (self.accent, TEXT),
            _ => (TEXT, DIM),
        };
        let face = self.surface(rect, fill);
        if focused && !card.held {
            for y in face.top()..face.bottom() {
                self.text(Rect { y, width: face.width.min(1), height: 1, ..face }, "▌", plain(self.accent), Alignment::Left);
            }
        }
        let inner = Rect { x: face.x + 2, width: face.width.saturating_sub(3), ..face }.intersection(face);

        let mark = |text: &'static str, colour: Color| Span::styled(text, plain(if card.held { Color::Black } else { colour }));
        let mut marks = Vec::new();
        if card.hidden {
            marks.push(mark(" Hidden", DIM));
        }
        if card.favourite {
            marks.push(mark(" ★", DIM));
        }
        if card.running {
            marks.push(mark(" ●", GREEN));
        }
        let marks = Line::from(marks);
        let marks_w = (marks.width() as u16).min(inner.width);
        let first = Rect { height: inner.height.min(1), ..inner };
        self.text(Rect { width: inner.width - marks_w, ..first }, &card.title, bold(title), Alignment::Left);
        self.frame.render_widget(Paragraph::new(marks), Rect { x: inner.right() - marks_w, width: marks_w, ..first });

        let rows = inner.height.saturating_sub(1) as usize;
        if rows > 0 && inner.width > 0 {
            let mut lines = wrap_text(&card.about, inner.width as usize);
            if lines.len() > rows {
                let rest = lines.split_off(rows - 1).join(" ");
                lines.push(rest);
            }
            for (i, line) in lines.iter().enumerate() {
                self.text(Rect { y: inner.y + 1 + i as u16, ..first }, line, plain(about), Alignment::Left);
            }
        }
        self.ts.control(rect, card.tap.clone());
    }

    /// Split `count` cards into pages, with buttons to turn them when there is more than
    /// one. Returns the layout and which cards are on the current page.
    pub fn pages(&mut self, area: Rect, count: usize, grid: impl Fn(Rect) -> Grid) -> (Grid, Range<usize>) {
        let mut layout = grid(area);
        let paged = count > layout.per_page() && area.height > 1;
        let bar_h = if area.height >= 20 { 3 } else { 1 };
        if paged {
            layout = grid(Rect { height: area.height - bar_h, ..area });
        }
        let (page, pages) = self.ts.paginate(count, layout.per_page());
        if paged {
            let bar = Rect { y: area.bottom() - bar_h, height: bar_h, ..area };
            let width = 14.min(bar.width / 3);
            let back = Button::new("‹ Previous", TsTap::Flip(false), Tone::Plain).enabled(page > 0).flat(bar_h == 1);
            let next = Button::new("Next ›", TsTap::Flip(true), Tone::Plain).enabled(page + 1 < pages).flat(bar_h == 1);
            self.button(Rect { width, ..bar }, &back);
            self.button(Rect { x: bar.right() - width, width, ..bar }, &next);
            let middle = Rect { x: bar.x + width, y: bar.y + bar_h / 2, width: bar.width - 2 * width, height: 1 };
            let long = format!("Page {} of {}", page + 1, pages);
            let label = if long.width() < middle.width as usize { long } else { format!("{}/{}", page + 1, pages) };
            self.text(middle, &label, plain(DIM), Alignment::Center);
        }
        let first = page * layout.per_page();
        (layout, first..(first + layout.per_page()).min(count))
    }

    /// A message where the cards would be, with a button that leads somewhere.
    pub fn empty(&mut self, area: Rect, title: &str, about: &str, way_out: Button) {
        let tall = area.height >= 9;
        let lines = wrap_text(about, area.width.saturating_sub(4).clamp(1, 60) as usize);
        let button_h = if tall { 3 } else { 1 };
        let height = lines.len() as u16 + 2 + button_h;
        let mut row = Rect { y: area.y + area.height.saturating_sub(height) / 2, height: 1, ..area };
        self.text(row.intersection(area), title, bold(TEXT), Alignment::Center);
        for line in &lines {
            row.y += 1;
            self.text(row.intersection(area), line, plain(DIM), Alignment::Center);
        }
        let width = (way_out.width() + 4).min(area.width);
        let x = area.x + (area.width - width) / 2;
        self.button(Rect { x, y: row.y + 2, width, height: button_h }.intersection(area), &way_out);
    }

    // ── Footer ───────────────────────────────────────────────────────────

    /// Draw the line above the footer when there is room, and return the rest of it.
    fn footer(&mut self, area: Rect) -> Rect {
        if area.height < 2 {
            return area;
        }
        self.rule(Rect { height: 1, ..area });
        Rect { y: area.y + 1, height: area.height - 1, ..area }
    }

    /// The favourites, one tap away on every screen.
    pub fn dock(&mut self, area: Rect, live: &HashSet<String>) {
        if area.is_empty() {
            return;
        }
        let mut area = self.footer(area);
        let middle = |area: Rect| Rect { y: area.y + area.height / 2, height: 1, ..area };
        if self.ts.library.dock.is_empty() {
            let hint = "No favourites yet. Tap Edit on Apps, pick an app, then Pin.";
            self.text(middle(area), hint, plain(FAINT), Alignment::Left);
            return;
        }
        if area.width >= 80 {
            self.text(middle(area), "Favourites", plain(DIM), Alignment::Left);
            area = Rect { x: area.x + 12, width: area.width - 12, ..area };
        }
        let mut buttons: Vec<Button> = self
            .ts
            .library
            .dock
            .iter()
            .map(|t| {
                let dot = if live.contains(action_key(&t.action)) { "● " } else { "" };
                Button::new(format!("{}{}", dot, fit_text(&t.label, 16)), TsTap::Dock(t.action.clone()), Tone::Plain)
            })
            .collect();
        let width = |buttons: &[Button]| buttons.iter().map(|b| b.width() + GAP).sum::<u16>();
        let mut left_out = 0;
        // The last button stands in for whatever does not fit
        while width(&buttons) + if left_out > 0 { 8 } else { 0 } > area.width + GAP && buttons.len() > 1 {
            buttons.pop();
            left_out += 1;
        }
        if left_out > 0 {
            buttons.push(Button::new(format!("+{}", left_out), TsTap::Favourites, Tone::Primary));
        }
        // Easier to hit when a few favourites share the spare room, up to a point
        let natural = width(&buttons).saturating_sub(GAP);
        let room = Rect { width: area.width.min(natural + 8 * buttons.len() as u16), ..area };
        self.button_row(room, &buttons);
    }

    /// The buttons shown in place of the dock while arranging.
    pub fn toolbar(&mut self, area: Rect) {
        if area.is_empty() {
            return;
        }
        let area = self.footer(area);
        let held = self.ts.picked.as_ref().and_then(|p| self.ts.library.find(p));
        let (any, pinned, hidden) = (held.is_some(), held.is_some_and(|t| t.favourite), held.is_some_and(|t| t.hidden));
        let tool = |label: &str, tap: TsTap| Button::new(label, tap, Tone::Plain).enabled(any);
        let mut buttons = vec![tool("‹ Move", TsTap::Move(false)), tool("Move ›", TsTap::Move(true))];
        if self.ts.screen == Screen::Apps {
            buttons.push(tool(if pinned { "Unpin" } else { "Pin" }, TsTap::Pin));
        }
        buttons.push(tool(if hidden { "Show" } else { "Hide" }, TsTap::Hide));
        buttons.push(Button::new("Reset", TsTap::Reset, Tone::Danger));
        self.button_row(area, &buttons);
    }

    /// The heading while arranging: what to do next.
    pub fn arranging(&mut self, area: Rect) {
        let held = self.ts.picked.as_ref().and_then(|p| self.ts.library.find(p)).map(|t| t.label.clone());
        match held {
            Some(label) => self.heading(area, &format!("Moving {}", label), "Tap where it should go"),
            None => self.heading(area, "Edit layout", "Tap a card to pick it up"),
        }
    }

    // ── Sidebar ──────────────────────────────────────────────────────────

    /// A list down the side. `more` opens the full list when this one is cut short.
    pub fn sidebar(&mut self, area: Rect, entries: &[(TsTap, String, usize)], current: &TsTap, more: TsTap) {
        if area.is_empty() || entries.is_empty() {
            return;
        }
        let each = (area.height / entries.len() as u16).clamp(1, 3);
        let fits = (area.height / each) as usize;
        let shown = if entries.len() > fits { fits - 1 } else { entries.len() };
        let mut rect = Rect { height: each, ..area };
        for (tap, label, count) in &entries[..shown] {
            self.sidebar_row(rect, tap.clone(), label, &count.to_string(), tap == current);
            rect.y += each;
        }
        if shown < entries.len() {
            self.sidebar_row(rect, more, "More…", "", false);
        }
    }

    fn sidebar_row(&mut self, rect: Rect, tap: TsTap, label: &str, count: &str, on: bool) {
        let focused = self.ts.focused(&tap);
        // Two rows are one of text and a gap below it, where a tap still counts
        let mut face = Rect { height: if rect.height == 2 { 1 } else { rect.height }, ..rect };
        if on || focused {
            face = self.surface(face, if focused { RAISED } else { SURFACE });
        } else if face.height >= 3 {
            face = Rect { y: face.y + 1, height: 1, ..face };
        }
        if on {
            self.text(Rect { width: face.width.min(1), ..face }, "▌", plain(self.accent), Alignment::Left);
        }
        let row = Rect { x: face.x + 2, width: face.width.saturating_sub(3), ..face }.intersection(face);
        let style = if on || focused { bold(if focused { self.accent } else { TEXT }) } else { plain(DIM) };
        let count_w = count.width() as u16;
        self.text(row, count, plain(FAINT), Alignment::Right);
        self.text(Rect { width: row.width.saturating_sub(count_w + 1), ..row }, label, style, Alignment::Left);
        self.ts.control(rect, tap);
    }
}
