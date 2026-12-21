//! Clock — settings, the saved data file (config/clock.json) and its store.
//!
//! Every change is written straight away (atomically, via a temp file) so the
//! background alarm watcher and any second Clock window see it. The file is only
//! created once the user changes something.

use super::alarm::Alarm;
use super::timing::{Focus, Stopwatch, Timer, TimerState};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Alarms and timers that come due while tuiOS is closed still ring if they are
/// at most this late; older ones are reported as missed instead.
pub const GRACE_MS: i64 = 15 * 60 * 1000;

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

macro_rules! cycle_enum {
    ($name:ident { $($variant:ident => $label:expr),+ $(,)? }) => {
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn label(self) -> &'static str {
                match self { $($name::$variant => $label),+ }
            }

            pub fn next(self) -> Self {
                let i = Self::ALL.iter().position(|v| *v == self).unwrap_or(0);
                Self::ALL[(i + 1) % Self::ALL.len()]
            }

            pub fn prev(self) -> Self {
                let i = Self::ALL.iter().position(|v| *v == self).unwrap_or(0);
                Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
            }
        }
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Face {
    #[default]
    Digital,
    Analog,
    Binary,
    Words,
}
cycle_enum!(Face { Digital => "Digital", Analog => "Analog", Binary => "Binary", Words => "Word clock" });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DigitStyle {
    #[default]
    Solid,
    Lcd,
    Dots,
}
cycle_enum!(DigitStyle { Solid => "Solid blocks", Lcd => "LCD (ghost segments)", Dots => "Dot matrix" });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Cyan,
    Amber,
    Matrix,
    Violet,
    Sunset,
    Rainbow,
}
cycle_enum!(Theme {
    Cyan => "Ice cyan",
    Amber => "Amber CRT",
    Matrix => "Matrix green",
    Violet => "Violet",
    Sunset => "Sunset",
    Rainbow => "Rainbow (animated)",
});

fn yes() -> bool {
    true
}
fn d5() -> u32 {
    5
}
fn d9() -> u32 {
    9
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub face: Face,
    #[serde(default)]
    pub digits: DigitStyle,
    #[serde(default)]
    pub theme: Theme,
    #[serde(default = "yes")]
    pub use_24h: bool,
    #[serde(default = "yes")]
    pub show_seconds: bool,
    /// City used for sunrise/sunset and as the "home" row of the world clock.
    /// None = detected from the system time zone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_city: Option<String>,
    /// Ring the terminal bell while an alarm or timer is ringing.
    #[serde(default = "yes")]
    pub bell: bool,
    /// Flash the ring dialog.
    #[serde(default = "yes")]
    pub flash: bool,
    /// Stop ringing automatically after this many minutes.
    #[serde(default = "d5")]
    pub ring_minutes: u32,
    /// Snooze length given to newly created alarms.
    #[serde(default = "d9")]
    pub snooze_minutes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            face: Face::default(),
            digits: DigitStyle::default(),
            theme: Theme::default(),
            use_24h: true,
            show_seconds: true,
            home_city: None,
            bell: true,
            flash: true,
            ring_minutes: 5,
            snooze_minutes: 9,
        }
    }
}

pub fn default_cities() -> Vec<String> {
    ["New York", "London", "Tokyo", "Sydney"].iter().map(|s| s.to_string()).collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClockData {
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub alarms: Vec<Alarm>,
    #[serde(default)]
    pub timers: Vec<Timer>,
    #[serde(default)]
    pub stopwatch: Stopwatch,
    #[serde(default)]
    pub focus: Focus,
    /// World clock cities, by name from the built-in city list.
    #[serde(default = "default_cities")]
    pub cities: Vec<String>,
}

impl Default for ClockData {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            alarms: Vec::new(),
            timers: Vec::new(),
            stopwatch: Stopwatch::default(),
            focus: Focus::default(),
            cities: default_cities(),
        }
    }
}

impl ClockData {
    pub fn next_id(&self) -> u64 {
        let alarms = self.alarms.iter().map(|a| a.id);
        let timers = self.timers.iter().map(|t| t.id);
        alarms.chain(timers).max().unwrap_or(0) + 1
    }

