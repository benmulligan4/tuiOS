/// Backup & Restore — export the config files into one JSON bundle in `backups/`, and
/// import one back by merging it into this device's settings.
///
/// Importing never copies apps.json / dashboards.json (they describe binaries on the
/// other device); they only tell us which apps to offer for reinstalling here.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::app_store::actions as store;
use crate::app_store::state::InstallLocation;
use crate::settings::persistence;
use crate::task_manager::clean_text;
use crate::tuios::registry;

const FORMAT: u64 = 1;
const FILES: &[&str] = &["settings.json", "apps.json", "dashboards.json", "registered-apps.json"];

/// Settings that only make sense on the device they were made on; never imported.
const DEVICE_SPECIFIC: &[&str] = &[
    "display.fullscreen",
    "appearance.new_window_keeps_tuios_open",
    "task_manager.nvidia_stats",
    "task_manager.startup_apps",
    "task_manager.startup_modes",
    "touch.mode",
    "developer",
];

/// Heading for settings that are not in a section, like the default dashboard.
const GENERAL: &str = "General";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupKind {
    Export,
    /// Made automatically before an import or Restore Defaults.
    Auto,
}

#[derive(Debug, Clone)]
pub struct BackupInfo {
    pub path: PathBuf,
    pub kind: BackupKind,
    pub label: String,
    pub device: String,
    pub os: String,
    pub created: String,
    created_unix: i64,
}

impl BackupInfo {
    pub fn title(&self) -> String {
        match self.kind {
            BackupKind::Auto => "Automatic backup".into(),
            BackupKind::Export if self.label.is_empty() => "Export".into(),
            BackupKind::Export => self.label.clone(),
        }
    }

    pub fn file_name(&self) -> String {
        self.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()
    }
}

pub fn backups_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_default().join("backups")
}

fn device_name() -> String {
    sysinfo::System::host_name()
        .map(|h| clean_text(h.trim()))
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "tuiOS".into())
}

/// Filename-safe version of a label: letters, digits, '-' and '_' only.
fn slug(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else if (c == ' ' || c == '-') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').chars().take(max).collect()
}

fn read_info(path: PathBuf, bundle: &Value) -> Option<BackupInfo> {
    bundle.get("tuios_backup")?.as_u64()?;
    if !bundle.get("files")?.is_object() {
        return None;
    }
    let text = |key: &str| bundle.get(key).and_then(|v| v.as_str()).map(clean_text).unwrap_or_default();
    Some(BackupInfo {
        kind: if text("type") == "auto" { BackupKind::Auto } else { BackupKind::Export },
        label: text("label"),
        device: text("device"),
        os: text("os"),
        created: text("created"),
        created_unix: bundle.get("created_unix").and_then(|v| v.as_i64()).unwrap_or(0),
        path,
    })
}

fn load_bundle(path: &PathBuf) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("Could not read backup: {}", e))?;
    serde_json::from_str(&text).map_err(|_| "That backup file is damaged or not a tuiOS backup".to_string())
}

/// Write every config file into one bundle in the backups folder.
pub fn export(label: &str, kind: BackupKind) -> Result<BackupInfo, String> {
    let dir = backups_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {}", dir.display(), e))?;

    let mut files = Map::new();
    files.insert("settings.json".into(), persistence::load());
    for name in FILES.iter().filter(|n| **n != "settings.json") {
        let parsed = fs::read_to_string(registry::config_dir().join(name))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok());
        if let Some(value) = parsed {
            files.insert(name.to_string(), value);
        }
    }

    let now = chrono::Local::now();
    let device = device_name();
    let label = clean_text(label.trim());
    let prefix = if kind == BackupKind::Auto { "auto-backup" } else { "tuios-settings" };
    let device_slug = slug(&device, 24);
    let mut name = format!(
        "{}_{}_{}",
        prefix,
        if device_slug.is_empty() { "device".to_string() } else { device_slug },
        now.format("%Y-%m-%d_%H%M%S")
    );
    let label_slug = slug(&label, 32);
    if !label_slug.is_empty() {
        name.push('_');
        name.push_str(&label_slug);
    }
    let path = dir.join(format!("{}.json", name));

    let bundle = serde_json::json!({
        "tuios_backup": FORMAT,
        "type": if kind == BackupKind::Auto { "auto" } else { "export" },
        "label": label,
        "device": device,
        "os": std::env::consts::OS,
        "created": now.format("%Y-%m-%d %H:%M").to_string(),
        "created_unix": now.timestamp(),
        "files": files,
    });
    let text = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| format!("Could not write {}: {}", path.display(), e))?;
    crate::utilities::logging::settings(&format!("Settings backed up to {}", path.display()));
    read_info(path, &bundle).ok_or_else(|| "Backup written but unreadable".into())
}

