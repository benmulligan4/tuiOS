//! Draws the Touchscreen page: the rail, the Apps screen and the pieces every screen uses.

use std::collections::HashSet;
use std::ops::Range;

use ratatui::{
    layout::{Alignment, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use crate::touch::hits::{self, Scroll};
use crate::tuios::app::action_key;
use crate::tuios::models::TuiosState;
use crate::tuios::sessions::Sessions;

use super::icons::{self, Pixels};
use super::state::{Filter, Screen, TouchscreenState, TsTap};
use super::{running, system};

const GAP: u16 = 1;
const RAIL_W: u16 = 14;
const QUIET: Color = Color::Indexed(240);
const SOLID: Color = Color::Indexed(237);
pub(super) const DIM: Color = Color::Indexed(246);

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub border_style: Style,
    pub border_type: BorderType,
    pub accent: Color,
}

pub fn render(frame: &mut Frame, area: Rect, look: Look, state: &mut TuiosState, sessions: &mut Sessions) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(look.border_type)
        .title(" Touchscreen ")
        .title_alignment(Alignment::Right)
        .style(look.border_style);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    state.touchscreen.begin_frame();
    if inner.width < 10 || inner.height < 3 {
        return;
    }

    let mut ts = std::mem::take(&mut state.touchscreen);
    let body = rail(frame, &mut ts, inner, look.accent, sessions.live_count());
    hits::scroll(body, Scroll::TsPages);
    match ts.screen {
        Screen::Apps => apps(frame, &mut ts, body, look.accent, &sessions.running_keys()),
        Screen::Running => running::render(frame, &mut ts, body, look.accent, sessions),
        Screen::System => system::render(frame, &mut ts, body, look.accent, state, &sessions.running_keys()),
    }
    ts.end_frame();
    state.touchscreen = ts;
}

// ── Shared pieces ────────────────────────────────────────────────────────────

pub(super) fn plain(colour: Color) -> Style {
    Style::default().fg(colour)
}

pub(super) fn bold(colour: Color) -> Style {
    plain(colour).add_modifier(Modifier::BOLD)
}

/// `text` cut to `width` columns, with an ellipsis when some of it is missing.
pub(super) fn fit_text(text: &str, width: u16) -> String {
    let width = width as usize;
    if text.width() <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        if out.width() + unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) + 1 > width {
            break;
        }
        out.push(c);
    }
    if width > 0 {
        out.push('…');
    }
    out
}

pub(super) fn text(frame: &mut Frame, area: Rect, text: &str, style: Style, align: Alignment) {
    if !area.is_empty() {
        frame.render_widget(Paragraph::new(fit_text(text, area.width)).style(style).alignment(align), area);
    }
}

pub(super) struct Button {
    pub label: String,
    /// None greys it out.
    pub tap: Option<TsTap>,
    pub colour: Color,
    pub on: bool,
}

impl Button {
    pub fn new(label: impl Into<String>, tap: TsTap, colour: Color) -> Self {
        Self { label: label.into(), tap: Some(tap), colour, on: false }
    }

    fn width(&self) -> u16 {
        self.label.width() as u16 + 4
    }
}

pub(super) fn button(frame: &mut Frame, ts: &mut TouchscreenState, rect: Rect, b: &Button, accent: Color) {
    let lit = b.on || b.tap.as_ref().is_some_and(|t| ts.focused(t));
    let colour = if b.tap.is_none() { QUIET } else { b.colour };
    if rect.height >= 3 {
        let edge = if lit { accent } else if b.tap.is_none() { SOLID } else { colour };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(if lit { BorderType::Thick } else { BorderType::Rounded })
            .border_style(plain(edge));
        frame.render_widget(block, rect);
        let middle = Rect { x: rect.x + 1, y: rect.y + rect.height / 2, width: rect.width.saturating_sub(2), height: 1 };
        text(frame, middle, &b.label, bold(if lit { accent } else { colour }), Alignment::Center);
    } else {
        // A column between neighbours keeps the solid buttons apart
        let face = Rect { width: rect.width.saturating_sub(1), ..rect };
        let style = if lit { bold(Color::Black).bg(accent) } else { bold(colour).bg(SOLID) };
        frame.render_widget(Block::default().style(style), face);
        text(frame, Rect { y: face.y + face.height / 2, height: 1, ..face }, &b.label, style, Alignment::Center);
    }
    if let Some(tap) = &b.tap {
        ts.control(rect, tap.clone());
    }
}

