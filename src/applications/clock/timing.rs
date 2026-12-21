//! Clock — stopwatch, countdown timers and the Pomodoro focus cycle.
//!
//! Everything is stored as absolute epoch milliseconds, so a running stopwatch
//! or timer keeps counting while the app is closed or tuiOS restarts.

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Stopwatch
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stopwatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    #[serde(default)]
    pub accumulated_ms: i64,
    /// Cumulative split times (elapsed at the moment each lap was taken).
    #[serde(default)]
    pub laps: Vec<i64>,
}

impl Stopwatch {
    pub fn running(&self) -> bool {
        self.started_at.is_some()
    }

    pub fn elapsed(&self, now: i64) -> i64 {
        self.accumulated_ms + self.started_at.map(|s| (now - s).max(0)).unwrap_or(0)
    }

    pub fn toggle(&mut self, now: i64) {
        match self.started_at.take() {
            Some(start) => self.accumulated_ms += (now - start).max(0),
            None => self.started_at = Some(now),
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn lap(&mut self, now: i64) {
        if self.running() {
            self.laps.push(self.elapsed(now));
        }
    }

    pub fn is_pristine(&self) -> bool {
        !self.running() && self.accumulated_ms == 0 && self.laps.is_empty()
    }

    /// Individual lap durations, oldest first.
    pub fn lap_durations(&self) -> Vec<i64> {
        let mut prev = 0;
        self.laps
            .iter()
            .map(|&split| {
                let d = split - prev;
                prev = split;
                d
            })
            .collect()
    }

    /// The lap currently being run (time since the last split).
    pub fn current_lap(&self, now: i64) -> i64 {
        self.elapsed(now) - self.laps.last().copied().unwrap_or(0)
    }

    /// Indices of the fastest and slowest completed laps (needs at least two laps).
    pub fn extremes(&self) -> Option<(usize, usize)> {
        let laps = self.lap_durations();
        if laps.len() < 2 {
            return None;
        }
        let fastest = (0..laps.len()).min_by_key(|&i| laps[i])?;
        let slowest = (0..laps.len()).max_by_key(|&i| laps[i])?;
        Some((fastest, slowest))
    }

    pub fn average_lap(&self) -> Option<i64> {
        let n = self.laps.len() as i64;
        (n > 0).then(|| self.laps.last().copied().unwrap_or(0) / n)
    }
}

// ---------------------------------------------------------------------------
// Countdown timers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum TimerState {
    #[default]
    Idle,
    Running {
        ends_at: i64,
    },
    Paused {
        remaining_ms: i64,
    },
    Done {
        at: i64,
    },
}

impl TimerState {
    pub fn remaining(&self, total: i64, now: i64) -> i64 {
        match *self {
            TimerState::Idle => total,
            TimerState::Running { ends_at } => (ends_at - now).max(0),
            TimerState::Paused { remaining_ms } => remaining_ms.max(0),
            TimerState::Done { .. } => 0,
        }
    }