/// Every backup in the folder, newest first. Files that are not tuiOS backups are ignored.
pub fn list() -> Vec<BackupInfo> {
    let Ok(entries) = fs::read_dir(backups_dir()) else { return Vec::new() };
    let mut out: Vec<BackupInfo> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map_or(false, |x| x == "json"))
        .filter_map(|p| {
            let bundle = load_bundle(&p).ok()?;
            read_info(p, &bundle)
        })
        .collect();
    out.sort_by(|a, b| b.created_unix.cmp(&a.created_unix).then_with(|| b.path.cmp(&a.path)));
    out
}

pub fn delete(info: &BackupInfo) -> Result<(), String> {
    fs::remove_file(&info.path).map_err(|e| format!("Could not delete {}: {}", info.file_name(), e))?;
    crate::utilities::logging::settings(&format!("Deleted backup {}", info.file_name()));
    Ok(())
}

/// Back up the current settings, then reset settings.json to the defaults.
pub fn restore_defaults() -> Result<String, String> {
    restore(persistence::default_settings(), "defaults")
}

/// The same, with the defaults built into the code instead of default-settings.json.
pub fn restore_factory() -> Result<String, String> {
    restore(persistence::factory_settings(), "factory defaults")
}

fn restore(mut settings: Value, name: &str) -> Result<String, String> {
    export("", BackupKind::Auto).map_err(|e| format!("Not restored — could not back up first: {}", e))?;
    // Developer mode is a way into the settings, not one of them
    if let Some(developer) = persistence::load().get("developer") {
        settings["developer"] = developer.clone();
    }
    persistence::save(&settings);
    crate::utilities::logging::settings(&format!("Settings restored to {}", name));
    Ok(format!("Settings restored to {}. Your previous settings were saved as an automatic backup.", name))
}

// ── Import ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct Change {
    keys: Vec<String>,
    value: Value,
    /// "Appearance", or `GENERAL` for settings that are not in a section.
    pub section: String,
    /// "Accent Color"
    pub name: String,
    pub old: String,
    pub new: String,
    /// Points at this app/dashboard, which is only applied if it gets queued for install.
    pub needs: Option<String>,
    /// Ticked in the preview. See `ImportPlan::takes` for whether it is really imported.
    selected: bool,
}

#[derive(Debug, Clone)]
pub struct MissingApp {
    pub key: String,
    pub label: String,
    pub dashboard: bool,
    /// How to install it here; None = this App Store has no entry for it.
    pub location: Option<InstallLocation>,
    pub repository: String,
    /// App Store entry to add first, when this device's store has never heard of the app.
    new_entry: Option<Value>,
    /// Ticked in the preview. Never true without a `location`.
    selected: bool,
}

impl MissingApp {
    pub fn unknown_here(&self) -> bool {
        self.new_entry.is_some()
    }
}

/// Something in the preview that can be ticked.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    Everything,
    /// Every setting in the section with this name.
    Section(String),
    Setting(usize),
    Apps,
    App(usize),
}

impl Pick {
    fn has_setting(&self, i: usize, change: &Change) -> bool {
        match self {
            Pick::Everything => true,
            Pick::Section(name) => change.section == *name,
            Pick::Setting(n) => *n == i,
            Pick::Apps | Pick::App(_) => false,
        }
    }

