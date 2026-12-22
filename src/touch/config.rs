//! Touch settings (Settings › Touchscreen).

use std::sync::OnceLock;

use serde_json::{json, Value};

use crate::settings::persistence;
use crate::task_manager::config::choice;

pub const KEY_MODE: &str = "touch.mode";
pub const KEY_TAP: &str = "touch.tap";
pub const KEY_CONFIRM: &str = "touch.confirm_risky";
pub const KEY_SWIPE: &str = "touch.swipe_direction";
pub const KEY_SPEED: &str = "touch.scroll_speed";
pub const KEY_BAR: &str = "touch.bar";
pub const KEY_BAR_POSITION: &str = "touch.bar_position";
pub const KEY_BAR_HEIGHT: &str = "touch.bar_height";
pub const KEY_APPS_BUTTON: &str = "touch.apps_button";
pub const KEY_ARROWS: &str = "touch.arrow_keys";
pub const KEY_KEYBOARD_BUTTON: &str = "touch.keyboard_button";
pub const KEY_AUTO_KEYBOARD: &str = "touch.auto_keyboard";
pub const KEY_HOME_BUTTON: &str = "touch.home_button";
pub const KEY_OPEN_ON_START: &str = "touch.open_on_start";

pub const MODES: &[&str] = &["Auto", "On", "Off"];
pub const TAPS: &[&str] = &["One Tap Opens", "Select First"];
pub const SWIPES: &[&str] = &["Natural", "Reversed"];
pub const SPEEDS: &[&str] = &["Slow", "Normal", "Fast"];
pub const BAR_POSITIONS: &[&str] = &["Bottom", "Top"];
pub const BAR_HEIGHTS: &[&str] = &["Auto", "1 row", "2 rows", "3 rows"];
pub const APPS_BUTTONS: &[&str] = &["Running Apps", "Apps Menu"];
pub const ARROWS: &[&str] = &["When Needed", "Always", "Never"];
pub const HOME_BUTTONS: &[&str] = &["Dashboard", "Touchscreen"];

pub fn default_settings() -> Value {
    json!({
        "mode": "Auto",
        "tap": "One Tap Opens",
        "confirm_risky": true,
        "swipe_direction": "Natural",
        "scroll_speed": "Normal",
        "bar": true,
        "bar_position": "Bottom",
        "bar_height": "Auto",
        "apps_button": "Running Apps",
        "arrow_keys": "When Needed",
        "keyboard_button": true,
        "auto_keyboard": true,
        "home_button": "Dashboard",
        "open_on_start": false
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrows {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    pub on: bool,
    pub select_first: bool,
    pub confirm_risky: bool,
    pub reversed: bool,
    /// Rows scrolled per two rows swiped, so Slow can be half speed.
    pub half_steps: i32,
    pub bar: bool,
    pub bar_top: bool,
    /// None picks a height to suit the screen.
    pub bar_rows: Option<u16>,
    pub apps_menu: bool,
    pub arrows: Arrows,
    pub keyboard_button: bool,
    pub auto_keyboard: bool,
    /// Home opens the Touchscreen page instead of the dashboard.
    pub home_is_page: bool,
    /// Start tuiOS on the Touchscreen page.
    pub open_on_start: bool,
}

impl Default for Config {
    fn default() -> Self {
        from_settings(&Value::Null)
    }
}

/// Termux can bring up Android's keyboard; elsewhere there is no keyboard for us to open.
pub fn has_soft_keyboard() -> bool {
    cfg!(target_os = "android")
}

/// Devices that normally have a touchscreen: Android, and any Raspberry Pi.
pub fn touch_device() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| {
        cfg!(target_os = "android")
            || cfg!(target_os = "linux")
                && std::fs::read_to_string("/proc/device-tree/model").is_ok_and(|m| m.contains("Raspberry Pi"))
    })
}

pub fn load() -> Config {
    from_settings(&persistence::load())
}

pub fn from_settings(s: &Value) -> Config {
    let pick = |key: &str, options: &'static [&'static str]| choice(s, key, options, options[0]);
    Config {
        on: match pick(KEY_MODE, MODES).as_str() {
            "On" => true,
            "Off" => false,
            _ => touch_device(),
        },
        select_first: pick(KEY_TAP, TAPS) == "Select First",
        confirm_risky: persistence::get_bool(s, KEY_CONFIRM, true),
        reversed: pick(KEY_SWIPE, SWIPES) == "Reversed",
        half_steps: match choice(s, KEY_SPEED, SPEEDS, "Normal").as_str() {
            "Slow" => 1,
            "Fast" => 4,
            _ => 2,
        },
        bar: persistence::get_bool(s, KEY_BAR, true),
        bar_top: pick(KEY_BAR_POSITION, BAR_POSITIONS) == "Top",
        bar_rows: match pick(KEY_BAR_HEIGHT, BAR_HEIGHTS).as_str() {
            "1 row" => Some(1),
            "2 rows" => Some(2),
            "3 rows" => Some(3),
            _ => None,
        },
        apps_menu: pick(KEY_APPS_BUTTON, APPS_BUTTONS) == "Apps Menu",
        arrows: match pick(KEY_ARROWS, ARROWS).as_str() {
            "Always" => Arrows::Always,
            "Never" => Arrows::Never,
            _ => Arrows::Auto,
        },
        keyboard_button: has_soft_keyboard() && persistence::get_bool(s, KEY_KEYBOARD_BUTTON, true),
        auto_keyboard: has_soft_keyboard() && persistence::get_bool(s, KEY_AUTO_KEYBOARD, true),
        home_is_page: pick(KEY_HOME_BUTTON, HOME_BUTTONS) == "Touchscreen",
        open_on_start: persistence::get_bool(s, KEY_OPEN_ON_START, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_unknown_values_fall_back_to_the_defaults() {
        let defaults = from_settings(&json!({ "touch": default_settings() }));
        assert_eq!(Config::default(), defaults);
        assert_eq!(from_settings(&json!({ "touch": { "mode": "Sideways", "bar_height": 7 } })), defaults);
    }

    #[test]
    fn mode_overrides_the_device() {
        assert!(from_settings(&json!({ "touch": { "mode": "On" } })).on);
        assert!(!from_settings(&json!({ "touch": { "mode": "Off" } })).on);
        assert_eq!(from_settings(&json!({})).on, touch_device());
    }
}
