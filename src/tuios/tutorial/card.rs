//! Draws the tutorial's card, and lights up whatever it is talking about.

use ratatui::{
    layout::{Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
    Frame,
};

use crate::app_store::page::wrap_text;
use crate::settings::pages::appearance::color_from_name;
use crate::settings::persistence;
use crate::touch::hits::{self, Target};
use crate::tuios::app::NavItem;
use crate::tuios::models::TuiosState;

use super::steps::{Step, Text, View};
use super::Tutorial;

const WIDTH: u16 = 50;
const PULSE_MS: u128 = 600;

/// `screen` is the whole terminal and `area` the part of it without the touch bar. Draw
/// this last: it points at what is already on screen.
pub fn render(frame: &mut Frame, screen: Rect, area: Rect, state: &TuiosState, nav: &[NavItem]) {
    let Some(t) = state.tutorial.as_ref().filter(|t| !t.paused) else { return };
    let accent = color_from_name(&persistence::get_str(&persistence::load(), "appearance.accent_color", "Cyan"));
    let glow = if accent == Color::Yellow { Color::Magenta } else { Color::Yellow };
    let view = View::new(t, state, nav);
    let modal = t.is_modal();

    let mut avoid = Avoid::default();
    if !modal {
        avoid.never.extend(hits::find_area(|target| view.in_use(target)));
        avoid.rather_not = hits::find_area(|target| view.worth_seeing(target));
        for wanted in view.targets() {
            if let Some(rect) = hits::find_area(|target| *target == wanted) {
                let label = label_row(frame, rect, &wanted, nav);
                light_up(frame, label, glow, t);
                avoid.never.push(rect);
            }
        }
    }

    let width = WIDTH.min(area.width);
    let mut lines = lines(t, &view, width.saturating_sub(4) as usize, accent, glow);
    let rect = fit(&mut lines, area, width, modal, &avoid);

    // Only the card can be tapped while it is asking something
    hits::overlay(if modal { screen } else { rect }, Target::Nothing);
    frame.render_widget(Clear, rect);
    let last = t.script().len() - 1;
    let progress = if t.at == 0 || t.at >= last { String::new() } else { format!(" {} of {} ", t.at, last - 1) };
    frame.render_widget(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(accent))
            .title(if t.step() == Step::Welcome { " Welcome " } else { " Tutorial " })
            .title(Line::from(progress).right_aligned())
            .style(Style::default().fg(Color::White).bg(Color::Black)),
        rect,
    );

    let inner = rect.inner(Margin { horizontal: 2, vertical: 1 });
    let mut drawn = Vec::with_capacity(lines.len());
    for (row, line) in lines.into_iter().enumerate() {
        drawn.push(match line {
            CardLine::Text(line) | CardLine::Body(line) => line,
            CardLine::Blank => Line::default(),
            CardLine::Buttons(buttons) => {
                let spans = button_spans(t, &buttons, accent);
                // Buttons sit at even positions, with gaps between them
                hits::spans(inner, row, &spans, |i| (i % 2 == 0).then(|| Target::Tutorial(buttons[i / 2])));
                Line::from(spans)
            }
        });
    }
    frame.render_widget(Paragraph::new(drawn), inner);
}