    fn has_app(&self, i: usize, app: &MissingApp) -> bool {
        app.location.is_some()
            && match self {
                Pick::Everything | Pick::Apps => true,
                Pick::App(n) => *n == i,
                Pick::Section(_) | Pick::Setting(_) => false,
            }
    }
}

#[derive(Debug, Clone)]
pub struct ImportPlan {
    pub info: BackupInfo,
    pub changes: Vec<Change>,
    /// Settings left alone because they belong to the other device.
    pub device_specific: Vec<String>,
    /// Settings left alone because the app they point at cannot be installed here.
    pub unavailable: Vec<String>,
    /// Installed on the other device, not here.
    pub missing: Vec<MissingApp>,
}

impl ImportPlan {
    /// True when there is nothing to choose from.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.missing.iter().all(|m| m.location.is_none())
    }

    /// The ticked apps.
    pub fn apps(&self) -> impl Iterator<Item = &MissingApp> {
        self.missing.iter().filter(|m| m.selected)
    }

    /// The settings that would be imported, with or without installing the ticked apps.
    pub fn settings(&self, queue_apps: bool) -> impl Iterator<Item = &Change> {
        self.changes.iter().filter(move |c| self.takes(c) && (queue_apps || c.needs.is_none()))
    }

    /// Ticked, and so is the app it needs.
    fn takes(&self, change: &Change) -> bool {
        change.selected && change.needs.as_ref().map_or(true, |key| self.apps().any(|a| a.key == *key))
    }

    /// How many of the settings and apps in `pick` are ticked, and how many there are.
    pub fn ticked(&self, pick: &Pick) -> (usize, usize) {
        let settings =
            self.changes.iter().enumerate().filter(|(i, c)| pick.has_setting(*i, c)).map(|(_, c)| self.takes(c));
        let apps = self.missing.iter().enumerate().filter(|(i, m)| pick.has_app(*i, m)).map(|(_, m)| m.selected);
        settings.chain(apps).fold((0, 0), |(on, total), ticked| (on + ticked as usize, total + 1))
    }

    /// Untick `pick` if all of it is ticked, otherwise tick all of it. Ticking a setting
    /// also ticks the app it needs.
    pub fn toggle(&mut self, pick: &Pick) {
        let (ticked, total) = self.ticked(pick);
        let on = ticked < total;
        let mut needed = HashSet::new();
        for (i, change) in self.changes.iter_mut().enumerate() {
            if pick.has_setting(i, change) {
                change.selected = on;
                if on {
                    needed.extend(change.needs.clone());
                }
            }
        }
        for (i, app) in self.missing.iter_mut().enumerate() {
            if pick.has_app(i, app) {
                app.selected = on;
            } else if app.location.is_some() && needed.contains(&app.key) {
                app.selected = true;
            }
        }
    }
}

/// Result of applying an import, for the main loop to finish (it owns the install queue).
pub struct Applied {
    pub settings: usize,
    pub jobs: Vec<(String, String, InstallLocation)>,
}

pub(super) fn flatten(value: &Value, keys: &mut Vec<String>, out: &mut Vec<(Vec<String>, Value)>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                keys.push(k.clone());
                flatten(v, keys, out);
                keys.pop();
            }
        }
        _ if !keys.is_empty() => out.push((keys.clone(), value.clone())),
        _ => {}
    }
}

pub(super) fn get_path<'a>(value: &'a Value, keys: &[String]) -> Option<&'a Value> {
    keys.iter().try_fold(value, |v, k| v.get(k))
}

pub(super) fn set_path(value: &mut Value, keys: &[String], new: Value) {
    let Some((last, parents)) = keys.split_last() else { return };
    let mut current = value;
    for key in parents {
        if !current.get(key).map_or(false, |v| v.is_object()) {
            current[key.as_str()] = Value::Object(Map::new());
        }
        current = current.get_mut(key.as_str()).expect("just inserted");
    }
    current[last.as_str()] = new;
}

