//! The System screen: tuiOS's own pages, the dashboards, and restarting or shutting down.

use std::collections::HashSet;

use ratatui::{
    layout::{Alignment, Margin, Rect},
    style::{Color, Style},
    text::Line,
    widgets::{Block, BorderType, Borders},
    Frame,
};

use crate::app_store::page::wrap_text;
use crate::task_manager::metrics;
use crate::tuios::app::action_key;
use crate::tuios::models::TuiosState;

use super::icons;
use super::library::Tile;
use super::page::{
    arranging, banner, bold, dock, nothing_here, pages, plain, split, text, toolbar, wobble, Banner, Button, Fit,
    DIM,
};
use super::state::{TouchscreenState, TsTap};

pub(super) fn render(
    frame: &mut Frame,
    ts: &mut TouchscreenState,
    body: Rect,
    accent: Color,
    state: &TuiosState,
    live: &HashSet<String>,
) {
    let (top, middle, bottom) = split(body);
    let edit = Button { on: ts.editing, ..Button::new(if ts.editing { "Done" } else { "Edit" }, TsTap::Edit, Color::White) };
    let (title, note) = if ts.editing {
        arranging(ts, "System")
    } else {
        ("System".into(), "Everything else in tuiOS".into())
    };
    banner(frame, ts, top, Banner { icon: &icons::gear(), title, note, tap: None, buttons: vec![edit] }, accent);

    let tiles = ts.tiles();
    if tiles.is_empty() {
        let lines = ["Nothing to show", "These tiles are all hidden. Tap Edit to bring them back."];
        nothing_here(frame, ts, middle, &icons::moon(), lines, Button::new("Edit", TsTap::Edit, accent), accent);
    } else {
        let (layout, shown) = pages(frame, ts, middle, tiles.len(), accent, |a| layout(a, tiles.len()));
        for (i, tile) in tiles[shown].iter().enumerate() {
            draw(frame, ts, layout.rect(i), tile, i, accent, &about(tile, state, live));
        }
    }
    if ts.editing {
        toolbar(frame, ts, bottom, accent);
    } else {
        dock(frame, ts, bottom, accent, live);
    }
}

/// Wide cards with room for a description, or bare names when the screen is tiny.
fn layout(area: Rect, count: usize) -> Fit {
    let roomy = Fit::new(area, (40, 8), (60, 9));
    if area.height < 4 {
        Fit::new(area, (16, 1), (30, 1))
    } else if area.height < 12 {
        Fit::new(area, (27, 4), (46, 5))
    } else if roomy.per_page() >= count {
        roomy
    } else {
        Fit::new(area, (27, 6), (60, 8))
    }
}

/// A tile's second line, with what it is up to right now where there is something to say.
fn about(tile: &Tile, state: &TuiosState, live: &HashSet<String>) -> String {
    match tile.action.as_str() {
        "page:taskmanager" => {
            let m = metrics::read();
            format!("CPU {:.0}% · Memory {:.0}%", m.cpu_now(), m.mem_pct())
        }
        "page:appstore" if state.app_store.queue.active_count() > 0 => {
            format!("Working on {} now", state.app_store.queue.active_count())
        }
        action if action.starts_with("dashboard:") => {
            let key = action_key(action);
            if key == state.active_dashboard {
                format!("{} · home screen", tile.about)
            } else if live.contains(key) {
                format!("{} · running", tile.about)
            } else {
                tile.about.clone()
            }
        }
        _ => tile.about.clone(),
    }
}

fn draw(frame: &mut Frame, ts: &mut TouchscreenState, rect: Rect, tile: &Tile, i: usize, accent: Color, about: &str) {
    let tap = if ts.editing { TsTap::Pick(tile.action.clone()) } else { TsTap::Open(tile.action.clone()) };
    let lit = ts.picked.as_ref() == Some(&tile.action) || ts.focused(&tap);
    let edge = if lit { accent } else if tile.hidden { Color::Indexed(237) } else { icons::tint(&tile.action) };
    let ink = if lit { accent } else if tile.hidden { Color::Indexed(240) } else { Color::White };
    let inner = if rect.height >= 6 {
        let mut block = Block::default()
            .borders(Borders::ALL)
            .border_type(if lit { BorderType::Thick } else { BorderType::Rounded })
            .border_style(plain(edge));
        if tile.hidden {
            block = block.title(Line::styled(" hidden ", plain(DIM)).right_aligned());
        }
        frame.render_widget(block, rect);
        rect.inner(Margin { horizontal: 1, vertical: 1 })
    } else {
        let shade = Color::Indexed(if lit { 237 } else { 235 });
        let face = Rect { height: rect.height.min(icons::ROWS), ..rect };
        frame.render_widget(Block::default().style(Style::default().bg(shade)), face);
        face
    };
    let icon_w = if inner.height >= icons::ROWS { icons::W as u16 + 1 } else { 0 };
    if icon_w > 0 {
        let y = inner.y + (inner.height - icons::ROWS) / 2;
        let nudge = if ts.editing && !lit { wobble(i) } else { 0 };
        let icon = icons::for_action(&tile.action, &tile.label);
        icons::draw(frame.buffer_mut(), inner, inner.x + nudge, y, &icon, 1, tile.hidden);
    }
    let words = Rect { x: inner.x + icon_w, width: inner.width.saturating_sub(icon_w), ..inner };
    let lines = if inner.height > 1 { wrap_text(about, words.width as usize) } else { Vec::new() };
    let lines = &lines[..lines.len().min(inner.height.saturating_sub(1).min(3) as usize)];
    let y = words.y + words.height.saturating_sub(1 + lines.len() as u16) / 2;
    text(frame, Rect { y, height: 1, ..words }, &tile.label, bold(ink), Alignment::Left);
    for (n, line) in lines.iter().enumerate() {
        text(frame, Rect { y: y + 1 + n as u16, height: 1, ..words }, line, plain(DIM), Alignment::Left);
    }
    ts.control(rect, tap);
}