/// Buttons across the full width, each as wide as its label deserves.
pub(super) fn button_row(frame: &mut Frame, ts: &mut TouchscreenState, area: Rect, buttons: &[Button], accent: Color) {
    let total: u32 = buttons.iter().map(|b| b.width() as u32).sum::<u32>().max(1);
    let edge = |taken: u32| area.x + (taken * area.width as u32 / total) as u16;
    let mut taken = 0;
    for b in buttons {
        let x = edge(taken);
        taken += b.width() as u32;
        button(frame, ts, Rect { x, width: edge(taken) - x, ..area }, b, accent);
    }
}

/// The heading of a screen: an icon, a title and a line under it, with buttons on the
/// right. One row on short screens.
pub(super) struct Banner<'a> {
    pub icon: &'a Pixels,
    pub title: String,
    pub note: String,
    /// What tapping the heading itself does.
    pub tap: Option<TsTap>,
    pub buttons: Vec<Button>,
}

pub(super) fn banner(frame: &mut Frame, ts: &mut TouchscreenState, area: Rect, b: Banner, accent: Color) {
    let tall = area.height >= icons::ROWS;
    let mut right = area.right();
    let height = if tall { 3 } else { 1 };
    for b in b.buttons.iter().rev() {
        let width = b.width().min(right.saturating_sub(area.x));
        right -= width;
        button(frame, ts, Rect { x: right, y: area.y, width, height }, b, accent);
    }
    let left = Rect { width: right.saturating_sub(area.x + GAP), ..area };
    let lit = b.tap.as_ref().is_some_and(|t| ts.focused(t));
    let title = bold(if lit { accent } else { Color::White });
    if tall {
        icons::draw(frame.buffer_mut(), left, left.x + 1, left.y, b.icon, 1, false);
        let words = Rect { x: left.x + 15, width: left.width.saturating_sub(15), height: 1, ..left };
        text(frame, Rect { y: words.y + 1, ..words }, &b.title, title, Alignment::Left);
        text(frame, Rect { y: words.y + 2, ..words }, &b.note, plain(DIM), Alignment::Left);
    } else {
        let line = Line::from(vec![Span::styled(format!(" {} ", b.title), title), Span::styled(b.note, plain(DIM))]);
        frame.render_widget(Paragraph::new(line), left);
    }
    if let Some(tap) = b.tap {
        ts.control(left, tap);
    }
}

/// How tiles are laid out in an area.
#[derive(Debug, Clone, Copy)]
pub(super) struct Fit {
    area: Rect,
    cols: u16,
    rows: u16,
    pub w: u16,
    pub h: u16,
}

impl Fit {
    /// As many tiles of at least `w`×`h` as there is room for, grown to use up the space
    /// but to no more than `max`.
    pub fn new(area: Rect, (w, h): (u16, u16), max: (u16, u16)) -> Self {
        let cols = ((area.width + GAP) / (w + GAP)).max(1);
        let rows = (area.height / h).max(1);
        Self::exactly(area, cols, rows, max)
    }

    pub fn exactly(area: Rect, cols: u16, rows: u16, max: (u16, u16)) -> Self {
        let w = ((area.width + GAP) / cols).saturating_sub(GAP).min(max.0);
        Self { area, cols, rows, w, h: (area.height / rows).min(max.1) }
    }

    pub fn per_page(&self) -> usize {
        self.cols as usize * self.rows as usize
    }

    /// Whether the `i`th tile is a dark square, were the page a chessboard.
    fn odd(&self, i: usize) -> bool {
        (i / self.cols as usize + i % self.cols as usize) % 2 == 1
    }

    /// Where the `i`th tile of a page goes.
    pub fn rect(&self, i: usize) -> Rect {
        let (col, row) = (i as u16 % self.cols, i as u16 / self.cols);
        let (x, y) = (self.area.x + col * (self.w + GAP), self.area.y + row * self.h);
        Rect { x, y, width: self.w, height: self.h }.intersection(self.area)
    }
}

