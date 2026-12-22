//! The Running screen: a card for every open app, with a live picture of it.

use ratatui::{
    layout::{Alignment, Margin, Rect},
    style::Color,
    text::{Line, Span},
    widgets::{Block, BorderType, Borders},
    Frame,
};

use crate::task_manager::{graphs, metrics};
use crate::touch::hits::{self, Target};
use crate::tuios::sessions::{Phase, SessionId, Sessions};

use super::icons;
use super::page::{banner, bold, button_row, dock, nothing_here, pages, plain, split, text, Banner, Button, Fit, DIM};
use super::state::{Screen, TouchscreenState, TsTap};

const CARD_W: u16 = 36;
const CARD_H: u16 = 9;

struct Card {
    id: SessionId,
    label: String,
    /// Status and how long it has been open.
    status: String,
    usage: String,
    colour: Color,
    /// Built-in apps are part of tuiOS and cannot be suspended.
    can_pause: bool,
    suspended: bool,
    stopping: bool,
}

pub(super) fn render(frame: &mut Frame, ts: &mut TouchscreenState, body: Rect, accent: Color, sessions: &mut Sessions) {
    let (top, middle, bottom) = split(body);
    let cards = cards(sessions);
    let mut buttons = Vec::new();
    if cards.len() > 1 {
        buttons.push(Button::new("✕ Quit All", TsTap::QuitAll, Color::Indexed(203)));
    }
    let note = match cards.len() {
        0 => "Nothing open".into(),
        1 => "1 app open".into(),
        n => format!("{} apps open", n),
    };
    banner(frame, ts, top, Banner { icon: &icons::running(), title: "Running".into(), note, tap: None, buttons }, accent);

    if cards.is_empty() {
        let lines = ["All quiet", "Apps you open keep running here when you leave them."];
        let way_out = Button::new("Browse Apps", TsTap::Screen(Screen::Apps), accent);
        nothing_here(frame, ts, middle, &icons::moon(), lines, way_out, accent);
    } else {
        let (layout, shown) = pages(frame, ts, middle, cards.len(), accent, |a| layout(a, cards.len()));
        for (i, card) in cards[shown].iter().enumerate() {
            draw(frame, ts, layout.rect(i), card, accent, sessions);
        }
    }
    dock(frame, ts, bottom, accent, &sessions.running_keys());
}

/// Fewer apps get bigger cards.
fn layout(area: Rect, count: usize) -> Fit {
    let cols = ((area.width + 1) / (CARD_W + 1)).clamp(1, count.max(1) as u16);
    let rows = (area.height / CARD_H).clamp(1, (count as u16).div_ceil(cols).max(1));
    Fit::exactly(area, cols, rows, (110, 34))
}

/// Everything open, most recently used first.
fn cards(sessions: &Sessions) -> Vec<Card> {
    let m = metrics::read();
    let mut live: Vec<_> = sessions.iter().filter(|s| s.is_live()).collect();
    live.sort_by_key(|s| std::cmp::Reverse(s.last_focus));
    live.into_iter()
        .map(|s| {
            let used = s.pid().and_then(|pid| m.procs.get(&pid));
            Card {
                id: s.id,
                label: s.label.clone(),
                status: format!("{} · {}", s.status_label(false), graphs::duration(s.uptime())),
                usage: used.map(|u| format!("CPU {:.0}% · {}", u.cpu, graphs::bytes(u.mem))).unwrap_or_default(),
                colour: match s.phase {
                    Phase::Suspended => Color::Indexed(221),
                    Phase::Stopping { .. } => Color::Indexed(208),
                    _ => Color::Indexed(114),
                },
                can_pause: s.pid().is_some(),
                suspended: s.phase == Phase::Suspended,
                stopping: s.is_stopping(),
            }
        })
        .collect()
}

fn draw(frame: &mut Frame, ts: &mut TouchscreenState, rect: Rect, card: &Card, accent: Color, sessions: &mut Sessions) {
    let show = TsTap::Show(card.id);
    let lit = ts.focused(&show);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(if lit { BorderType::Thick } else { BorderType::Rounded })
        .border_style(plain(if lit { accent } else { card.colour }))
        .title(Line::from(vec![Span::styled(" ● ", plain(card.colour)), Span::styled(format!("{} ", card.label), bold(Color::White))]))
        .title(Line::styled(format!(" {} ", card.status), plain(DIM)).right_aligned());
    frame.render_widget(block, rect);
    let inner = rect.inner(Margin { horizontal: 1, vertical: 1 });
    // The whole card switches to the app, apart from its buttons
    hits::button(inner, Target::Ts(show.clone()));

    let bar_h = if rect.height >= 14 { 3 } else { 1 };
    let bar = Rect { y: inner.bottom().saturating_sub(bar_h), height: bar_h, ..inner }.intersection(inner);
    let mut view = Rect { height: inner.height.saturating_sub(bar_h), ..inner };
    if !card.usage.is_empty() && view.height > 4 {
        view.height -= 1;
        text(frame, Rect { y: view.bottom(), height: 1, ..view }, &card.usage, plain(DIM), Alignment::Center);
    }
    if view.height > 0 && !sessions.render_preview(card.id, frame, view) {
        let middle = Rect { y: view.y + view.height / 2, height: 1, ..view };
        text(frame, middle, "Open in its own window", plain(DIM), Alignment::Center);
    }

    let mut buttons = vec![Button::new("Open", show, accent)];
    if card.can_pause && !card.stopping {
        let label = if card.suspended { "Resume" } else { "Pause" };
        buttons.push(Button::new(label, TsTap::Pause(card.id), Color::Indexed(221)));
    }
    buttons.push(Button {
        tap: (!card.stopping).then_some(TsTap::Quit(card.id)),
        ..Button::new("✕ Quit", TsTap::Quit(card.id), Color::Indexed(203))
    });
    button_row(frame, ts, bar, &buttons, accent);
}