    pub fn ends_at(&self) -> Option<i64> {
        match *self {
            TimerState::Running { ends_at } => Some(ends_at),
            _ => None,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self, TimerState::Running { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timer {
    pub id: u64,
    #[serde(default)]
    pub label: String,
    pub duration_ms: i64,
    /// Time added on top of the preset while running ("+1 min"); cleared on reset.
    #[serde(default)]
    pub extra_ms: i64,
    /// Restart automatically every time it finishes (an interval timer).
    #[serde(default)]
    pub repeat: bool,
    #[serde(default)]
    pub state: TimerState,
}

impl Timer {
    pub fn new(id: u64, label: &str, duration_ms: i64) -> Self {
        Self { id, label: label.to_string(), duration_ms, extra_ms: 0, repeat: false, state: TimerState::Idle }
    }

    pub fn title(&self) -> String {
        if self.label.trim().is_empty() {
            format!("{} timer", super::widgets::fmt_duration_words(self.duration_ms))
        } else {
            self.label.clone()
        }
    }

    pub fn total(&self) -> i64 {
        (self.duration_ms + self.extra_ms).max(1)
    }

    pub fn remaining(&self, now: i64) -> i64 {
        self.state.remaining(self.total(), now)
    }

    /// Fraction of the countdown already elapsed, 0.0 → 1.0.
    pub fn progress(&self, now: i64) -> f64 {
        match self.state {
            TimerState::Idle => 0.0,
            TimerState::Done { .. } => 1.0,
            _ => (1.0 - self.remaining(now) as f64 / self.total() as f64).clamp(0.0, 1.0),
        }
    }

    pub fn start(&mut self, now: i64) {
        self.state = match self.state {
            TimerState::Paused { remaining_ms } => TimerState::Running { ends_at: now + remaining_ms },
            TimerState::Running { ends_at } => TimerState::Running { ends_at },
            TimerState::Idle | TimerState::Done { .. } => {
                self.extra_ms = 0;
                TimerState::Running { ends_at: now + self.duration_ms }
            }
        };
    }

    pub fn pause(&mut self, now: i64) {
        if let TimerState::Running { ends_at } = self.state {
            self.state = TimerState::Paused { remaining_ms: (ends_at - now).max(0) };
        }
    }

    pub fn toggle(&mut self, now: i64) {
        if self.state.is_running() { self.pause(now) } else { self.start(now) }
    }

    pub fn reset(&mut self) {
        self.extra_ms = 0;
        self.state = TimerState::Idle;
    }

    /// Add (or with a negative value, remove) time. An idle timer changes its preset;
    /// a finished one starts counting down the extra time.
    pub fn add(&mut self, ms: i64, now: i64) {
        match self.state {
            TimerState::Idle => self.duration_ms = (self.duration_ms + ms).clamp(1_000, MAX_TIMER_MS),
            TimerState::Running { ends_at } => {
                let ends_at = (ends_at + ms).max(now + 1_000);
                self.extra_ms += ends_at - self.state.ends_at().unwrap_or(ends_at);
                self.state = TimerState::Running { ends_at };
            }
            TimerState::Paused { remaining_ms } => {
                let remaining = (remaining_ms + ms).max(1_000);
                self.extra_ms += remaining - remaining_ms;
                self.state = TimerState::Paused { remaining_ms: remaining };
            }
            TimerState::Done { .. } if ms > 0 => {
                self.extra_ms = ms - self.duration_ms;
                self.state = TimerState::Running { ends_at: now + ms };
            }
            TimerState::Done { .. } => {}
        }
    }

    /// The countdown reached zero at `ends_at`: either finish or loop.
    pub fn finish(&mut self, now: i64) {
        let Some(ends_at) = self.state.ends_at() else { return };
        if self.repeat {
            self.extra_ms = 0;
            let mut next = ends_at + self.duration_ms;
            // Catch up if tuiOS was closed through several cycles
            while next <= now {
                next += self.duration_ms.max(1_000);
            }
            self.state = TimerState::Running { ends_at: next };
        } else {
            self.state = TimerState::Done { at: ends_at };
        }
    }
}

pub const MAX_TIMER_MS: i64 = 100 * 3_600_000 - 1_000;

/// Quick-start presets shown in the new-timer dialog: (label, milliseconds).
pub const TIMER_PRESETS: [(&str, i64); 8] = [
    ("Soft-boiled egg", 6 * 60_000),
    ("Tea", 3 * 60_000),
    ("Coffee (French press)", 4 * 60_000),
    ("Power nap", 20 * 60_000),
    ("Pasta", 10 * 60_000),
    ("Plank", 60_000),
    ("Stretch break", 5 * 60_000),
    ("Pizza", 13 * 60_000),
];

// ---------------------------------------------------------------------------
// Focus (Pomodoro)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Focus,
    ShortBreak,
    LongBreak,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Focus => "Focus",
            Phase::ShortBreak => "Short break",
            Phase::LongBreak => "Long break",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayStat {
    /// YYYY-MM-DD (local date)
    pub date: String,
    pub sessions: u32,
    pub minutes: u32,
}

fn d25() -> u32 {
    25
}
fn d5() -> u32 {
    5
}
fn d15() -> u32 {
    15
}
fn d4() -> u32 {
    4
}

pub const HISTORY_DAYS: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    #[serde(default = "d25")]
    pub focus_min: u32,
    #[serde(default = "d5")]
    pub short_min: u32,
    #[serde(default = "d15")]
    pub long_min: u32,
    #[serde(default = "d4")]
    pub long_every: u32,
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default)]
    pub phase: Phase,
    #[serde(default)]
    pub state: TimerState,
    /// Focus sessions finished in the current cycle (resets after a long break).
    #[serde(default)]
    pub round: u32,
    /// What the user said they are working on.
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub history: Vec<DayStat>,
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            focus_min: 25,
            short_min: 5,
            long_min: 15,
            long_every: 4,
            auto_start: false,
            phase: Phase::Focus,
            state: TimerState::Idle,
            round: 0,
            task: String::new(),
            history: Vec::new(),
        }
    }
}