/// Split `count` tiles into pages, drawing the page buttons when there is more than one.
/// Returns the layout and which tiles are on the current page.
pub(super) fn pages(
    frame: &mut Frame,
    ts: &mut TouchscreenState,
    area: Rect,
    count: usize,
    accent: Color,
    fit: impl Fn(Rect) -> Fit,
) -> (Fit, Range<usize>) {
    let mut layout = fit(area);
    let paged = count > layout.per_page() && area.height > 1;
    if paged {
        layout = fit(Rect { height: area.height - 1, ..area });
    }
    let (page, pages) = ts.paginate(count, layout.per_page());
    if paged {
        let row = Rect { y: area.bottom() - 1, height: 1, ..area };
        let arrow = |label: &str, tap: TsTap, can: bool| Button {
            tap: can.then_some(tap),
            ..Button::new(label, TsTap::Flip(true), Color::White)
        };
        let width = 13.min(row.width / 3);
        button(frame, ts, Rect { width, ..row }, &arrow("‹ Prev", TsTap::Flip(false), page > 0), accent);
        button(frame, ts, Rect { x: row.right() - width, width, ..row }, &arrow("Next ›", TsTap::Flip(true), page + 1 < pages), accent);
        let middle = Rect { x: row.x + width, width: row.width - 2 * width, ..row };
        let dots = if pages * 2 <= middle.width as usize {
            Line::from_iter((0..pages).map(|p| match p == page {
                true => Span::styled("● ", plain(accent)),
                false => Span::styled("○ ", plain(QUIET)),
            }))
        } else {
            Line::styled(format!("{} / {}", page + 1, pages), plain(DIM))
        };
        frame.render_widget(Paragraph::new(dots).alignment(Alignment::Center), middle);
    }
    let first = page * layout.per_page();
    (layout, first..(first + layout.per_page()).min(count))
}

/// A big message where the tiles would be.
pub(super) fn nothing_here(
    frame: &mut Frame,
    ts: &mut TouchscreenState,
    area: Rect,
    icon: &Pixels,
    lines: [&str; 2],
    way_out: Button,
    accent: Color,
) {
    let tall = area.height >= 12;
    let height = if tall { 11 } else { 4 };
    let mut y = area.y + area.height.saturating_sub(height) / 2;
    if tall {
        icons::draw(frame.buffer_mut(), area, area.x + area.width.saturating_sub(icons::W as u16) / 2, y, icon, 1, false);
        y += icons::ROWS + 1;
    }
    let row = |y: u16| Rect { y, height: 1, ..area }.intersection(area);
    text(frame, row(y), lines[0], bold(Color::White), Alignment::Center);
    text(frame, row(y + 1), lines[1], plain(DIM), Alignment::Center);
    let width = (way_out.width() + 4).min(area.width);
    let rect = Rect { x: area.x + (area.width - width) / 2, y: y + 3, width, height: if tall { 3 } else { 1 } };
    button(frame, ts, rect.intersection(area), &way_out, accent);
}

/// Take rows off the top (heading) and bottom (dock) of a screen, to suit its height.
pub(super) fn split(body: Rect) -> (Rect, Rect, Rect) {
    let (top, bottom) = match body.height {
        0..=5 => (1, 0),
        6..=19 => (1, 1),
        _ => (4, 3),
    };
    // A blank row under a one-row heading, when there is one to spare
    let gap = u16::from(top == 1 && body.height >= 16);
    let middle = Rect { y: body.y + top + gap, height: body.height.saturating_sub(top + gap + bottom), ..body };
    (Rect { height: top, ..body }, middle, Rect { y: middle.bottom(), height: bottom, ..body })
}

/// Tiles wobble a little while they are being arranged.
pub(super) fn wobble(i: usize) -> u16 {
    ((chrono::Local::now().timestamp_millis() / 350) as u64 as usize + i) as u16 % 2
}

/// The buttons shown in place of the dock while arranging.
pub(super) fn toolbar(frame: &mut Frame, ts: &mut TouchscreenState, area: Rect, accent: Color) {
    let held = ts.picked.as_ref().and_then(|p| ts.library.find(p)).cloned();
    let needs_tile = |label: &str, tap: TsTap, colour: Color| Button {
        tap: held.is_some().then_some(tap),
        ..Button::new(label, TsTap::Edit, colour)
    };
    let is = |f: fn(&super::library::Tile) -> bool| held.as_ref().is_some_and(f);
    let mut buttons = vec![
        needs_tile("◀", TsTap::Move(false), Color::White),
        needs_tile("▶", TsTap::Move(true), Color::White),
    ];
    if ts.screen == Screen::Apps {
        buttons.push(needs_tile(if is(|t| t.favourite) { "Unpin" } else { "★ Pin" }, TsTap::Pin, Color::Indexed(221)));
    }
    buttons.push(needs_tile(if is(|t| t.hidden) { "Show" } else { "Hide" }, TsTap::Hide, Color::Indexed(208)));
    buttons.push(Button::new("Reset", TsTap::Reset, Color::Indexed(203)));
    buttons.push(Button::new("Done", TsTap::Edit, Color::Indexed(114)));
    button_row(frame, ts, area, &buttons, accent);
}