    /// Whether something should be ringing right now (due, and not too late).
    pub fn has_due_event(&self, now: i64) -> bool {
        let due = |at: i64| at <= now && now - at <= GRACE_MS;
        self.alarms.iter().filter_map(|a| a.effective_ring()).any(|s| due(s * 1000))
            || self.timers.iter().filter_map(|t| t.state.ends_at()).any(due)
            || matches!(self.focus.state, TimerState::Running { ends_at } if due(ends_at))
    }
}

pub struct Store {
    pub data: ClockData,
    path: PathBuf,
    /// mtime of the file as we last read or wrote it, to notice other writers.
    seen: Option<SystemTime>,
    pub load_error: Option<String>,
}

fn mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

pub fn default_path() -> PathBuf {
    crate::tuios::registry::config_dir().join("clock.json")
}

/// Read the data file without side effects (used by the background watcher).
pub fn read_quietly(path: &Path) -> Option<ClockData> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

impl Store {
    pub fn load() -> Self {
        Self::load_from(default_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut load_error = None;
        let data = match fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ClockData::default(),
            Err(e) => {
                load_error = Some(format!("Could not read clock.json: {}", e));
                ClockData::default()
            }
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                // Move the unreadable file aside so a later save can't destroy it
                let backup = path.with_extension(format!("json.corrupt-{}", chrono::Utc::now().timestamp()));
                let _ = fs::rename(&path, &backup);
                load_error = Some(format!("clock.json was unreadable ({}); backed up to {}", e, backup.display()));
                ClockData::default()
            }),
        };
        let seen = mtime(&path);
        Self { data, path, seen, load_error }
    }

    pub fn save(&mut self) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(&self.data).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.path).map_err(|e| e.to_string())?;
        self.seen = mtime(&self.path);
        Ok(())
    }

    /// Pick up changes written by another Clock window. Returns true if reloaded.
    pub fn reload_if_changed(&mut self) -> bool {
        let current = mtime(&self.path);
        if current.is_none() || current == self.seen {
            return false;
        }
        self.seen = current;
        match read_quietly(&self.path) {
            Some(data) if data != self.data => {
                self.data = data;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tuios-clock-test-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("clock.json")
    }

    #[test]
    fn nothing_is_written_until_saved_and_round_trips() {
        let path = temp_path("roundtrip");
        let mut store = Store::load_from(path.clone());
        assert!(!path.exists());
        assert_eq!(store.data.cities, default_cities());
        store.data.settings.theme = Theme::Matrix;
        store.data.timers.push(Timer::new(1, "Tea", 180_000));
        store.save().unwrap();
        assert_eq!(Store::load_from(path.clone()).data, store.data);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn old_or_partial_files_get_defaults() {
        let data: ClockData = serde_json::from_str(r#"{"alarms":[{"id":3,"hour":7,"minute":15}]}"#).unwrap();
        assert!(data.alarms[0].enabled);
        assert_eq!(data.alarms[0].snooze_minutes, 9);
        assert_eq!(data.next_id(), 4);
        assert!(data.settings.show_seconds);
    }

    #[test]
    fn corrupt_file_is_backed_up() {
        let path = temp_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ nope").unwrap();
        let store = Store::load_from(path.clone());
        assert!(store.load_error.is_some());
        assert!(!path.exists(), "the unreadable file was moved aside");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn due_events_respect_the_grace_window() {
        let mut data = ClockData::default();
        let mut t = Timer::new(1, "", 60_000);
        t.start(0);
        data.timers.push(t);
        assert!(!data.has_due_event(59_000));
        assert!(data.has_due_event(60_000));
        assert!(!data.has_due_event(60_000 + GRACE_MS + 1), "too late: missed, not rung");
    }

    #[test]
    fn enums_cycle_both_ways() {
        assert_eq!(Face::Words.next(), Face::Digital);
        assert_eq!(Face::Digital.prev(), Face::Words);
        assert_eq!(Theme::Rainbow.next(), Theme::Cyan);
    }
}
