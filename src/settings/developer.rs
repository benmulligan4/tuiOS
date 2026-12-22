//! What developer mode can change: app approvals, app names and the default settings.

use serde_json::Value;

use super::backup::{flatten, get_path, is_device_specific, pretty, referenced, set_path, show};
use super::persistence;
use crate::app_store::actions::is_builtin;
use crate::task_manager::clean_text;
use crate::tuios::registry;
use crate::utilities::logging;

pub fn enabled() -> bool {
    persistence::get_bool(&persistence::load(), "developer.enabled", false)
}

pub fn set_enabled(on: bool) {
    let mut settings = persistence::load();
    persistence::set(&mut settings, "developer.enabled", Value::Bool(on));
    persistence::save(&settings);
    logging::settings(&format!("Developer mode {}", if on { "enabled" } else { "disabled" }));
}

// ── Apps ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct AppRow {
    pub key: String,
    pub label: String,
    /// The app's own name.
    pub original: String,
    pub category: String,
    pub approved: bool,
    pub builtin: bool,
}

/// Every app and dashboard in the App Store, by name.
pub fn apps() -> Vec<AppRow> {
    let mut rows: Vec<AppRow> = registry::load_registered_apps()
        .into_iter()
        .map(|(key, meta)| {
            let text = |field: &str| meta.get(field).and_then(|v| v.as_str()).map(clean_text);
            AppRow {
                label: text("label").unwrap_or_else(|| key.clone()),
                original: registry::original_label(&meta).map(clean_text).unwrap_or_else(|| key.clone()),
                category: text("category").unwrap_or_else(|| "Other".into()),
                approved: meta.get("tuiOS_approved").and_then(|v| v.as_bool()).unwrap_or(true),
                builtin: is_builtin(&meta),
                key,
            }
        })
        .collect();
    rows.sort_by_key(|r| (r.label.to_lowercase(), r.key.clone()));
    rows
}

/// Flip an app's approval in registered-apps.json. Returns the new value.
pub fn toggle_approved(key: &str) -> Option<bool> {
    let mut registered = registry::load_registered_apps();
    let entry = registered.get_mut(key)?.as_object_mut()?;
    let approved = !entry.get("tuiOS_approved").and_then(|v| v.as_bool()).unwrap_or(true);
    entry.insert("tuiOS_approved".into(), Value::Bool(approved));
    registry::save_config("registered-apps.json", &registered);
    logging::settings(&format!("{} is {} tuiOS approved", key, if approved { "now" } else { "no longer" }));
    Some(approved)
}

/// Name an app on this device. An empty name, or the app's own, undoes it.
pub fn rename(app: &AppRow, name: &str) -> String {
    let name = clean_text(name.trim());
    let mut renames = registry::renames();
    let message = if name.is_empty() || name == app.original {
        renames.shift_remove(&app.key);
        format!("{} has its own name again", app.original)
    } else {
        renames.insert(app.key.clone(), name.clone().into());
        format!("{} is now called {}", app.original, name)
    };
    let mut settings = persistence::load();
    persistence::set(&mut settings, "app_store.renames", Value::Object(renames));
    persistence::save(&settings);
    logging::settings(&message);
    message
}

// ── Default settings ─────────────────────────────────────────────────────────

/// Settings about the person or their apps, which other people shouldn't be given.
const PERSONAL: &[&str] = &[
    "app_store.favourites",
    "app_store.renames",
    "app_store.run_sources",
    "dashboard.weather_location",
];

fn is_shared(keys: &[String], value: &Value) -> bool {
    let path = keys.join(".");
    let personal = PERSONAL.iter().any(|p| path == *p || path.starts_with(&format!("{}.", p)));
    // Someone else may not have the app a hotkey or start page points at
    let needs_app = referenced(keys, value).is_some_and(|key| !registry::is_builtin_store_key(&key));
    !personal && !needs_app && !is_device_specific(&path)
}

/// One setting that is not at its default.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    keys: Vec<String>,
    /// None removes the setting.
    default: Option<Value>,
    /// "Appearance › Accent Color"
    pub name: String,
    pub now: String,
    pub normal: String,
}

fn leaves(value: &Value) -> Vec<(Vec<String>, Value)> {
    let mut out = Vec::new();
    flatten(value, &mut Vec::new(), &mut out);
    out
}

fn compare(current: &Value, defaults: &Value, factory: &Value) -> Vec<Difference> {
    let difference = |keys: Vec<String>| {
        let (now, default) = (get_path(current, &keys), get_path(defaults, &keys));
        Difference { name: pretty(&keys), now: show(now), normal: show(default), default: default.cloned(), keys }
    };
    let mut out: Vec<Difference> = leaves(current)
        .into_iter()
        .filter(|(keys, _)| keys[0] != "developer")
        .filter(|(keys, value)| get_path(defaults, keys).unwrap_or(&Value::Null) != value)
        .map(|(keys, _)| difference(keys))
        .collect();
    // A setting that is missing acts as the factory default, so it only counts as different
    // when default-settings.json says something else
    out.extend(
        leaves(defaults)
            .into_iter()
            .filter(|(keys, value)| get_path(current, keys).is_none() && get_path(factory, keys) != Some(value))
            .map(|(keys, _)| difference(keys)),
    );
    out
}