/// The title and the hint shown while arranging the tiles in `group`.
pub(super) fn arranging(ts: &TouchscreenState, group: &str) -> (String, String) {
    match ts.picked.as_ref().and_then(|p| ts.library.find(p)) {
        Some(tile) => (format!("Moving {}", tile.label), "Tap its new place".into()),
        None => (format!("Arranging {}", group), "Tap a tile to move it".into()),
    }
}

// ── Rail ─────────────────────────────────────────────────────────────────────

/// The screen buttons: down the left, or along the bottom when the page is narrow.
/// Returns what is left for the screen itself.
fn rail(frame: &mut Frame, ts: &mut TouchscreenState, inner: Rect, accent: Color, running: usize) -> Rect {
    let name = |screen: Screen, short: bool| match (screen, running, short) {
        (Screen::Apps, ..) => "Apps".to_string(),
        (Screen::System, ..) => "System".into(),
        (Screen::Running, 0, _) => "Running".into(),
        (Screen::Running, n, false) => format!("Running · {}", n),
        (Screen::Running, n, true) => format!("Running {}", n),
    };
    let entry = |ts: &TouchscreenState, screen: Screen, short: bool| Button {
        on: ts.screen == screen,
        ..Button::new(name(screen, short), TsTap::Screen(screen), Color::Indexed(250))
    };

    if inner.width < 70 {
        let height = match inner.height {
            0..=9 => 1,
            10..=23 => 2,
            _ => 3,
        };
        // Two rows are one of buttons and a gap above it, where a tap still counts
        let bar_h = if height == 2 { 1 } else { height };
        let bar = Rect { y: inner.bottom() - bar_h, height: bar_h, ..inner };
        let buttons = Screen::ALL.map(|s| entry(ts, s, true));
        button_row(frame, ts, bar, &buttons, accent);
        return Rect { height: inner.height - height, ..inner };
    }

    let each = (inner.height / 3).min(9);
    for (i, screen) in Screen::ALL.into_iter().enumerate() {
        let rect = Rect { y: inner.y + i as u16 * each, width: RAIL_W, height: each, ..inner };
        let b = entry(ts, screen, false);
        if each < icons::ROWS + 3 {
            button(frame, ts, rect, &b, accent);
            continue;
        }
        let lit = b.on || ts.focused(&TsTap::Screen(screen));
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(if b.on { BorderType::Thick } else { BorderType::Rounded })
            .border_style(plain(if lit { accent } else { SOLID }));
        frame.render_widget(block, rect);
        let icon = match screen {
            Screen::Apps => icons::all_apps(),
            Screen::Running => icons::running(),
            Screen::System => icons::gear(),
        };
        let top = rect.y + (each - icons::ROWS - 1) / 2;
        icons::draw(frame.buffer_mut(), rect, rect.x + 1, top, &icon, 1, false);
        let label = Rect { x: rect.x + 1, y: top + icons::ROWS, width: RAIL_W - 2, height: 1 };
        text(frame, label, &b.label, bold(if lit { accent } else { b.colour }), Alignment::Center);
        ts.control(rect, TsTap::Screen(screen));
    }
    Rect { x: inner.x + RAIL_W + GAP, width: inner.width - RAIL_W - GAP, ..inner }
}

// ── Apps ─────────────────────────────────────────────────────────────────────

struct Cell {
    tap: TsTap,
    icon: Pixels,
    label: String,
    colour: Color,
    starred: bool,
    running: bool,
    /// How many apps a category has.
    count: Option<usize>,
    faded: bool,
    held: bool,
    wobbles: bool,
}

impl Cell {
    fn new(tap: TsTap, icon: Pixels, label: String, colour: Color) -> Self {
        Self { tap, icon, label, colour, starred: false, running: false, count: None, faded: false, held: false, wobbles: false }
    }
}