fn title_case(segment: &str) -> String {
    segment
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// "appearance.accent_color" → "Appearance › Accent Color"; app keys are kept as written.
pub(super) fn pretty(keys: &[String]) -> String {
    keys.iter()
        .enumerate()
        .map(|(i, k)| if keys[0] == "app_store" && i == 2 { clean_text(k) } else { title_case(k) })
        .collect::<Vec<_>>()
        .join(" › ")
}

/// "Appearance › Accent Color" → ("Appearance", "Accent Color")
fn in_section(name: &str) -> (String, String) {
    let (section, name) = name.split_once(" › ").unwrap_or((GENERAL, name));
    (section.to_string(), name.to_string())
}

pub(super) fn show(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".into(),
        Some(Value::Bool(b)) => if *b { "On".into() } else { "Off".into() },
        Some(Value::String(s)) if s.is_empty() => "(empty)".into(),
        Some(Value::String(s)) => clean_text(s),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Array(items)) => {
            let words: Vec<String> = items.iter().filter_map(|v| v.as_str()).map(clean_text).collect();
            let joined = words.join(", ");
            if words.len() == items.len() && joined.chars().count() <= 40 {
                if joined.is_empty() { "(empty)".into() } else { joined }
            } else {
                format!("{} items", items.len())
            }
        }
        Some(Value::Object(_)) => "…".into(),
    }
}

pub(super) fn is_device_specific(path: &str) -> bool {
    DEVICE_SPECIFIC.iter().any(|d| path == *d || path.starts_with(&format!("{}.", d)))
}

/// The app or dashboard a setting points at, if any.
pub(super) fn referenced(keys: &[String], value: &Value) -> Option<String> {
    let first = keys.first()?.as_str();
    match (first, keys.len()) {
        ("hotkeys", 2) => {
            let s = value.as_str()?;
            s.strip_prefix("app:").or_else(|| s.strip_prefix("dashboard:")).map(str::to_string)
        }
        ("default_dashboard", 1) => value.as_str().map(str::to_string),
        ("app_store", 3) if keys[1] == "window_modes" => Some(keys[2].clone()),
        _ => None,
    }
}

/// Where to reinstall: the method the other device used, if this store offers it.
fn pick_location(meta: &Value, source: Option<&str>) -> InstallLocation {
    let methods = store::install_methods_for(meta);
    let wanted = match source {
        Some("global") => Some(InstallLocation::Global),
        Some("git") => Some(InstallLocation::Git),
        Some("local") => Some(InstallLocation::Local),
        _ => None,
    };
    wanted
        .filter(|w| methods.contains(w))
        .or_else(|| methods.first().copied())
        .unwrap_or(InstallLocation::Global)
}

