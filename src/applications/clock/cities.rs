//! Clock — the built-in world city list and local time zone detection.

use chrono::{Offset, TimeZone, Utc};
use chrono_tz::Tz;
use std::sync::OnceLock;

#[derive(Debug, PartialEq)]
pub struct City {
    pub name: &'static str,
    pub country: &'static str,
    pub tz: &'static str,
    pub lat: f64,
    pub lon: f64,
}

impl City {
    pub fn zone(&self) -> Tz {
        self.tz.parse().unwrap_or(Tz::UTC)
    }

    /// Current UTC offset in seconds.
    pub fn offset_secs(&self, unix: i64) -> i32 {
        self.zone().offset_from_utc_datetime(&utc(unix).naive_utc()).fix().local_minus_utc()
    }

    pub fn abbreviation(&self, unix: i64) -> String {
        let abbr = utc(unix).with_timezone(&self.zone()).format("%Z").to_string();
        // tzdata uses numeric "abbreviations" like +0545 where no name exists
        if abbr.starts_with(['+', '-']) { String::new() } else { abbr }
    }
}

fn utc(unix: i64) -> chrono::DateTime<Utc> {
    chrono::DateTime::from_timestamp(unix, 0).unwrap_or_default()
}

macro_rules! cities {
    ($(($name:expr, $country:expr, $tz:expr, $lat:expr, $lon:expr)),+ $(,)?) => {
        &[$(City { name: $name, country: $country, tz: $tz, lat: $lat, lon: $lon }),+]
    };
}

