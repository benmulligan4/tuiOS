//! Clock — alarms and their scheduling.
//!
//! An alarm stores the exact instant it will next ring (`next_ring`, unix seconds)
//! rather than recomputing it every frame. That keeps "has it already rung?" simple,
//! survives restarts, and lets the background watcher see upcoming alarms cheaply.

use chrono::{DateTime, Datelike, Duration, Local, NaiveTime, TimeZone, Weekday};
use serde::{Deserialize, Serialize};

pub const DAY_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub const DAY_LETTER: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
pub const WEEKDAYS: u8 = 0b001_1111;
pub const WEEKENDS: u8 = 0b110_0000;
pub const EVERY_DAY: u8 = 0b111_1111;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Challenge {
    /// Stop with a single key press.
    #[default]
    Off,
    /// Solve a sum before the alarm can be stopped (snooze still works).
    Math,
}

impl Challenge {
    pub fn label(self) -> &'static str {
        match self {
            Challenge::Off => "Button",
            Challenge::Math => "Math puzzle",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Challenge::Off => Challenge::Math,
            Challenge::Math => Challenge::Off,
        }
    }
}

fn yes() -> bool {
    true
}

fn default_snooze() -> u32 {
    9
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alarm {
    pub id: u64,
    pub hour: u8,
    pub minute: u8,
    #[serde(default)]
    pub label: String,
    /// Bit 0 = Monday … bit 6 = Sunday. 0 = rings once.
    #[serde(default)]
    pub days: u8,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "default_snooze")]
    pub snooze_minutes: u32,
    #[serde(default)]
    pub challenge: Challenge,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_ring: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<i64>,
    #[serde(default)]
    pub skip_next: bool,
}

pub fn day_bit(day: Weekday) -> u8 {
    1 << day.num_days_from_monday()
}

/// First instant strictly after `after` (unix seconds) when an alarm set for
/// `hour:minute` on `days` rings in time zone `tz`. A time skipped by a DST change
/// rings an hour later instead of being lost.
pub fn next_occurrence<Tz: TimeZone>(tz: &Tz, hour: u8, minute: u8, days: u8, after: i64) -> Option<i64> {
    let start = DateTime::from_timestamp(after, 0)?.with_timezone(tz).date_naive();
    let time = NaiveTime::from_hms_opt(hour as u32, minute as u32, 0)?;
    for offset in 0..=8 {
        let date = start + Duration::days(offset);
        if days != 0 && days & day_bit(date.weekday()) == 0 {
            continue;
        }
        let naive = date.and_time(time);
        let Some(at) = tz
            .from_local_datetime(&naive)
            .earliest()
            .or_else(|| tz.from_local_datetime(&(naive + Duration::hours(1))).earliest())
        else {
            continue;
        };
        if at.timestamp() > after {
            return Some(at.timestamp());
        }
    }
    None
}