enum CardLine {
    Text(Line<'static>),
    /// The explanation: the first words to go when there is no room.
    Body(Line<'static>),
    Blank,
    /// Indexes into `Tutorial::buttons`.
    Buttons(Vec<usize>),
}

fn button_text(label: &str) -> String {
    format!("  {}  ", label)
}

fn button_spans(t: &Tutorial, buttons: &[usize], accent: Color) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    for (n, &i) in buttons.iter().enumerate() {
        if n > 0 {
            out.push(Span::raw(" "));
        }
        let style = if t.is_modal() && i == t.cursor {
            Style::default().fg(Color::Black).bg(accent)
        } else {
            Style::default().fg(Color::White).bg(Color::Indexed(238))
        };
        out.push(Span::styled(button_text(t.buttons()[i]), style));
    }
    out
}

fn wrapped(text: &str, width: usize, style: Style) -> impl Iterator<Item = CardLine> {
    wrap_text(text, width).into_iter().map(move |line| CardLine::Text(Line::from(Span::styled(line, style))))
}

fn lines(t: &Tutorial, view: &View, width: usize, accent: Color, glow: Color) -> Vec<CardLine> {
    let text = if t.options {
        Text {
            title: "Tutorial options",
            body: "If you end it now, you can see it again in Settings › About tuiOS.".into(),
            ..Text::default()
        }
    } else {
        view.text()
    };
    let dim = Style::default().fg(Color::Gray);
    let bold = Style::default().add_modifier(Modifier::BOLD);

    let mut out: Vec<CardLine> = wrapped(text.title, width, bold.fg(accent)).collect();
    if !text.byline.is_empty() {
        out.extend(wrapped(text.byline, width, dim));
    }
    out.push(CardLine::Blank);
    if !text.recap.is_empty() {
        let column = text.recap.iter().map(|(key, _)| key.chars().count()).max().unwrap_or(0) + 2;
        for (key, what) in text.recap {
            for (i, what) in wrap_text(what, width.saturating_sub(column)).into_iter().enumerate() {
                let key = if i == 0 { key.clone() } else { String::new() };
                let pad = " ".repeat(column - key.chars().count());
                out.push(CardLine::Text(Line::from(vec![Span::styled(key, bold), Span::raw(pad), Span::raw(what)])));
            }
        }
        out.push(CardLine::Blank);
    }
    out.extend(wrap_text(&text.body, width).into_iter().map(|line| CardLine::Body(Line::from(line))));
    out.push(CardLine::Blank);
    if !text.task.is_empty() {
        // A question has its answers below it, so it isn't marked as something to go and do
        let (first, rest) = if t.is_modal() { ("", "") } else { ("▸ ", "  ") };
        for (i, line) in wrap_text(&text.task, width.saturating_sub(2)).into_iter().enumerate() {
            let mark = if i == 0 { first } else { rest };
            out.push(CardLine::Text(Line::from(Span::styled(format!("{}{}", mark, line), bold.fg(glow)))));
        }
        out.push(CardLine::Blank);
    }

    let labels = t.buttons();
    if labels.is_empty() {
        // A note takes the footer's place, so the card doesn't change size
        out.extend(wrapped(t.note().unwrap_or("Esc for options"), width, dim));
    } else {
        if let Some(note) = t.note().filter(|_| !t.is_modal()) {
            out.extend(wrapped(note, width, dim));
            out.push(CardLine::Blank);
        }
        let all: Vec<usize> = (0..labels.len()).collect();
        let needed = labels.iter().map(|l| button_text(l).chars().count() + 1).sum::<usize>() - 1;
        if needed <= width {
            out.push(CardLine::Buttons(all));
        } else {
            out.extend(all.into_iter().map(|i| CardLine::Buttons(vec![i])));
        }
        if !text.hint.is_empty() {
            out.push(CardLine::Blank);
            out.extend(wrapped(&text.hint, width, dim));
        }
    }
    out
}

/// What the card tries not to cover.
#[derive(Default)]
struct Avoid {
    never: Vec<Rect>,
    rather_not: Option<Rect>,
}

/// Find room for the card, shortening it until it fits without getting in the way.
fn fit(lines: &mut Vec<CardLine>, area: Rect, width: u16, modal: bool, avoid: &Avoid) -> Rect {
    let keep: [fn(&CardLine) -> bool; 3] = [
        |_| true,
        |line| !matches!(line, CardLine::Blank),
        |line| !matches!(line, CardLine::Body(_)),
    ];
    let mut rect = area;
    for keep in keep {
        lines.retain(keep);
        let wanted = lines.len() as u16 + 2;
        let height = wanted.min(area.height);
        rect = if modal { centred(area, width, height) } else { place(area, width, height, avoid) };
        if wanted <= area.height && covered(rect, &avoid.never) == 0 {
            break;
        }
    }
    rect
}

fn covered(rect: Rect, others: &[Rect]) -> u32 {
    others.iter().map(|other| other.intersection(rect)).map(|r| r.width as u32 * r.height as u32).sum()
}

fn centred(area: Rect, width: u16, height: u16) -> Rect {
    Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height }
}

