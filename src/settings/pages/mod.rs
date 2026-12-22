pub mod about;
pub mod appearance;
pub mod audio;
pub mod backup;
pub mod boot;
pub mod button_mapping;
pub mod category_order;
pub mod credits;
pub mod developer;
pub mod display;
pub mod git;
pub mod hotkeys;
pub mod navbar;
pub mod power;
pub mod task_bar;
pub mod task_manager;
pub mod touchscreen;
pub mod utilities;
pub mod wifi_bluetooth;

use ratatui::layout::Rect;
use serde_json::Value;

use super::persistence;
use crate::touch::hits::{self, Target};

/// Step to the next option in a fixed list and store it.
pub(crate) fn cycle_option(
    settings: &mut Value,
    key: &str,
    options: &[&str],
    current: &str,
    forward: bool,
) -> String {
    let idx = options.iter().position(|&o| o == current).unwrap_or(0);
    let len = options.len();
    let next = options[if forward { (idx + 1) % len } else { (idx + len - 1) % len }];
    persistence::set(settings, key, Value::String(next.to_string()));
    next.to_string()
}

/// Make a settings row tappable. `label_w` is given while the row is being changed: its
/// ◄ then steps back and everything after it steps forward.
pub(crate) fn hit_row(area: Rect, line: usize, index: usize, label_w: Option<usize>) {
    let row = hits::line(area, line);
    hits::row(row, Target::SettingsRow(index));
    if let Some(label_w) = label_w {
        // "  » " + label + "  ◄ value ►"
        let back = Rect { x: row.x + 4 + label_w as u16, width: 5, ..row }.intersection(row);
        let forward = Rect { x: back.right(), width: row.right().saturating_sub(back.right()), ..row };
        hits::button(back, Target::SettingsStep(false));
        hits::button(forward, Target::SettingsStep(true));
    }
}
