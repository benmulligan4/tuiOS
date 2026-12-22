//! Which tiles the Touchscreen page has, and the order the user put them in.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::settings::persistence;
use crate::settings::pages::navbar;
use crate::tuios::app::{action_key, enabled_entries, sort_app_children};

const KEY_ORDER: &str = "touch_page.order";
const KEY_HIDDEN: &str = "touch_page.hidden";
const KEY_FAVOURITES: &str = "app_store.favourites";

pub fn default_settings() -> Value {
    json!({ "order": [], "hidden": [] })
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tile {
    /// What a tap does, in the navbar's terms: "app:Notes", "page:settings", …
    pub action: String,
    pub label: String,
    /// What it is for, under the name.
    pub about: String,
    pub category: String,
    pub favourite: bool,
    pub hidden: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Library {
    pub apps: Vec<Tile>,
    pub system: Vec<Tile>,
    /// The favourites, in the order they were added.
    pub dock: Vec<Tile>,
}

/// A category's name, short enough for a card.
pub fn category_name(category: &str) -> &str {
    match category {
        "Development Tools" => "Dev Tools",
        "Networking and Internet" => "Networking",
        "AI and Agents" => "AI & Agents",
        "System Administration" => "System Admin",
        "Music and Media" => "Music & Media",
        "Productivity and Planning" => "Productivity",
        "Files, Data, and Documents" => "Files & Data",
        "Terminal Workflow" => "Terminal",
        "Reading and Learning" => "Reading",
        "Hardware and Embedded" => "Hardware",
        "Science, Math, and Exploration" => "Science",
        "Security and Identity" => "Security",
        other => other,
    }
}

type Registry = HashMap<String, Value>;

impl Library {
    pub fn load(apps: &Registry, dashboards: &Registry, registered: &Registry) -> Self {
        let settings = persistence::load();
        let mut app_rows = enabled_entries(apps, "app");
        sort_app_children(&mut app_rows, &navbar::app_sort(&settings));
        Self::arrange(app_rows, enabled_entries(dashboards, "dashboard"), registered, &settings)
    }

    fn arrange(
        apps: Vec<(String, String)>,
        mut dashboards: Vec<(String, String)>,
        registered: &Registry,
        settings: &Value,
    ) -> Self {
        let order = strings(settings, KEY_ORDER);
        let hidden = strings(settings, KEY_HIDDEN);
        let favourites = strings(settings, KEY_FAVOURITES);
        let place = |tiles: &mut Vec<Tile>| {
            for tile in tiles.iter_mut() {
                tile.hidden = hidden.contains(&tile.action);
            }
            // A stable sort: anything newly installed goes after what has been arranged
            tiles.sort_by_key(|t| order.iter().position(|o| *o == t.action).unwrap_or(usize::MAX));
        };

        let mut apps: Vec<Tile> = apps
            .into_iter()
            .map(|(label, action)| {
                let key = action_key(&action);
                let field = |name: &str| registered.get(key)?.get(name)?.as_str().filter(|v| !v.is_empty());
                let category = field("category").unwrap_or("Other");
                Tile {
                    category: category.to_string(),
                    favourite: favourites.iter().any(|f| f == key),
                    about: field("description").unwrap_or(category_name(category)).to_string(),
                    hidden: false,
                    label,
                    action,
                }
            })
            .collect();
        place(&mut apps);

        dashboards.sort_by_key(|(label, _)| label.to_lowercase());
        let fixed = |label: &str, action: &str, about: &str| Tile {
            action: action.into(),
            label: label.into(),
            about: about.into(),
            ..Tile::default()
        };
        let mut system = vec![
            fixed("App Store", "page:appstore", "Find and install apps"),
            fixed("Task Manager", "page:taskmanager", ""),
            fixed("Settings", "page:settings", "Make tuiOS yours"),
            fixed("Logs", "page:logs", "Messages and errors"),
        ];
        // "Dashboard 1 — Clock & Date" is a name and a description
        system.extend(dashboards.iter().map(|(label, action)| match label.split_once(" — ") {
            Some((name, about)) => fixed(name, action, about),
            None => fixed(label, action, "Dashboard"),
        }));
        system.extend([
            fixed("Git Repository", "system:open_repo", "tuiOS on GitHub"),
            fixed("Restart", "system:restart", "Start tuiOS afresh"),
            fixed("Shut Down", "system:shutdown", "Close tuiOS"),
        ]);
        place(&mut system);

        let dock = favourites
            .iter()
            .filter_map(|key| apps.iter().find(|t| action_key(&t.action) == key).cloned())
            .collect();
        Self { apps, system, dock }
    }

    pub fn find(&self, action: &str) -> Option<&Tile> {
        self.apps.iter().chain(&self.system).find(|t| t.action == action)
    }

    /// Categories that have an app to show, with how many, A to Z.
    pub fn categories(&self, editing: bool) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = Vec::new();
        for tile in self.apps.iter().filter(|t| editing || !t.hidden) {
            match out.iter_mut().find(|(c, _)| *c == tile.category) {
                Some((_, count)) => *count += 1,
                None => out.push((tile.category.clone(), 1)),
            }
        }
        out.sort_by_key(|(c, _)| c.to_lowercase());
        out
    }

    fn order(&self) -> Vec<String> {
        self.apps.iter().chain(&self.system).map(|t| t.action.clone()).collect()
    }

    /// Give `tile` the place `target` has now, and remember it.
    pub fn move_to(&self, tile: &str, target: &str) {
        if let Some(order) = moved(self.order(), tile, target) {
            save(KEY_ORDER, order);
        }
    }
}

fn moved(mut order: Vec<String>, tile: &str, target: &str) -> Option<Vec<String>> {
    let at = |name: &str| order.iter().position(|o| o == name);
    let (from, to) = (at(tile)?, at(target)?);
    let tile = order.remove(from);
    order.insert(to, tile);
    Some(order)
}

fn strings(settings: &Value, key: &str) -> Vec<String> {
    persistence::get(settings, key)
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

fn save(key: &str, list: Vec<String>) {
    let mut settings = persistence::load();
    persistence::set(&mut settings, key, json!(list));
    persistence::save(&settings);
}

pub fn toggle_hidden(action: &str) {
    let mut hidden = strings(&persistence::load(), KEY_HIDDEN);
    let before = hidden.len();
    hidden.retain(|h| h != action);
    if hidden.len() == before {
        hidden.push(action.to_string());
    }
    save(KEY_HIDDEN, hidden);
}

/// Back to the original order with nothing hidden. Favourites are left alone.
pub fn reset() {
    let mut settings = persistence::load();
    persistence::set(&mut settings, "touch_page", default_settings());
    persistence::save(&settings);
    crate::utilities::logging::settings("Touchscreen page: layout reset");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(settings: Value) -> Library {
        let row = |label: &str, action: &str| (label.to_string(), action.to_string());
        let registered = HashMap::from([
            ("Notes".to_string(), json!({ "category": "tuiOS Apps", "description": "Write things down." })),
            ("tetris".to_string(), json!({ "category": "Games" })),
        ]);
        Library::arrange(
            vec![row("Notes", "app:Notes"), row("Tetris", "app:tetris"), row("Zed", "app:zed")],
            vec![row("Dashboard 2 — Stats", "dashboard:D2"), row("Dashboard 1 — Clock", "dashboard:D1")],
            &registered,
            &settings,
        )
    }

    fn actions(tiles: &[Tile]) -> Vec<&str> {
        tiles.iter().map(|t| t.action.as_str()).collect()
    }

    #[test]
    fn arranged_tiles_come_first_and_new_ones_follow() {
        let lib = library(json!({ "touch_page": { "order": ["app:zed", "app:gone", "app:Notes"], "hidden": ["app:zed"] } }));
        assert_eq!(actions(&lib.apps), ["app:zed", "app:Notes", "app:tetris"]);
        assert!(lib.apps[0].hidden);
        assert_eq!(lib.categories(false), [("Games".to_string(), 1), ("tuiOS Apps".to_string(), 1)]);
        assert_eq!(lib.categories(true).len(), 3, "hidden apps can be found while editing");
    }

    #[test]
    fn the_dock_keeps_the_order_favourites_were_added_in() {
        let lib = library(json!({ "app_store": { "favourites": ["zed", "uninstalled", "Notes"] } }));
        assert_eq!(actions(&lib.dock), ["app:zed", "app:Notes"]);
        assert!(!lib.apps[1].favourite && lib.apps[2].favourite);
    }

    #[test]
    fn apps_without_a_description_show_their_category() {
        let lib = library(json!({}));
        let about = |action: &str| lib.find(action).unwrap().about.clone();
        assert_eq!(about("app:Notes"), "Write things down.");
        assert_eq!((about("app:tetris"), about("app:zed")), ("Games".into(), "Other".into()));
    }

    #[test]
    fn dashboards_split_into_a_name_and_a_description() {
        let lib = library(json!({}));
        let first = lib.system.iter().find(|t| t.action.starts_with("dashboard:")).unwrap();
        assert_eq!((first.label.as_str(), first.about.as_str()), ("Dashboard 1", "Clock"));
    }

    #[test]
    fn a_moved_tile_takes_the_targets_place_from_either_side() {
        let order = || ["a", "b", "c", "d"].map(String::from).to_vec();
        assert_eq!(moved(order(), "a", "c").unwrap(), ["b", "c", "a", "d"]);
        assert_eq!(moved(order(), "d", "b").unwrap(), ["a", "d", "b", "c"]);
        assert_eq!(moved(order(), "a", "gone"), None);
    }
}
