//! The Running screen: a card for every open app, with a live picture of it.

use ratatui::{
    layout::{Alignment, Margin, Rect},
    style::Color,
    text::{Line, Span},
    widgets::{Block, BorderType, Borders},
};

use crate::task_manager::{graphs, metrics};
use crate::touch::hits::{self, Target};
use crate::tuios::sessions::{Phase, SessionId, Sessions};

use super::state::{Screen, TsTap};
use super::ui::{bold, plain, Button, Grid, Tone, Ui, Zones, DIM, GREEN, RULE};

const CARD_W: u16 = 36;
const CARD_H: u16 = 9;
const MAX_CARD_H: u16 = 34;

struct Open {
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

pub(super) fn render(ui: &mut Ui, area: Rect, sessions: &mut Sessions) {
    let open = open(sessions);
    let zones = Zones::new(area, if open.is_empty() { 0 } else { 2 });
    let quit_all = (open.len() > 1).then(|| Button::new("Quit all", TsTap::QuitAll, Tone::Danger));
    ui.tabs(zones.tabs, sessions.live_count(), quit_all);

    if open.is_empty() {
        let about = "Apps you open keep running here when you leave them.";
        let way_out = Button::new("Browse apps", TsTap::Screen(Screen::Apps), Tone::Primary);
        ui.empty(zones.main, "Nothing running", about, way_out);
    } else {
        let title = format!("{} app{} open", open.len(), if open.len() == 1 { "" } else { "s" });
        ui.heading(zones.heading, &title, "Tap one to switch to it");
        let (grid, shown) = ui.pages(zones.main, open.len(), |a| layout(a, open.len()));
        for (i, app) in open[shown].iter().enumerate() {
            draw(ui, grid.rect(i), app, sessions);
        }
    }
    ui.dock(zones.footer, &sessions.running_keys());
}

/// Fewer apps get bigger cards.
fn layout(area: Rect, count: usize) -> Grid {
    let cols = ((area.width + 1) / (CARD_W + 1)).clamp(1, count.max(1) as u16);
    let rows = (area.height / CARD_H).clamp(1, (count as u16).div_ceil(cols).max(1));
    Grid::exactly(Rect { height: area.height.min(rows * MAX_CARD_H), ..area }, cols, rows)
}

/// Everything open, most recently used first.
fn open(sessions: &Sessions) -> Vec<Open> {
    let m = metrics::read();
    let mut live: Vec<_> = sessions.iter().filter(|s| s.is_live()).collect();
    live.sort_by_key(|s| std::cmp::Reverse(s.last_focus));
    live.into_iter()
        .map(|s| {
            let used = s.pid().and_then(|pid| m.procs.get(&pid));
            Open {
                id: s.id,
                label: s.label.clone(),
                status: format!("{} · {}", s.status_label(false), graphs::duration(s.uptime())),
                usage: used.map(|u| format!("CPU {:.0}% · {}", u.cpu, graphs::bytes(u.mem))).unwrap_or_default(),
                colour: match s.phase {
                    Phase::Suspended => Color::Indexed(221),
                    Phase::Stopping { .. } => Color::Indexed(208),
                    _ => GREEN,
                },
                can_pause: s.pid().is_some(),
                suspended: s.phase == Phase::Suspended,
                stopping: s.is_stopping(),
            }
        })
        .collect()
}

fn draw(ui: &mut Ui, rect: Rect, app: &Open, sessions: &mut Sessions) {
    let show = TsTap::Show(app.id);
    let edge = if ui.ts.focused(&show) { ui.accent } else { RULE };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(plain(edge))
        .title(Line::from(vec![Span::styled(" ● ", plain(app.colour)), Span::styled(format!("{} ", app.label), bold(Color::White))]))
        .title(Line::styled(format!(" {} ", app.status), plain(DIM)).right_aligned());
    ui.frame.render_widget(block, rect);
    let inner = rect.inner(Margin { horizontal: 1, vertical: 1 });
    // The whole card switches to the app, apart from its buttons
    hits::button(inner, Target::Ts(show.clone()));

    let bar_h = if rect.height >= 14 { 3 } else { 1 };
    let bar = Rect { y: inner.bottom().saturating_sub(bar_h), height: bar_h, ..inner }.intersection(inner);
    let mut view = Rect { height: inner.height.saturating_sub(bar_h), ..inner };
    if !app.usage.is_empty() && view.height > 4 {
        view.height -= 1;
        ui.text(Rect { y: view.bottom(), height: 1, ..view }, &app.usage, plain(DIM), Alignment::Center);
    }
    if view.height > 0 && !sessions.render_preview(app.id, ui.frame, view) {
        let middle = Rect { y: view.y + view.height / 2, height: 1, ..view };
        ui.text(middle, "Open in its own window", plain(DIM), Alignment::Center);
    }

    let mut buttons = vec![Button::new("Open", show, Tone::Primary)];
    if app.can_pause && !app.stopping {
        let label = if app.suspended { "Resume" } else { "Pause" };
        buttons.push(Button::new(label, TsTap::Pause(app.id), Tone::Plain));
    }
    buttons.push(Button::new("Quit", TsTap::Quit(app.id), Tone::Danger).enabled(!app.stopping));
    ui.button_row(bar, &buttons);
}