/// West to east, roughly. Includes every unusual offset (half and quarter hours,
/// UTC−11 to UTC+14) so the world clock can show them all.
pub static CITIES: &[City] = cities![
    ("Pago Pago", "American Samoa", "Pacific/Pago_Pago", -14.28, -170.70),
    ("Honolulu", "USA", "Pacific/Honolulu", 21.31, -157.86),
    ("Papeete", "French Polynesia", "Pacific/Tahiti", -17.53, -149.57),
    ("Anchorage", "USA", "America/Anchorage", 61.22, -149.90),
    ("Vancouver", "Canada", "America/Vancouver", 49.28, -123.12),
    ("Seattle", "USA", "America/Los_Angeles", 47.61, -122.33),
    ("San Francisco", "USA", "America/Los_Angeles", 37.77, -122.42),
    ("Los Angeles", "USA", "America/Los_Angeles", 34.05, -118.24),
    ("Las Vegas", "USA", "America/Los_Angeles", 36.17, -115.14),
    ("Phoenix", "USA", "America/Phoenix", 33.45, -112.07),
    ("Calgary", "Canada", "America/Edmonton", 51.05, -114.07),
    ("Denver", "USA", "America/Denver", 39.74, -104.99),
    ("Mexico City", "Mexico", "America/Mexico_City", 19.43, -99.13),
    ("Dallas", "USA", "America/Chicago", 32.78, -96.80),
    ("Houston", "USA", "America/Chicago", 29.76, -95.37),
    ("Winnipeg", "Canada", "America/Winnipeg", 49.90, -97.14),
    ("Chicago", "USA", "America/Chicago", 41.88, -87.63),
    ("Detroit", "USA", "America/Detroit", 42.33, -83.05),
    ("Atlanta", "USA", "America/New_York", 33.75, -84.39),
    ("Havana", "Cuba", "America/Havana", 23.11, -82.37),
    ("Miami", "USA", "America/New_York", 25.76, -80.19),
    ("Toronto", "Canada", "America/Toronto", 43.65, -79.38),
    ("Panama City", "Panama", "America/Panama", 8.98, -79.52),
    ("Washington DC", "USA", "America/New_York", 38.91, -77.04),
    ("Lima", "Peru", "America/Lima", -12.05, -77.04),
    ("New York", "USA", "America/New_York", 40.71, -74.01),
    ("Bogotá", "Colombia", "America/Bogota", 4.71, -74.07),
    ("Montreal", "Canada", "America/Toronto", 45.50, -73.57),
    ("Boston", "USA", "America/New_York", 42.36, -71.06),
    ("Santiago", "Chile", "America/Santiago", -33.45, -70.67),
    ("Caracas", "Venezuela", "America/Caracas", 10.48, -66.90),
    ("San Juan", "Puerto Rico", "America/Puerto_Rico", 18.47, -66.11),
    ("Halifax", "Canada", "America/Halifax", 44.65, -63.58),
    ("Buenos Aires", "Argentina", "America/Argentina/Buenos_Aires", -34.60, -58.38),
    ("Montevideo", "Uruguay", "America/Montevideo", -34.90, -56.16),
    ("St. John's", "Canada", "America/St_Johns", 47.56, -52.71),
    ("Nuuk", "Greenland", "America/Nuuk", 64.18, -51.69),
    ("São Paulo", "Brazil", "America/Sao_Paulo", -23.55, -46.63),
    ("Rio de Janeiro", "Brazil", "America/Sao_Paulo", -22.91, -43.17),
    ("Ponta Delgada", "Azores, Portugal", "Atlantic/Azores", 37.74, -25.67),
    ("Praia", "Cape Verde", "Atlantic/Cape_Verde", 14.93, -23.51),
    ("Reykjavík", "Iceland", "Atlantic/Reykjavik", 64.15, -21.94),
    ("Dakar", "Senegal", "Africa/Dakar", 14.72, -17.47),
    ("Lisbon", "Portugal", "Europe/Lisbon", 38.72, -9.14),
    ("Casablanca", "Morocco", "Africa/Casablanca", 33.57, -7.59),
    ("Dublin", "Ireland", "Europe/Dublin", 53.35, -6.26),
    ("Madrid", "Spain", "Europe/Madrid", 40.42, -3.70),
    ("Edinburgh", "UK", "Europe/London", 55.95, -3.19),
    ("London", "UK", "Europe/London", 51.51, -0.13),
    ("UTC", "Coordinated Universal Time", "UTC", 51.48, 0.0),
    ("Accra", "Ghana", "Africa/Accra", 5.60, -0.19),
    ("Barcelona", "Spain", "Europe/Madrid", 41.39, 2.17),
    ("Paris", "France", "Europe/Paris", 48.86, 2.35),
    ("Lagos", "Nigeria", "Africa/Lagos", 6.52, 3.38),
    ("Brussels", "Belgium", "Europe/Brussels", 50.85, 4.35),
    ("Amsterdam", "Netherlands", "Europe/Amsterdam", 52.37, 4.90),
    ("Zurich", "Switzerland", "Europe/Zurich", 47.38, 8.54),
    ("Milan", "Italy", "Europe/Rome", 45.46, 9.19),
    ("Oslo", "Norway", "Europe/Oslo", 59.91, 10.75),
    ("Munich", "Germany", "Europe/Berlin", 48.14, 11.58),
    ("Rome", "Italy", "Europe/Rome", 41.90, 12.50),
    ("Copenhagen", "Denmark", "Europe/Copenhagen", 55.68, 12.57),
    ("Berlin", "Germany", "Europe/Berlin", 52.52, 13.40),
    ("Prague", "Czechia", "Europe/Prague", 50.08, 14.44),
    ("Kinshasa", "DR Congo", "Africa/Kinshasa", -4.44, 15.27),
    ("Vienna", "Austria", "Europe/Vienna", 48.21, 16.37),
    ("Stockholm", "Sweden", "Europe/Stockholm", 59.33, 18.07),
    ("Cape Town", "South Africa", "Africa/Johannesburg", -33.92, 18.42),
    ("Budapest", "Hungary", "Europe/Budapest", 47.50, 19.04),
    ("Warsaw", "Poland", "Europe/Warsaw", 52.23, 21.01),
    ("Athens", "Greece", "Europe/Athens", 37.98, 23.73),
    ("Helsinki", "Finland", "Europe/Helsinki", 60.17, 24.94),
    ("Bucharest", "Romania", "Europe/Bucharest", 44.43, 26.10),
    ("Johannesburg", "South Africa", "Africa/Johannesburg", -26.20, 28.05),
    ("Istanbul", "Türkiye", "Europe/Istanbul", 41.01, 28.98),
    ("Kyiv", "Ukraine", "Europe/Kyiv", 50.45, 30.52),
    ("Cairo", "Egypt", "Africa/Cairo", 30.04, 31.24),
    ("Jerusalem", "Israel", "Asia/Jerusalem", 31.77, 35.22),
    ("Beirut", "Lebanon", "Asia/Beirut", 33.89, 35.50),
    ("Nairobi", "Kenya", "Africa/Nairobi", -1.29, 36.82),
    ("Moscow", "Russia", "Europe/Moscow", 55.76, 37.62),
    ("Addis Ababa", "Ethiopia", "Africa/Addis_Ababa", 9.03, 38.74),
    ("Riyadh", "Saudi Arabia", "Asia/Riyadh", 24.71, 46.68),
    ("Tehran", "Iran", "Asia/Tehran", 35.69, 51.39),
    ("Doha", "Qatar", "Asia/Qatar", 25.29, 51.53),
    ("Dubai", "UAE", "Asia/Dubai", 25.20, 55.27),
    ("Karachi", "Pakistan", "Asia/Karachi", 24.86, 67.01),
    ("Kabul", "Afghanistan", "Asia/Kabul", 34.56, 69.21),
    ("Tashkent", "Uzbekistan", "Asia/Tashkent", 41.30, 69.24),
    ("Mumbai", "India", "Asia/Kolkata", 19.08, 72.88),
    ("Almaty", "Kazakhstan", "Asia/Almaty", 43.24, 76.89),
    ("New Delhi", "India", "Asia/Kolkata", 28.61, 77.21),
    ("Bengaluru", "India", "Asia/Kolkata", 12.97, 77.59),
    ("Novosibirsk", "Russia", "Asia/Novosibirsk", 55.01, 82.93),
    ("Kathmandu", "Nepal", "Asia/Kathmandu", 27.72, 85.32),
    ("Dhaka", "Bangladesh", "Asia/Dhaka", 23.81, 90.41),
    ("Yangon", "Myanmar", "Asia/Yangon", 16.87, 96.20),
    ("Bangkok", "Thailand", "Asia/Bangkok", 13.76, 100.50),
    ("Kuala Lumpur", "Malaysia", "Asia/Kuala_Lumpur", 3.139, 101.69),
    ("Singapore", "Singapore", "Asia/Singapore", 1.35, 103.82),
    ("Ho Chi Minh City", "Vietnam", "Asia/Ho_Chi_Minh", 10.82, 106.63),
    ("Jakarta", "Indonesia", "Asia/Jakarta", -6.21, 106.85),
    ("Ulaanbaatar", "Mongolia", "Asia/Ulaanbaatar", 47.89, 106.91),
    ("Hong Kong", "China", "Asia/Hong_Kong", 22.32, 114.17),
    ("Perth", "Australia", "Australia/Perth", -31.95, 115.86),
    ("Beijing", "China", "Asia/Shanghai", 39.90, 116.41),
    ("Manila", "Philippines", "Asia/Manila", 14.60, 120.98),
    ("Shanghai", "China", "Asia/Shanghai", 31.23, 121.47),
    ("Taipei", "Taiwan", "Asia/Taipei", 25.03, 121.57),
    ("Seoul", "South Korea", "Asia/Seoul", 37.57, 126.98),
    ("Darwin", "Australia", "Australia/Darwin", -12.46, 130.84),
    ("Vladivostok", "Russia", "Asia/Vladivostok", 43.12, 131.89),
    ("Osaka", "Japan", "Asia/Tokyo", 34.69, 135.50),
    ("Adelaide", "Australia", "Australia/Adelaide", -34.93, 138.60),
    ("Tokyo", "Japan", "Asia/Tokyo", 35.68, 139.69),
    ("Guam", "USA", "Pacific/Guam", 13.44, 144.79),
    ("Melbourne", "Australia", "Australia/Melbourne", -37.81, 144.96),
    ("Hobart", "Australia", "Australia/Hobart", -42.88, 147.33),
    ("Sydney", "Australia", "Australia/Sydney", -33.87, 151.21),
    ("Brisbane", "Australia", "Australia/Brisbane", -27.47, 153.03),
    ("Nouméa", "New Caledonia", "Pacific/Noumea", -22.28, 166.46),
    ("McMurdo Station", "Antarctica", "Antarctica/McMurdo", -77.85, 166.67),
    ("Auckland", "New Zealand", "Pacific/Auckland", -36.85, 174.76),
    ("Suva", "Fiji", "Pacific/Fiji", -18.14, 178.44),
    ("Chatham Islands", "New Zealand", "Pacific/Chatham", -43.95, -176.56),
    ("Nukuʻalofa", "Tonga", "Pacific/Tongatapu", -21.14, -175.20),
    ("Kiritimati", "Kiribati", "Pacific/Kiritimati", 1.87, -157.43),
];