fn apps(frame: &mut Frame, ts: &mut TouchscreenState, body: Rect, accent: Color, live: &HashSet<String>) {
    let (top, middle, bottom) = split(body);
    let categories = ts.library.categories(ts.editing);
    let tiles = ts.tiles();
    let count = |n: usize| format!("{} app{}", n, if n == 1 { "" } else { "s" });

    let edit = Button { on: ts.editing, ..Button::new(if ts.editing { "Done" } else { "Edit" }, TsTap::Edit, Color::White) };
    let (icon, name) = match &ts.filter {
        Filter::All => (icons::all_apps(), "All Apps".to_string()),
        Filter::Favourites => (icons::star(), "Favourites".into()),
        Filter::Category(c) => (icons::for_category(c), icons::category_name(c).into()),
    };
    let heading = if ts.picker {
        let close = Button::new("Close", TsTap::Picker, Color::White);
        let note = "Pick a group".into();
        Banner { icon: &icons::all_apps(), title: "Categories".into(), note, tap: None, buttons: vec![close] }
    } else if ts.editing {
        let (title, note) = arranging(ts, &name);
        Banner { icon: &icon, title, note, tap: None, buttons: vec![edit] }
    } else {
        let title = format!("{} ▾", name);
        let note = if top.height > 1 { format!("{} · tap to filter", count(tiles.len())) } else { count(tiles.len()) };
        Banner { icon: &icon, title, note, tap: Some(TsTap::Picker), buttons: vec![edit] }
    };
    banner(frame, ts, top, heading, accent);

    if ts.picker {
        let mut cells = vec![Cell::new(
            TsTap::Filter(Filter::All),
            icons::all_apps(),
            "All Apps".into(),
            Color::White,
        )];
        cells[0].count = Some(categories.iter().map(|c| c.1).sum());
        if !ts.library.dock.is_empty() {
            let cell = Cell::new(TsTap::Filter(Filter::Favourites), icons::star(), "Favourites".into(), Color::Indexed(221));
            cells.push(Cell { count: Some(ts.library.dock.len()), ..cell });
        }
        cells.extend(categories.into_iter().map(|(category, n)| {
            let (icon, colour) = (icons::for_category(&category), icons::category_tint(&category));
            let label = icons::category_name(&category).to_string();
            Cell { count: Some(n), ..Cell::new(TsTap::Filter(Filter::Category(category)), icon, label, colour) }
        }));
        for cell in &mut cells {
            cell.held = cell.tap == TsTap::Filter(ts.filter.clone());
        }
        grid(frame, ts, middle, &cells, accent);
    } else if tiles.is_empty() {
        let (lines, way_out) = match ts.filter {
            Filter::All => (
                ["No apps to show", "They are all hidden. Tap Edit to bring them back."],
                Button::new("Edit", TsTap::Edit, accent),
            ),
            _ => (["Nothing here", "Every app in this group is hidden or gone."],
                Button::new("Show All Apps", TsTap::Filter(Filter::All), accent)),
        };
        nothing_here(frame, ts, middle, &icons::moon(), lines, way_out, accent);
    } else {
        let cells: Vec<Cell> = tiles
            .into_iter()
            .map(|t| Cell {
                starred: t.favourite,
                running: live.contains(action_key(&t.action)),
                faded: t.hidden,
                held: ts.picked.as_ref() == Some(&t.action),
                count: None,
                wobbles: ts.editing,
                icon: icons::for_action(&t.action, &t.label),
                colour: icons::tint(&t.action),
                label: t.label,
                tap: if ts.editing { TsTap::Pick(t.action) } else { TsTap::Open(t.action) },
            })
            .collect();
        grid(frame, ts, middle, &cells, accent);
    }

    if ts.editing && !ts.picker {
        toolbar(frame, ts, bottom, accent);
    } else {
        dock(frame, ts, bottom, accent, live);
    }
}