/// Every setting that differs from the defaults.
pub fn differences() -> Vec<Difference> {
    compare(&persistence::load(), &persistence::default_settings(), &persistence::factory_settings())
}

/// Put one setting back to its default.
pub fn reset(difference: &Difference) -> String {
    let mut settings = persistence::load();
    match &difference.default {
        Some(value) => set_path(&mut settings, &difference.keys, value.clone()),
        None => remove_path(&mut settings, &difference.keys),
    }
    persistence::save(&settings);
    let message = format!("{} is back to its default ({})", difference.name, difference.normal);
    logging::settings(&message);
    message
}

fn remove_path(value: &mut Value, keys: &[String]) {
    let Some((last, parents)) = keys.split_last() else { return };
    let parent = parents.iter().try_fold(value, |v, k| v.get_mut(k));
    if let Some(parent) = parent.and_then(|p| p.as_object_mut()) {
        parent.shift_remove(last);
    }
}

/// What saving the current settings as the defaults would do.
#[derive(Debug, Clone)]
pub struct SavePlan {
    defaults: Value,
    /// (name, old default, new default)
    pub changes: Vec<(String, String, String)>,
    /// Settings that differ but stay out of the shared file.
    pub left_out: Vec<String>,
}

fn plan(current: &Value, mut defaults: Value) -> SavePlan {
    let mut changes = Vec::new();
    let mut left_out = Vec::new();
    for (keys, value) in leaves(current) {
        let old = get_path(&defaults, &keys);
        if keys[0] == "developer" || old.unwrap_or(&Value::Null) == &value {
            continue;
        }
        if is_shared(&keys, &value) {
            changes.push((pretty(&keys), show(old), show(Some(&value))));
            set_path(&mut defaults, &keys, value);
        } else {
            left_out.push(pretty(&keys));
        }
    }
    SavePlan { defaults, changes, left_out }
}

pub fn plan_save() -> SavePlan {
    plan(&persistence::load(), persistence::default_settings())
}

/// Write the plan to config/default-settings.json. Committing it is left to the user.
pub fn save_defaults(plan: &SavePlan) -> Result<String, String> {
    let text = serde_json::to_string_pretty(&plan.defaults).map_err(|e| e.to_string())?;
    let path = persistence::defaults_path();
    std::fs::write(&path, text).map_err(|e| format!("Could not write {}: {}", path.display(), e))?;
    logging::settings("Current settings saved as the defaults");
    Ok("Saved to config/default-settings.json. Commit that file to share it.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn saved_defaults_leave_out_personal_and_device_settings() {
        let current = json!({
            "appearance": { "accent_color": "Teal" },
            "hotkeys": { "key_1": "app:btop", "key_2": "app:Notes" },
            "default_dashboard": "some-installed-dashboard",
            "display": { "fullscreen": true },
            "app_store": { "favourites": ["btop"], "renames": { "btop": "Monitor" } },
            "dashboard": { "weather_location": "London" },
            "developer": { "enabled": true }
        });
        let defaults = json!({
            "appearance": { "accent_color": "Cyan", "clock_enabled": false },
            "hotkeys": { "key_1": null, "key_2": null },
            "default_dashboard": "Dashboard-1",
            "display": { "fullscreen": false }
        });
        let plan = plan(&current, defaults);
        assert_eq!(
            plan.defaults,
            json!({
                "appearance": { "accent_color": "Teal", "clock_enabled": false },
                "hotkeys": { "key_1": null, "key_2": "app:Notes" },
                "default_dashboard": "Dashboard-1",
                "display": { "fullscreen": false }
            })
        );
        assert_eq!(plan.changes.len(), 2);
        assert_eq!(plan.left_out.len(), 6);
    }

    #[test]
    fn the_inspector_lists_only_real_differences() {
        let factory = json!({ "a": { "same": 1, "changed": 1, "quiet": true, "shipped": "x" } });
        let defaults = json!({ "a": { "same": 1, "changed": 1, "quiet": true, "shipped": "y" } });
        // "quiet" is missing but acts as its default; "shipped" is missing and doesn't
        let current = json!({ "a": { "same": 1, "changed": 2 }, "old": { "junk": 1, "unset": null }, "developer": { "enabled": true } });
        let found = compare(&current, &defaults, &factory);
        let names: Vec<&str> = found.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["A › Changed", "Old › Junk", "A › Shipped"]);
        assert_eq!(found[1].default, None);

        let mut settings = current;
        remove_path(&mut settings, &found[1].keys);
        assert_eq!(settings["old"], json!({ "unset": null }));
    }
}