pub fn repeat_label(days: u8) -> String {
    match days & EVERY_DAY {
        0 => "Once".into(),
        EVERY_DAY => "Every day".into(),
        WEEKDAYS => "Weekdays".into(),
        WEEKENDS => "Weekends".into(),
        d => (0..7)
            .filter(|i| d & (1 << i) != 0)
            .map(|i| DAY_SHORT[i])
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The presets offered by the editor's "Repeat" row, in cycling order.
pub const REPEAT_PRESETS: [u8; 4] = [0, EVERY_DAY, WEEKDAYS, WEEKENDS];

impl Alarm {
    pub fn new(id: u64, hour: u8, minute: u8) -> Self {
        Self {
            id,
            hour,
            minute,
            label: String::new(),
            days: 0,
            enabled: true,
            snooze_minutes: default_snooze(),
            challenge: Challenge::Off,
            next_ring: None,
            snoozed_until: None,
            skip_next: false,
        }
    }

    pub fn title(&self) -> &str {
        if self.label.trim().is_empty() { "Alarm" } else { self.label.as_str() }
    }

    /// When it will actually ring next (snooze wins over the schedule).
    pub fn effective_ring(&self) -> Option<i64> {
        if !self.enabled {
            return None;
        }
        self.snoozed_until.or(self.next_ring)
    }

    /// Recompute the schedule from `now` (after creating, editing or enabling).
    pub fn arm(&mut self, now: i64) {
        self.arm_in(&Local, now);
    }

    pub fn arm_in<Tz: TimeZone>(&mut self, tz: &Tz, now: i64) {
        self.snoozed_until = None;
        self.skip_next = false;
        self.next_ring = if self.enabled {
            next_occurrence(tz, self.hour, self.minute, self.days, now)
        } else {
            None
        };
    }

    pub fn set_enabled(&mut self, on: bool, now: i64) {
        self.enabled = on;
        self.arm(now);
    }

    /// The alarm has started ringing (or was missed): move on to the next occurrence.
    /// One-off alarms switch themselves off; snoozing turns them back on.
    pub fn fired(&mut self, now: i64) {
        self.fired_in(&Local, now);
    }

    pub fn fired_in<Tz: TimeZone>(&mut self, tz: &Tz, now: i64) {
        self.snoozed_until = None;
        self.skip_next = false;
        if self.days == 0 {
            self.enabled = false;
            self.next_ring = None;
        } else {
            self.next_ring = next_occurrence(tz, self.hour, self.minute, self.days, now);
        }
    }

    pub fn snooze(&mut self, now: i64) {
        self.enabled = true;
        self.snoozed_until = Some(now + self.snooze_minutes.max(1) as i64 * 60);
    }

    /// Skip the next ring of a repeating alarm, or undo the skip.
    pub fn toggle_skip(&mut self, now: i64) {
        self.toggle_skip_in(&Local, now);
    }

    pub fn toggle_skip_in<Tz: TimeZone>(&mut self, tz: &Tz, now: i64) {
        if self.skip_next {
            self.arm_in(tz, now);
            return;
        }
        let Some(next) = self.next_ring else { return };
        if self.days == 0 {
            return;
        }
        self.snoozed_until = None;
        self.next_ring = next_occurrence(tz, self.hour, self.minute, self.days, next);
        self.skip_next = true;
    }

    pub fn repeat_label(&self) -> String {
        repeat_label(self.days)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, Utc};

    fn ts<Tz: TimeZone>(tz: &Tz, y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        tz.from_local_datetime(&NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap())
            .earliest()
            .unwrap()
            .timestamp()
    }

    #[test]
    fn once_alarm_rings_today_or_tomorrow() {
        // 2026-12-21 is a Monday
        let now = ts(&Utc, 2026, 12, 21, 6, 30);
        assert_eq!(next_occurrence(&Utc, 7, 0, 0, now), Some(ts(&Utc, 2026, 12, 21, 7, 0)));
        let late = ts(&Utc, 2026, 12, 21, 7, 0);
        assert_eq!(next_occurrence(&Utc, 7, 0, 0, late), Some(ts(&Utc, 2026, 12, 22, 7, 0)));
    }

    #[test]
    fn weekday_alarm_skips_the_weekend() {
        let friday_evening = ts(&Utc, 2026, 12, 25, 20, 0);
        assert_eq!(
            next_occurrence(&Utc, 7, 0, WEEKDAYS, friday_evening),
            Some(ts(&Utc, 2026, 12, 28, 7, 0)),
            "Friday night → Monday morning"
        );
        let saturday = ts(&Utc, 2026, 12, 26, 9, 0);
        assert_eq!(next_occurrence(&Utc, 10, 0, WEEKENDS, saturday), Some(ts(&Utc, 2026, 12, 26, 10, 0)));
    }

    #[test]
    fn dst_gap_rings_an_hour_later() {
        let london: chrono_tz::Tz = "Europe/London".parse().unwrap();
        // Clocks go forward at 01:00 on 2026-03-29; 01:30 does not exist that day
        let before = ts(&london, 2026, 3, 28, 22, 0);
        let rings = next_occurrence(&london, 1, 30, 0, before).unwrap();
        assert_eq!(rings, ts(&london, 2026, 3, 29, 2, 30));
    }

    #[test]
    fn firing_snoozing_and_skipping() {
        let now = ts(&Utc, 2026, 12, 21, 6, 0);
        let mut once = Alarm::new(1, 7, 0);
        once.arm_in(&Utc, now);
        let ring = once.effective_ring().unwrap();
        once.fired_in(&Utc, ring);
        assert!(!once.enabled && once.effective_ring().is_none(), "one-off alarms switch off");
        once.snooze(ring);
        assert_eq!(once.effective_ring(), Some(ring + 9 * 60), "snooze re-enables it");

        let mut daily = Alarm::new(2, 7, 0);
        daily.days = EVERY_DAY;
        daily.arm_in(&Utc, now);
        daily.toggle_skip_in(&Utc, now);
        assert!(daily.skip_next);
        assert_eq!(daily.next_ring, Some(ts(&Utc, 2026, 12, 22, 7, 0)));
        daily.toggle_skip_in(&Utc, now);
        assert_eq!(daily.next_ring, Some(ts(&Utc, 2026, 12, 21, 7, 0)), "un-skipping restores today");
        daily.fired_in(&Utc, ts(&Utc, 2026, 12, 21, 7, 0));
        assert!(daily.enabled);
        assert_eq!(daily.next_ring, Some(ts(&Utc, 2026, 12, 22, 7, 0)));
    }

    #[test]
    fn repeat_labels() {
        assert_eq!(repeat_label(0), "Once");
        assert_eq!(repeat_label(WEEKDAYS), "Weekdays");
        assert_eq!(repeat_label(0b101_0101), "Mon, Wed, Fri, Sun");
    }
}