impl Focus {
    pub fn phase_ms(&self, phase: Phase) -> i64 {
        let min = match phase {
            Phase::Focus => self.focus_min,
            Phase::ShortBreak => self.short_min,
            Phase::LongBreak => self.long_min,
        };
        min.max(1) as i64 * 60_000
    }

    pub fn remaining(&self, now: i64) -> i64 {
        self.state.remaining(self.phase_ms(self.phase), now)
    }

    pub fn progress(&self, now: i64) -> f64 {
        match self.state {
            TimerState::Idle => 0.0,
            _ => (1.0 - self.remaining(now) as f64 / self.phase_ms(self.phase) as f64).clamp(0.0, 1.0),
        }
    }

    pub fn toggle(&mut self, now: i64) {
        self.state = match self.state {
            TimerState::Running { ends_at } => TimerState::Paused { remaining_ms: (ends_at - now).max(0) },
            TimerState::Paused { remaining_ms } => TimerState::Running { ends_at: now + remaining_ms },
            TimerState::Idle | TimerState::Done { .. } => TimerState::Running { ends_at: now + self.phase_ms(self.phase) },
        };
    }

    /// Back to the start of a fresh cycle (history is kept).
    pub fn reset(&mut self) {
        self.phase = Phase::Focus;
        self.state = TimerState::Idle;
        self.round = 0;
    }

    pub fn next_phase(&self) -> Phase {
        match self.phase {
            Phase::Focus if (self.round + 1) % self.long_every.max(1) == 0 => Phase::LongBreak,
            Phase::Focus => Phase::ShortBreak,
            _ => Phase::Focus,
        }
    }

    /// Move to the next phase. `completed` = the countdown ran out (vs. skipped),
    /// in which case a finished focus session is recorded for `today`.
    pub fn advance(&mut self, now: i64, completed: bool, today: &str) {
        let next = self.next_phase();
        match self.phase {
            Phase::Focus => {
                if completed {
                    self.record(today, self.focus_min);
                }
                self.round += 1;
            }
            Phase::LongBreak => self.round = 0,
            Phase::ShortBreak => {}
        }
        self.phase = next;
        self.state = if self.auto_start {
            TimerState::Running { ends_at: now + self.phase_ms(next) }
        } else {
            TimerState::Idle
        };
    }

    fn record(&mut self, today: &str, minutes: u32) {
        match self.history.iter_mut().find(|d| d.date == today) {
            Some(day) => {
                day.sessions += 1;
                day.minutes += minutes;
            }
            None => self.history.push(DayStat { date: today.to_string(), sessions: 1, minutes }),
        }
        self.history.sort_by(|a, b| a.date.cmp(&b.date));
        if self.history.len() > HISTORY_DAYS {
            let extra = self.history.len() - HISTORY_DAYS;
            self.history.drain(..extra);
        }
    }

