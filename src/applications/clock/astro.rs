//! Clock — a little astronomy: sunrise/sunset, the sun's position (for the
//! day/night world map), moon phases and the next equinox/solstice.
//!
//! Low-precision formulas (accurate to a minute or two) — plenty for a clock.

use chrono::NaiveDate;
use std::f64::consts::PI;

const J2000: f64 = 2_451_545.0;
const UNIX_EPOCH_JD: f64 = 2_440_587.5;
pub const SYNODIC_MONTH: f64 = 29.530_588_853;

fn rad(d: f64) -> f64 {
    d * PI / 180.0
}

fn deg(r: f64) -> f64 {
    r * 180.0 / PI
}

pub fn julian_day(unix_secs: f64) -> f64 {
    unix_secs / 86_400.0 + UNIX_EPOCH_JD
}

fn jd_to_unix(jd: f64) -> i64 {
    ((jd - UNIX_EPOCH_JD) * 86_400.0).round() as i64
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DayKind {
    Normal,
    /// The sun never sets (or never drops below the altitude asked about).
    AlwaysUp,
    /// The sun never rises.
    AlwaysDown,
}

#[derive(Debug, Clone, Copy)]
pub struct SunEvent {
    pub kind: DayKind,
    /// Unix seconds; None unless `kind` is Normal.
    pub rise: Option<i64>,
    pub set: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
pub struct SunDay {
    /// Solar noon, unix seconds.
    pub noon: i64,
    /// Sunrise / sunset (upper limb, with refraction: −0.833°).
    pub sun: SunEvent,
    /// Civil dawn / dusk (−6°).
    pub civil: SunEvent,
    /// Golden hour ends in the morning / starts in the evening (+6°).
    pub golden: SunEvent,
}

impl SunDay {
    pub fn day_length_secs(&self) -> i64 {
        match self.sun.kind {
            DayKind::AlwaysUp => 86_400,
            DayKind::AlwaysDown => 0,
            DayKind::Normal => self.sun.set.unwrap_or(0) - self.sun.rise.unwrap_or(0),
        }
    }
}

/// Sun times for the local calendar `date` at a place (`lon` east-positive).
pub fn sun_day(date: NaiveDate, lat: f64, lon: f64) -> SunDay {
    let epoch = NaiveDate::from_ymd_opt(2000, 1, 1).unwrap_or_default();
    let n = (date - epoch).num_days() as f64;
    let j_star = n - lon / 360.0;
    let m = (357.5291 + 0.985_600_28 * j_star).rem_euclid(360.0);
    let c = 1.9148 * rad(m).sin() + 0.02 * rad(2.0 * m).sin() + 0.0003 * rad(3.0 * m).sin();
    let lambda = (m + c + 180.0 + 102.9372).rem_euclid(360.0);
    let transit = J2000 + j_star + 0.0053 * rad(m).sin() - 0.0069 * rad(2.0 * lambda).sin();
    let sin_dec = rad(lambda).sin() * rad(23.4397).sin();
    let cos_dec = sin_dec.asin().cos();
    let event = |altitude: f64| {
        let cos_w = (rad(altitude).sin() - rad(lat).sin() * sin_dec) / (rad(lat).cos() * cos_dec);
        if cos_w > 1.0 {
            SunEvent { kind: DayKind::AlwaysDown, rise: None, set: None }
        } else if cos_w < -1.0 {
            SunEvent { kind: DayKind::AlwaysUp, rise: None, set: None }
        } else {
            let w = deg(cos_w.acos()) / 360.0;
            SunEvent { kind: DayKind::Normal, rise: Some(jd_to_unix(transit - w)), set: Some(jd_to_unix(transit + w)) }
        }
    };
    SunDay { noon: jd_to_unix(transit), sun: event(-0.833), civil: event(-6.0), golden: event(6.0) }
}

/// Where the sun is directly overhead: (latitude, longitude) in degrees.
pub fn subsolar_point(unix_secs: f64) -> (f64, f64) {
    let d = julian_day(unix_secs) - J2000;
    let g = rad((357.529 + 0.985_600_28 * d).rem_euclid(360.0));
    let q = (280.459 + 0.985_647_36 * d).rem_euclid(360.0);
    let l = rad(q + 1.915 * g.sin() + 0.020 * (2.0 * g).sin());
    let e = rad(23.439 - 0.000_000_36 * d);
    let ra = deg((e.cos() * l.sin()).atan2(l.cos())).rem_euclid(360.0);
    let dec = deg((e.sin() * l.sin()).asin());
    let mut eqt_hours = (q - ra) / 15.0;
    if eqt_hours > 12.0 {
        eqt_hours -= 24.0;
    } else if eqt_hours < -12.0 {
        eqt_hours += 24.0;
    }
    let utc_hours = unix_secs.rem_euclid(86_400.0) / 3_600.0;
    let lon = (-15.0 * (utc_hours - 12.0 + eqt_hours) + 180.0).rem_euclid(360.0) - 180.0;
    (dec, lon)
}

/// The sun's ecliptic longitude in degrees (0 = March equinox, 90 = June solstice…).
fn ecliptic_longitude(unix_secs: f64) -> f64 {
    let d = julian_day(unix_secs) - J2000;
    let g = rad((357.529 + 0.985_600_28 * d).rem_euclid(360.0));
    let q = 280.459 + 0.985_647_36 * d;
    (q + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).rem_euclid(360.0)
}

/// Height of the sun above the horizon at a place, in degrees.
pub fn sun_elevation(sub: (f64, f64), lat: f64, lon: f64) -> f64 {
    let (dec, sub_lon) = sub;
    let h = rad(lon - sub_lon);
    deg((rad(lat).sin() * rad(dec).sin() + rad(lat).cos() * rad(dec).cos() * h.cos()).asin())
}

/// The next equinox or solstice after `unix_secs`: (name, unix seconds, which season it starts).
pub fn next_season(unix_secs: i64, southern: bool) -> (&'static str, i64, &'static str) {
    let lon0 = ecliptic_longitude(unix_secs as f64);
    let target = ((lon0 / 90.0).floor() + 1.0) * 90.0;
    let crossed = |t: f64| {
        let l = ecliptic_longitude(t);
        // unwrap through 360 so the comparison is monotonic
        let l = if l < lon0 - 1.0 { l + 360.0 } else { l };
        l >= target
    };
    let (mut lo, mut hi) = (unix_secs as f64, unix_secs as f64);
    while !crossed(hi) {
        lo = hi;
        hi += 6.0 * 3_600.0;
    }
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if crossed(mid) { hi = mid } else { lo = mid }
    }
    let idx = ((target / 90.0) as usize) % 4;
    let names = ["March equinox", "June solstice", "September equinox", "December solstice"];
    let north = ["Spring", "Summer", "Autumn", "Winter"];
    let season = if southern { north[(idx + 2) % 4] } else { north[idx] };
    (names[idx], hi.round() as i64, season)
}

#[derive(Debug, Clone, Copy)]
pub struct MoonPhase {
    /// 0 = new, 0.25 = first quarter, 0.5 = full, 0.75 = last quarter.
    pub phase: f64,
    /// Fraction of the disc lit, 0–1.
    pub illumination: f64,
    pub age_days: f64,
}

impl MoonPhase {
    pub fn name(&self) -> &'static str {
        match self.phase {
            p if !(0.0339..0.9661).contains(&p) => "New moon",
            p if p < 0.216 => "Waxing crescent",
            p if p < 0.284 => "First quarter",
            p if p < 0.466 => "Waxing gibbous",
            p if p < 0.534 => "Full moon",
            p if p < 0.716 => "Waning gibbous",
            p if p < 0.784 => "Last quarter",
            _ => "Waning crescent",
        }
    }

    pub fn days_to_full(&self) -> f64 {
        (0.5 - self.phase).rem_euclid(1.0) * SYNODIC_MONTH
    }

    pub fn days_to_new(&self) -> f64 {
        (1.0 - self.phase).rem_euclid(1.0) * SYNODIC_MONTH
    }
}