/// The favourites, one tap away on every screen.
pub(super) fn dock(frame: &mut Frame, ts: &mut TouchscreenState, area: Rect, accent: Color, live: &HashSet<String>) {
    if area.is_empty() {
        return;
    }
    let tiles = ts.library.dock.clone();
    let gold = Color::Indexed(221);
    if tiles.is_empty() {
        let hint = "★ Pin your favourite apps here";
        let tap = if ts.screen == Screen::Apps { TsTap::Edit } else { TsTap::Screen(Screen::Apps) };
        button(frame, ts, area, &Button::new(hint, tap, QUIET), accent);
        return;
    }
    let mut buttons: Vec<Button> = tiles
        .iter()
        .map(|t| {
            let dot = if live.contains(action_key(&t.action)) { "● " } else { "" };
            let label = format!("{}{}", dot, fit_text(&t.label, 14));
            Button::new(label, TsTap::Dock(t.action.clone()), icons::tint(&t.action))
        })
        .collect();
    let width = |buttons: &[Button]| buttons.iter().map(Button::width).sum::<u16>();
    let mut left_out = 0;
    // The last button stands in for whatever does not fit
    while width(&buttons) + if left_out > 0 { 8 } else { 0 } > area.width && buttons.len() > 1 {
        buttons.pop();
        left_out += 1;
    }
    if left_out > 0 {
        buttons.push(Button::new(format!("+{}", left_out), TsTap::Filter(Filter::Favourites), gold));
    }
    button_row(frame, ts, area, &buttons, accent);
}

struct Size {
    /// How much to enlarge the icon; 0 leaves it out.
    scale: u16,
    min: (u16, u16),
    max: (u16, u16),
    bordered: bool,
}

/// Tile sizes to try, biggest first.
const SIZES: [Size; 4] = [
    Size { scale: 2, min: (28, 11), max: (34, 13), bordered: true },
    Size { scale: 1, min: (15, 7), max: (24, 9), bordered: true },
    Size { scale: 1, min: (14, 5), max: (24, 6), bordered: false },
    Size { scale: 0, min: (12, 2), max: (24, 2), bordered: false },
];

/// The biggest tiles that still leave a decent number on the page.
fn size_for(area: Rect, count: usize) -> usize {
    let holds = |i: usize| {
        let Size { min, max, .. } = SIZES[i];
        let fits = area.width >= min.0 && area.height >= min.1;
        if fits { Fit::new(area, min, max).per_page() } else { 0 }
    };
    let last = SIZES.len() - 1;
    (0..last)
        .find(|i| holds(*i) >= count.min(8))
        // Too small for eight of anything, but icons still beat bare names
        .or_else(|| (1..last).rev().find(|i| holds(*i) >= 2))
        .unwrap_or(last)
}

fn grid(frame: &mut Frame, ts: &mut TouchscreenState, area: Rect, cells: &[Cell], accent: Color) {
    if area.is_empty() {
        return;
    }
    let size = &SIZES[size_for(area, cells.len())];
    let (layout, shown) = pages(frame, ts, area, cells.len(), accent, |a| Fit::new(a, size.min, size.max));
    for (i, cell) in cells[shown].iter().enumerate() {
        tile(frame, ts, layout.rect(i), cell, (i, layout.odd(i)), size, accent);
    }
}