/// Work out what importing `info` would change, without touching anything.
pub fn plan(info: &BackupInfo) -> Result<ImportPlan, String> {
    let bundle = load_bundle(&info.path)?;
    let empty = Value::Object(Map::new());
    let files = bundle.get("files").unwrap_or(&empty);
    let theirs_registered = files.get("registered-apps.json").unwrap_or(&empty);

    let apps_here = registry::load_apps();
    let dashboards_here = registry::load_dashboards();
    let registered_here = registry::load_registered_apps();
    let installed = |key: &str| apps_here.contains_key(key) || dashboards_here.contains_key(key);

    let mut missing = Vec::new();
    for (file, dashboard) in [("apps.json", false), ("dashboards.json", true)] {
        let Some(entries) = files.get(file).and_then(|v| v.as_object()) else { continue };
        let here: &HashMap<String, Value> = if dashboard { &dashboards_here } else { &apps_here };
        for (key, entry) in entries {
            let internal = entry.get("type").and_then(|v| v.as_str()) == Some("internal");
            if internal || registry::is_builtin_store_key(key) || here.contains_key(key) {
                continue;
            }
            let theirs = theirs_registered.get(key).filter(|v| v.is_object()).cloned();
            let new_entry = if registered_here.contains_key(key) {
                None
            } else {
                theirs.map(|mut e| {
                    if e.get("tuiOS_approved").is_none() {
                        e["tuiOS_approved"] = Value::Bool(false);
                    }
                    e
                })
            };
            let meta = registered_here.get(key).or(new_entry.as_ref());
            let text = |v: Option<&Value>, field: &str| {
                v.and_then(|m| m.get(field)).and_then(|s| s.as_str()).map(clean_text)
            };
            let location = meta.map(|m| pick_location(m, entry.get("source").and_then(|v| v.as_str())));
            missing.push(MissingApp {
                key: key.clone(),
                label: text(meta, "label").or_else(|| text(Some(entry), "label")).unwrap_or_else(|| clean_text(key)),
                dashboard,
                location,
                repository: text(meta, "repository").unwrap_or_default(),
                new_entry,
                selected: location.is_some(),
            });
        }
    }
    missing.sort_by_key(|m| m.label.to_lowercase());
    let queueable: HashSet<String> =
        missing.iter().filter(|m| m.location.is_some()).map(|m| m.key.clone()).collect();

    let current = persistence::load();
    let mut leaves = Vec::new();
    flatten(files.get("settings.json").unwrap_or(&empty), &mut Vec::new(), &mut leaves);
    let mut changes = Vec::new();
    let mut device_specific = Vec::new();
    let mut unavailable = Vec::new();
    for (keys, value) in leaves {
        let old = get_path(&current, &keys);
        if old == Some(&value) || (old.is_none() && value.is_null()) {
            continue;
        }
        let name = pretty(&keys);
        if is_device_specific(&keys.join(".")) {
            device_specific.push(name);
            continue;
        }
        let needs = match referenced(&keys, &value) {
            Some(target) if !installed(&target) => {
                if !queueable.contains(&target) {
                    unavailable.push(name);
                    continue;
                }
                Some(target)
            }
            _ => None,
        };
        let (section, name) = in_section(&name);
        let (old, new) = (show(old), show(Some(&value)));
        changes.push(Change { keys, value, section, name, old, new, needs, selected: true });
    }
    // Settings outside a section can be anywhere in the file, but are listed together
    changes.sort_by_key(|c| c.section != GENERAL);

    Ok(ImportPlan { info: info.clone(), changes, device_specific, unavailable, missing })
}

/// Back up the current setup, merge the ticked settings into settings.json and, when
/// `queue_apps`, add any ticked apps this App Store has never heard of to it. Returns the
/// install jobs for the caller to queue.
pub fn apply(plan: &ImportPlan, queue_apps: bool) -> Result<Applied, String> {
    export("", BackupKind::Auto).map_err(|e| format!("Import cancelled — could not back up first: {}", e))?;

    let mut settings = persistence::load();
    let mut count = 0;
    for change in plan.settings(queue_apps) {
        set_path(&mut settings, &change.keys, change.value.clone());
        count += 1;
    }
    persistence::save(&settings);

    let mut jobs = Vec::new();
    if queue_apps {
        let mut registered = registry::load_registered_apps();
        let mut added = false;
        for app in plan.apps() {
            let Some(location) = app.location else { continue };
            if let Some(entry) = &app.new_entry {
                registered.insert(app.key.clone(), entry.clone());
                added = true;
            }
            jobs.push((app.key.clone(), app.label.clone(), location));
        }
        if added {
            registry::save_config("registered-apps.json", &registered);
        }
    }
    crate::utilities::logging::settings(&format!(
        "Imported {} settings from {} ({} apps to install)",
        count,
        plan.info.file_name(),
        jobs.len()
    ));
    Ok(Applied { settings: count, jobs })
}