/// The corner that gets in the way least, preferring the bottom right and a gap at the edges.
fn place(area: Rect, width: u16, height: u16, avoid: &Avoid) -> Rect {
    let corners = |gap: u16| {
        let area = area.inner(Margin { horizontal: gap, vertical: gap });
        let fits = area.width >= width && area.height >= height;
        let (right, bottom) = (area.right().saturating_sub(width), area.bottom().saturating_sub(height));
        [(right, bottom), (area.x, bottom), (right, area.y), (area.x, area.y)]
            .into_iter()
            .filter(move |_| fits)
            .map(move |(x, y)| Rect { x, y, width, height })
    };
    let rather_not: Vec<Rect> = avoid.rather_not.into_iter().collect();
    corners(2)
        .chain(corners(0))
        .min_by_key(|rect| (covered(*rect, &avoid.never), covered(*rect, &rather_not)))
        .unwrap_or(area)
}

/// A navbar item is as tall as the whole header to a finger, so find the row with its name,
/// which may be cut short.
fn label_row(frame: &mut Frame, rect: Rect, target: &Target, nav: &[NavItem]) -> Rect {
    let Target::NavItem(i) = target else { return rect };
    let Some(label) = nav.get(*i).map(|item| item.label.as_str()) else { return rect };
    let buffer = frame.buffer_mut();
    let text = |row: &Rect| row.positions().filter_map(|p| buffer.cell(p)).map(|c| c.symbol()).collect::<String>();
    rect.rows()
        .find(|row| {
            let text = text(row);
            !text.trim().is_empty() && label.starts_with(text.trim())
        })
        .unwrap_or(rect)
}

fn light_up(frame: &mut Frame, rect: Rect, glow: Color, t: &Tutorial) {
    let on = t.started.elapsed().as_millis() / PULSE_MS % 2 == 0;
    let style = if on {
        Style::default().fg(Color::Black).bg(glow)
    } else {
        Style::default().fg(glow).bg(Color::Black).add_modifier(Modifier::UNDERLINED)
    };
    let rect = rect.intersection(frame.area());
    frame.buffer_mut().set_style(rect, style);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Vec<CardLine> {
        let text = || CardLine::Text(Line::from("text"));
        let body = || CardLine::Body(Line::from("body"));
        vec![text(), CardLine::Blank, body(), body(), body(), CardLine::Blank, text(), CardLine::Blank, text()]
    }

    #[test]
    fn it_gets_shorter_rather_than_cover_what_it_points_at() {
        let fitted = |area: Rect, never: Vec<Rect>| {
            let mut lines = card();
            let avoid = Avoid { never: never.clone(), rather_not: None };
            let rect = fit(&mut lines, area, 50, false, &avoid);
            assert_eq!(area.intersection(rect), rect, "stays on screen");
            assert_eq!(covered(rect, &never), 0);
            assert_eq!(rect.height as usize, lines.len() + 2);
            lines.len()
        };
        // Lists across the middle of a big screen, a phone, and a phone with less room still
        assert_eq!(fitted(Rect::new(0, 0, 100, 30), vec![Rect::new(20, 10, 60, 4)]), 9);
        assert_eq!(fitted(Rect::new(0, 0, 60, 20), vec![Rect::new(4, 7, 52, 5)]), 6);
        assert_eq!(fitted(Rect::new(0, 0, 60, 20), vec![Rect::new(4, 7, 52, 8)]), 3);
    }

    #[test]
    fn it_never_leaves_a_tiny_screen() {
        for (w, h) in [(50, 6), (20, 3), (3, 2), (1, 1)] {
            let area = Rect::new(0, 0, w, h);
            for modal in [false, true] {
                let avoid = Avoid { never: vec![area], rather_not: Some(area) };
                let rect = fit(&mut card(), area, 50.min(w), modal, &avoid);
                assert_eq!(area.intersection(rect), rect, "{w}x{h}");
            }
        }
    }
}