fn tile(
    frame: &mut Frame,
    ts: &mut TouchscreenState,
    rect: Rect,
    cell: &Cell,
    (i, odd): (usize, bool),
    size: &Size,
    accent: Color,
) {
    let Size { scale, bordered, .. } = *size;
    let lit = cell.held || ts.focused(&cell.tap);
    let edge = if lit { accent } else if cell.faded { SOLID } else { cell.colour };
    let ink = if lit { accent } else if cell.faded { QUIET } else { Color::White };
    let gold = Color::Indexed(221);
    let green = Color::Indexed(114);
    let inner = if bordered {
        let mut block = Block::default()
            .borders(Borders::ALL)
            .border_type(if lit { BorderType::Thick } else { BorderType::Rounded })
            .border_style(plain(edge));
        if cell.starred {
            block = block.title(Span::styled("★", plain(gold)));
        }
        if cell.running {
            block = block.title(Line::styled("●", plain(green)).right_aligned());
        }
        if cell.faded {
            block = block.title(Line::styled(" hidden ", plain(DIM)).right_aligned());
        }
        if let Some(count) = cell.count {
            block = block.title(Line::styled(format!(" {} ", count), plain(DIM)).right_aligned());
        }
        frame.render_widget(block, rect);
        rect.inner(Margin { horizontal: 1, vertical: 1 })
    } else {
        // Alternate shades tell tiles apart when there is no room for a gap
        let shade = if lit { Color::Indexed(239) } else { Color::Indexed(if odd { 236 } else { 234 }) };
        let face = Rect { height: rect.height.saturating_sub(u16::from(rect.height > 5)), ..rect };
        frame.render_widget(Block::default().style(Style::default().bg(shade)), face);
        face
    };
    let rows = icons::ROWS * scale;
    let top = inner.y + inner.height.saturating_sub(rows + 1) / 2;
    if scale > 0 {
        let width = icons::W as u16 * scale;
        let spare = inner.width.saturating_sub(width);
        let nudge = if cell.wobbles && !cell.held && spare > 1 { wobble(i) } else { 0 };
        icons::draw(frame.buffer_mut(), inner, inner.x + spare / 2 + nudge, top, &cell.icon, scale, cell.faded);
    }
    let label = Rect { y: top + rows, height: 1, ..inner }.intersection(inner);
    if bordered || !(cell.starred || cell.running) {
        text(frame, label, &cell.label, bold(ink), Alignment::Center);
    } else {
        let (mark, colour) = if cell.running { ("● ", green) } else { ("★ ", gold) };
        let name = fit_text(&cell.label, label.width.saturating_sub(2));
        let line = Line::from(vec![Span::styled(mark, plain(colour)), Span::styled(name, bold(ink))]);
        frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), label);
    }
    ts.control(rect, cell.tap.clone());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::touch::hits::Target;
    use crate::touchscreen::library::Tile;
    use ratatui::{backend::TestBackend, Terminal};

    fn state() -> TuiosState {
        let app = |i: usize| Tile {
            action: format!("app:app-{}", i),
            label: format!("Application {}", i),
            category: ["Games", "Music and Media", "Something New"][i % 3].into(),
            favourite: i < 9,
            hidden: i == 4,
            ..Tile::default()
        };
        let page = |name: &str| Tile {
            action: format!("page:{}", name),
            label: name.into(),
            about: "What this page is for, at some length".into(),
            ..Tile::default()
        };
        let mut state = TuiosState::new("Dashboard-1".into());
        let library = &mut state.touchscreen.library;
        library.apps = (0..23).map(app).collect();
        library.dock = library.apps[..9].to_vec();
        library.system = ["appstore", "taskmanager", "settings", "logs"].map(page).to_vec();
        state
    }

    fn draw(state: &mut TuiosState, sessions: &mut Sessions, width: u16, height: u16) {
        let look = Look { border_style: Style::default(), border_type: BorderType::Rounded, accent: Color::Cyan };
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        hits::begin(true);
        terminal.draw(|f| render(f, f.area(), look, state, sessions)).unwrap();
    }

    /// Every screen, from tiny to large: nothing panics, and nothing covers anything else.
    #[test]
    fn everything_drawn_can_be_tapped_at_any_size() {
        let mut state = state();
        let mut sessions = Sessions::new();
        for _ in 0..3 {
            sessions.launch_internal("CharacterSet", "Character Set");
        }
        for (screen, editing, picker) in [
            (Screen::Apps, false, false),
            (Screen::Apps, true, false),
            (Screen::Apps, false, true),
            (Screen::Running, false, false),
            (Screen::System, false, false),
            (Screen::System, true, false),
        ] {
            let ts = &mut state.touchscreen;
            (ts.screen, ts.editing, ts.picker) = (screen, editing, picker);
            ts.picked = editing.then(|| "app:app-1".to_string());
            for width in (1..=130).step_by(9) {
                for height in (1..=50).step_by(3) {
                    draw(&mut state, &mut sessions, width, height);
                    for (rect, tap) in state.touchscreen.controls() {
                        assert!(rect.right() <= width && rect.bottom() <= height, "{:?} {:?} is off a {}x{} screen", tap, rect, width, height);
                        let hit = hits::tap_at(rect.x + rect.width / 2, rect.y + rect.height / 2).map(|h| h.target);
                        assert_eq!(hit, Some(Target::Ts(tap.clone())), "on a {}x{} screen", width, height);
                    }
                }
            }
        }
    }

    #[test]
    fn paging_shows_every_app_that_is_not_hidden_once() {
        for (width, height) in [(100, 25), (50, 40), (100, 16), (200, 55)] {
            let mut state = state();
            let mut sessions = Sessions::new();
            let mut seen = Vec::new();
            for _ in 0..23 {
                draw(&mut state, &mut sessions, width, height);
                for (_, tap) in state.touchscreen.controls() {
                    if let TsTap::Open(action) = tap {
                        if !seen.contains(action) {
                            seen.push(action.clone());
                        }
                    }
                }
                state.touchscreen.flip(true);
            }
            assert_eq!(seen.len(), 22, "{}x{}", width, height);
            assert!(!seen.contains(&"app:app-4".to_string()));
        }
    }
}
