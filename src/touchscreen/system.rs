//! The System screen: tuiOS's own pages, the dashboards, and restarting or shutting down.

use std::collections::HashSet;

use ratatui::layout::Rect;

use crate::task_manager::metrics;
use crate::tuios::app::action_key;
use crate::tuios::models::TuiosState;

use super::library::Tile;
use super::state::TsTap;
use super::ui::{edit_button, Button, Card, Tone, Ui, Zones};

pub(super) fn render(ui: &mut Ui, area: Rect, state: &TuiosState, running: usize, live: &HashSet<String>) {
    let editing = ui.ts.editing;
    let zones = Zones::new(area, 2);
    ui.tabs(zones.tabs, running, Some(edit_button(editing)));
    if editing {
        ui.arranging(zones.heading);
    } else {
        ui.heading(zones.heading, "System", "Tools, dashboards and power");
    }

    let tiles = ui.ts.tiles();
    if tiles.is_empty() {
        let way_out = Button::new("Edit layout", TsTap::Edit, Tone::Primary);
        ui.empty(zones.main, "Nothing to show", "These are all hidden. Edit the layout to bring them back.", way_out);
    } else {
        let cards: Vec<Card> = tiles.iter().map(|t| Card::for_tile(t, ui.ts, about(t, state, live), live)).collect();
        ui.cards(zones.main, &cards, cards.len());
    }
    if editing {
        ui.toolbar(zones.footer);
    } else {
        ui.dock(zones.footer, live);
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