pub fn moon_phase(unix_secs: f64) -> MoonPhase {
    let phase = ((julian_day(unix_secs) - 2_451_550.26) / SYNODIC_MONTH).rem_euclid(1.0);
    MoonPhase { phase, illumination: (1.0 - (2.0 * PI * phase).cos()) / 2.0, age_days: phase * SYNODIC_MONTH }
}

/// Swatch Internet Time: the day in 1000 ".beats", on Biel Mean Time (UTC+1).
pub fn swatch_beats(unix_secs: f64) -> f64 {
    ((unix_secs + 3_600.0).rem_euclid(86_400.0)) / 86.4
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn unix(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        chrono::Utc.with_ymd_and_hms(y, m, d, h, min, 0).unwrap().timestamp()
    }

    #[test]
    fn london_midsummer_sunrise_and_sunset() {
        let day = sun_day(NaiveDate::from_ymd_opt(2024, 6, 20).unwrap(), 51.5074, -0.1278);
        let rise = day.sun.rise.unwrap();
        let set = day.sun.set.unwrap();
        assert!((rise - unix(2024, 6, 20, 3, 43)).abs() < 300, "sunrise off by {}s", rise - unix(2024, 6, 20, 3, 43));
        assert!((set - unix(2024, 6, 20, 20, 21)).abs() < 300, "sunset off by {}s", set - unix(2024, 6, 20, 20, 21));
        assert!(day.civil.rise.unwrap() < rise && day.golden.rise.unwrap() > rise);
    }

    #[test]
    fn polar_day_and_night() {
        let tromso = (69.65, 18.96);
        let june = sun_day(NaiveDate::from_ymd_opt(2026, 6, 21).unwrap(), tromso.0, tromso.1);
        assert_eq!(june.sun.kind, DayKind::AlwaysUp);
        assert_eq!(june.day_length_secs(), 86_400);
        let dec = sun_day(NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(), tromso.0, tromso.1);
        assert_eq!(dec.sun.kind, DayKind::AlwaysDown);
    }

    #[test]
    fn subsolar_point_tracks_noon_and_the_seasons() {
        let (lat, lon) = subsolar_point(unix(2024, 6, 20, 12, 0) as f64);
        assert!((lat - 23.44).abs() < 0.2, "lat {lat}");
        assert!(lon.abs() < 1.0, "lon {lon}");
        let (_, lon) = subsolar_point(unix(2024, 6, 20, 18, 0) as f64);
        assert!((lon + 90.0).abs() < 1.0, "six hours later the sun is over 90°W, got {lon}");
        assert!(sun_elevation(subsolar_point(unix(2024, 6, 20, 12, 0) as f64), 51.5, 0.0) > 60.0);
    }

    #[test]
    fn moon_phases() {
        let full = moon_phase(unix(2024, 1, 25, 17, 54) as f64);
        assert_eq!(full.name(), "Full moon");
        assert!(full.illumination > 0.97);
        let new = moon_phase(unix(2024, 2, 9, 22, 59) as f64);
        assert_eq!(new.name(), "New moon");
    }

    #[test]
    fn next_season_finds_the_solstice() {
        let (name, at, season) = next_season(unix(2026, 6, 1, 0, 0), false);
        assert_eq!((name, season), ("June solstice", "Summer"));
        assert!((at - unix(2026, 6, 21, 8, 24)).abs() < 3 * 3600, "off by {}s", at - unix(2026, 6, 21, 8, 24));
        assert_eq!(next_season(unix(2026, 6, 1, 0, 0), true).2, "Winter");
    }

    #[test]
    fn swatch_beats_midnight_bmt() {
        assert!((swatch_beats(unix(2026, 1, 1, 23, 0) as f64) - 0.0).abs() < 1e-6);
        assert!((swatch_beats(unix(2026, 1, 1, 11, 0) as f64) - 500.0).abs() < 1e-6);
    }
}