pub fn find(name: &str) -> Option<&'static City> {
    CITIES.iter().find(|c| c.name.eq_ignore_ascii_case(name))
}

/// Lowercase and strip the accents used in the city list, so "sao" finds "São Paulo".
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            'ʻ' | '\'' => '\'',
            c => c,
        })
        .collect()
}

/// Cities whose name, country or time zone contains `query`; name-prefix matches first.
pub fn search(query: &str) -> Vec<&'static City> {
    let q = fold(query.trim());
    if q.is_empty() {
        let mut all: Vec<_> = CITIES.iter().collect();
        all.sort_by_key(|c| fold(c.name));
        return all;
    }
    let mut hits: Vec<(u8, &'static City)> = CITIES
        .iter()
        .filter_map(|c| {
            let name = fold(c.name);
            let rank = if name.starts_with(&q) {
                0
            } else if name.contains(&q) {
                1
            } else if fold(c.country).contains(&q) || fold(c.tz).replace('_', " ").contains(&q) || fold(c.tz).contains(&q) {
                2
            } else {
                return None;
            };
            Some((rank, c))
        })
        .collect();
    hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| fold(a.1.name).cmp(&fold(b.1.name))));
    hits.into_iter().map(|(_, c)| c).collect()
}

/// The system's IANA time zone name, if it can be determined.
pub fn local_tz_name() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(detect_local_tz).as_deref()
}