/// Two Appearance settings, one outside any section, a hotkey for btop (which can be
/// installed) and an app that can't be.
#[cfg(test)]
pub(super) fn sample_plan() -> ImportPlan {
    let change = |path: &str, value: &str| {
        let keys: Vec<String> = path.split('.').map(str::to_string).collect();
        let value = Value::from(value);
        let (section, name) = in_section(&pretty(&keys));
        let needs = referenced(&keys, &value);
        Change { section, name, old: "Old".into(), new: show(Some(&value)), needs, selected: true, keys, value }
    };
    let app = |key: &str, location: Option<InstallLocation>| MissingApp {
        key: key.into(),
        label: key.into(),
        dashboard: false,
        location,
        repository: String::new(),
        new_entry: None,
        selected: location.is_some(),
    };
    ImportPlan {
        info: BackupInfo {
            path: "backup.json".into(),
            kind: BackupKind::Export,
            label: "My Pi".into(),
            device: "pi".into(),
            os: "linux".into(),
            created: "2026-12-22 12:00".into(),
            created_unix: 0,
        },
        changes: vec![
            change("theme", "dark"),
            change("appearance.accent_color", "Red"),
            change("appearance.border_style", "Double"),
            change("hotkeys.key_1", "app:btop"),
        ],
        device_specific: vec!["Display › Fullscreen".into()],
        unavailable: Vec::new(),
        missing: vec![app("btop", Some(InstallLocation::Global)), app("lost", None)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(path: &str) -> Vec<String> {
        path.split('.').map(str::to_string).collect()
    }

    fn names(plan: &ImportPlan, queue_apps: bool) -> Vec<&str> {
        plan.settings(queue_apps).map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn only_ticked_settings_are_imported() {
        let mut plan = sample_plan();
        assert_eq!(names(&plan, true), ["Theme", "Accent Color", "Border Style", "Key 1"]);
        plan.toggle(&Pick::Setting(1));
        assert_eq!(names(&plan, true), ["Theme", "Border Style", "Key 1"]);

        let appearance = Pick::Section("Appearance".into());
        assert_eq!(plan.ticked(&appearance), (1, 2));
        plan.toggle(&appearance);
        assert_eq!(plan.ticked(&appearance), (2, 2), "a partly ticked section fills up first");
        plan.toggle(&appearance);
        assert_eq!(names(&plan, true), ["Theme", "Key 1"]);

        plan.toggle(&Pick::Everything);
        plan.toggle(&Pick::Everything);
        assert_eq!(plan.ticked(&Pick::Everything), (0, 5), "an app that can't be installed doesn't count");
        assert!(names(&plan, true).is_empty() && plan.apps().next().is_none());
    }

    #[test]
    fn a_setting_goes_with_the_app_it_needs() {
        let mut plan = sample_plan();
        let hotkey = Pick::Setting(3);
        assert!(!names(&plan, false).contains(&"Key 1"), "not without installing the apps");

        plan.toggle(&Pick::App(0));
        assert_eq!(plan.ticked(&hotkey), (0, 1));
        assert!(!names(&plan, true).contains(&"Key 1"));

        plan.toggle(&hotkey);
        assert_eq!(plan.ticked(&Pick::App(0)), (1, 1), "ticking the setting ticks its app");
        assert!(names(&plan, true).contains(&"Key 1"));

        plan.toggle(&Pick::App(1));
        assert_eq!(plan.apps().count(), 1, "an app that can't be installed can't be ticked");
    }

    #[test]
    fn flatten_and_set_round_trip() {
        let src = serde_json::json!({ "a": { "b": 1, "c": [1, 2] }, "d": "x" });
        let mut leaves = Vec::new();
        flatten(&src, &mut Vec::new(), &mut leaves);
        let mut rebuilt = serde_json::json!({});
        for (k, v) in leaves {
            set_path(&mut rebuilt, &k, v);
        }
        assert_eq!(rebuilt, src);
    }

    #[test]
    fn device_specific_and_references() {
        assert!(is_device_specific("display.fullscreen"));
        assert!(is_device_specific("task_manager.startup_modes.app:btop"));
        assert!(!is_device_specific("display.fullscreen_extra"));
        assert_eq!(referenced(&keys("hotkeys.key_1"), &Value::from("app:btop")), Some("btop".into()));
        assert_eq!(referenced(&keys("app_store.window_modes.btop"), &Value::from("fullscreen")), Some("btop".into()));
        assert_eq!(referenced(&keys("appearance.accent_color"), &Value::from("Red")), None);
    }

    #[test]
    fn labels_and_names() {
        assert_eq!(slug("My Pi: living room!", 32), "My-Pi-living-room");
        assert_eq!(pretty(&keys("appearance.accent_color")), "Appearance › Accent Color");
        assert_eq!(show(Some(&Value::Bool(true))), "On");
        assert_eq!(show(Some(&serde_json::json!(["Games", "Tools"]))), "Games, Tools");
    }
}