    pub fn day(&self, date: &str) -> Option<&DayStat> {
        self.history.iter().find(|d| d.date == date)
    }

    /// Consecutive days (ending today, or yesterday if nothing yet today) with a session.
    pub fn streak(&self, today: chrono::NaiveDate) -> u32 {
        let has = |d: chrono::NaiveDate| self.day(&d.format("%Y-%m-%d").to_string()).is_some_and(|s| s.sessions > 0);
        let mut day = if has(today) { today } else { today - chrono::Duration::days(1) };
        let mut n = 0;
        while has(day) {
            n += 1;
            day -= chrono::Duration::days(1);
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopwatch_counts_pauses_and_laps() {
        let mut sw = Stopwatch::default();
        sw.toggle(1_000);
        assert_eq!(sw.elapsed(4_000), 3_000);
        sw.lap(4_000);
        sw.lap(9_000);
        sw.toggle(10_000);
        assert_eq!(sw.elapsed(99_000), 9_000, "paused stopwatch stays put");
        sw.toggle(100_000);
        sw.lap(101_000);
        assert_eq!(sw.lap_durations(), vec![3_000, 5_000, 2_000]);
        assert_eq!(sw.extremes(), Some((2, 1)));
        assert_eq!(sw.current_lap(102_000), 1_000);
        sw.reset();
        assert!(sw.is_pristine());
    }

    #[test]
    fn timer_lifecycle() {
        let mut t = Timer::new(1, "", 60_000);
        assert_eq!(t.remaining(0), 60_000);
        t.start(0);
        assert_eq!(t.remaining(15_000), 45_000);
        assert!((t.progress(15_000) - 0.25).abs() < 1e-9);
        t.pause(15_000);
        assert_eq!(t.remaining(500_000), 45_000);
        t.start(100_000);
        t.add(60_000, 100_000);
        assert_eq!(t.remaining(100_000), 105_000);
        assert_eq!(t.total(), 120_000);
        t.finish(205_000);
        assert_eq!(t.state, TimerState::Done { at: 205_000 });
        t.add(60_000, 210_000);
        assert_eq!(t.remaining(210_000), 60_000, "+1 min after it rang");
        t.reset();
        assert_eq!(t.remaining(0), 60_000);
    }

    #[test]
    fn repeating_timer_loops_and_catches_up() {
        let mut t = Timer::new(1, "Stretch", 10_000);
        t.repeat = true;
        t.start(0);
        t.finish(35_000);
        assert_eq!(t.state, TimerState::Running { ends_at: 40_000 });
    }

    #[test]
    fn timer_state_round_trips_through_json() {
        let mut t = Timer::new(7, "Tea", 180_000);
        t.start(1_000);
        let json = serde_json::to_string(&t).unwrap();
        assert!(json.contains("\"state\":\"running\""), "{json}");
        assert_eq!(serde_json::from_str::<Timer>(&json).unwrap(), t);
    }

    #[test]
    fn pomodoro_cycle_records_history() {
        let mut f = Focus { long_every: 2, ..Focus::default() };
        f.toggle(0);
        f.advance(1, true, "2026-01-01");
        assert_eq!(f.phase, Phase::ShortBreak);
        f.advance(2, true, "2026-01-01");
        assert_eq!(f.phase, Phase::Focus);
        f.advance(3, true, "2026-01-01");
        assert_eq!(f.phase, Phase::LongBreak, "every 2nd session earns a long break");
        f.advance(4, false, "2026-01-01");
        assert_eq!((f.phase, f.round), (Phase::Focus, 0));
        f.advance(5, false, "2026-01-02");
        let day = f.day("2026-01-01").unwrap();
        assert_eq!((day.sessions, day.minutes), (2, 50));
        assert!(f.day("2026-01-02").is_none(), "skipped sessions don't count");
        let today = chrono::NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
        assert_eq!(f.streak(today), 1);
    }
}