fn detect_local_tz() -> Option<String> {
    let valid = |s: &str| s.parse::<Tz>().is_ok().then(|| s.to_string());
    if let Ok(tz) = std::env::var("TZ") {
        if let Some(v) = valid(tz.trim_start_matches(':')) {
            return Some(v);
        }
    }
    if let Ok(target) = std::fs::read_link("/etc/localtime") {
        let target = target.to_string_lossy().to_string();
        if let Some((_, name)) = target.split_once("zoneinfo/") {
            if let Some(v) = valid(name) {
                return Some(v);
            }
        }
    }
    std::fs::read_to_string("/etc/timezone").ok().and_then(|s| valid(s.trim()))
}

/// The best city to represent the user's own time zone: same zone if listed,
/// otherwise the first city that currently shares the local UTC offset.
pub fn local_city() -> &'static City {
    static CITY: OnceLock<usize> = OnceLock::new();
    let idx = *CITY.get_or_init(|| {
        if let Some(name) = local_tz_name() {
            if let Some(i) = CITIES.iter().position(|c| c.tz == name) {
                return i;
            }
        }
        let now = Utc::now().timestamp();
        let local = chrono::Local::now().offset().local_minus_utc();
        CITIES
            .iter()
            .position(|c| c.offset_secs(now) == local)
            .or_else(|| CITIES.iter().position(|c| c.name == "UTC"))
            .unwrap_or(0)
    });
    &CITIES[idx]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_city_has_a_valid_zone_and_unique_name() {
        for c in CITIES {
            assert!(c.tz.parse::<Tz>().is_ok(), "{} has unknown zone {}", c.name, c.tz);
            assert!((-90.0..=90.0).contains(&c.lat) && (-180.0..=180.0).contains(&c.lon), "{}", c.name);
            assert_eq!(CITIES.iter().filter(|o| o.name == c.name).count(), 1, "duplicate {}", c.name);
        }
        for name in super::super::model::default_cities() {
            assert!(find(&name).is_some(), "default city {name} missing");
        }
    }

    #[test]
    fn search_folds_accents_and_ranks_prefixes_first() {
        assert_eq!(search("sao")[0].name, "São Paulo");
        assert_eq!(search("PAR")[0].name, "Paris");
        assert!(search("japan").iter().any(|c| c.name == "Osaka"));
        assert!(search("kolkata").iter().any(|c| c.name == "Mumbai"), "time zone names match too");
        assert_eq!(search("").len(), CITIES.len());
    }

    #[test]
    fn odd_offsets_are_represented() {
        let jan = 1_767_225_600; // 2026-01-01 00:00 UTC
        let kathmandu = find("Kathmandu").unwrap();
        assert_eq!(kathmandu.offset_secs(jan), 5 * 3600 + 45 * 60);
        assert_eq!(find("Kiritimati").unwrap().offset_secs(jan), 14 * 3600);
        assert_eq!(find("London").unwrap().abbreviation(jan), "GMT");
        assert_eq!(kathmandu.abbreviation(jan), "", "numeric abbreviations are hidden");
    }
}
