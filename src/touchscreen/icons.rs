//! Pixel-art icons for the Touchscreen page.
//!
//! Icons are 12×8 pixels drawn with half blocks, so they take 12×4 cells at normal size.
//! Built-in apps, pages and categories have art of their own; anything else gets its
//! initials on a coloured badge.

use chrono::{Local, Timelike};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
};

use crate::task_manager::graphs::heat;

pub const W: usize = 12;
pub const H: usize = 8;
/// Rows of cells an icon takes at normal size.
pub const ROWS: u16 = (H / 2) as u16;

pub type Pixels = [[Option<Color>; W]; H];
type Art = [&'static str; H];

/// 256-colour codes, which every terminal tuiOS runs in can show.
fn colour(c: char) -> Option<Color> {
    Some(Color::Indexed(match c {
        'w' => 255,
        'g' => 250,
        'd' => 242,
        'k' => 236,
        'r' => 203,
        'R' => 124,
        'o' => 208,
        'y' => 221,
        'Y' => 178,
        'l' => 114,
        'G' => 71,
        'c' => 80,
        'C' => 31,
        'b' => 75,
        'B' => 26,
        'p' => 141,
        'P' => 97,
        'm' => 211,
        'n' => 137,
        't' => 223,
        _ => return None,
    }))
}

fn parse(art: &Art) -> Pixels {
    let mut out = [[None; W]; H];
    for (row, line) in out.iter_mut().zip(art) {
        for (px, c) in row.iter_mut().zip(line.chars()) {
            *px = colour(c);
        }
    }
    out
}

// ── Art ──────────────────────────────────────────────────────────────────────

const NOTES: Art = [
    "..r.r.r.r...",
    ".yyyyyyyyy..",
    ".yddddddyy..",
    ".yyyyyyyyy..",
    ".yddddyyyy..",
    ".yyyyyyyyy..",
    ".ydddddyYY..",
    ".yyyyyyYY...",
];
const FILES: Art = [
    "............",
    ".YYYYY......",
    ".YYYYYYYYYY.",
    ".YwwwwwwwwY.",
    ".yyyyyyyyyy.",
    ".yyyyyyyyyy.",
    ".yyyyyyyyyy.",
    "............",
];
const EDITOR: Art = [
    ".wwwwwww....",
    ".wbbbbww.rr.",
    ".wwwwwwwyyr.",
    ".wbbbwwyyy..",
    ".wwwwwyyyw..",
    ".wbbbkyyww..",
    ".wwwwwwwww..",
    ".wwwwwwwww..",
];
const CHARACTERS: Art = [
    "..mm....cc..",
    ".m..m..c..c.",
    ".mmmm..c..c.",
    ".m..m..cc.cc",
    "............",
    ".y.y...l....",
    "..y...lll.o.",
    ".y.y...l..o.",
];
const CLOCK_FACE: Art = [
    "...cccccc...",
    "..ckkkkkkc..",
    "..ckkkkkkc..",
    "..ckkkkkkc..",
    "..ckkkkkkc..",
    "..ckkkkkkc..",
    "..ckkkkkkc..",
    "...cccccc...",
];
const STORE: Art = [
    "....gggg....",
    "...g....g...",
    "..bbbbbbbb..",
    "..bwbbbbwb..",
    "..bbwwwwbb..",
    "..bbbbbbbb..",
    "..BBBBBBBB..",
    "............",
];
const MONITOR: Art = [
    ".gggggggggg.",
    ".gkkkkkkkkg.",
    ".gkkkkkkkkg.",
    ".gkkkkkkkkg.",
    ".gkkkkkkkkg.",
    ".gkkkkkkkkg.",
    ".gggggggggg.",
    "....dddd....",
];
const GEAR: Art = [
    ".....gg.....",
    "..gg.gg.gg..",
    "..gggggggg..",
    "...gg..gg...",
    ".ggg....ggg.",
    "...gg..gg...",
    "..gggggggg..",
    "..gg.gg.gg..",
];
const LOGS: Art = [
    ".wwwwwwwwww.",
    ".wckddddkkw.",
    ".wwwwwwwwww.",
    ".wykdddkkkw.",
    ".wwwwwwwwww.",
    ".wrkddddddw.",
    ".wwwwwwwwww.",
    "............",
];
const RESTART: Art = [
    "....oooo..o.",
    "...oo..oooo.",
    "..oo....ooo.",
    "..o....oooo.",
    "..o.........",
    "..oo....oo..",
    "...oo..oo...",
    "....oooo....",
];
const POWER: Art = [
    ".....rr.....",
    "...r.rr.r...",
    "..rr.rr.rr..",
    ".rr..rr..rr.",
    ".rr......rr.",
    ".rr......rr.",
    "..rrr..rrr..",
    "....rrrr....",
];
const BRANCH: Art = [
    "..oo....oo..",
    "..oo....oo..",
    "..o......o..",
    "..o.....oo..",
    "..oooooo....",
    "..o.........",
    "..oo........",
    "..oo........",
];
const DASH_CLOCK: Art = [
    ".CCCCCCCCCC.",
    ".CwCkwwCwwC.",
    ".CwCCkwCwkC.",
    ".CwCwwwCwwC.",
    ".CwCwkkCkwC.",
    ".CwCwwwCwwC.",
    ".CCCCCCCCCC.",
    "............",
];
const DASH_STATS: Art = [
    ".PPPPPPPPPP.",
    ".PkkkkkklkP.",
    ".PkkklkllkP.",
    ".PklkllllkP.",
    ".PllllllllP.",
    ".PyyyyyykkP.",
    ".PPPPPPPPPP.",
    "............",
];
const ALL_APPS: Art = [
    ".rrr.yyy.lll",
    ".rrr.yyy.lll",
    "............",
    ".ccc.bbb.ppp",
    ".ccc.bbb.ppp",
    "............",
    ".ooo.mmm.www",
    ".ooo.mmm.www",
];
const STAR: Art = [
    ".....yy.....",
    ".....yy.....",
    ".yyyyyyyyyy.",
    "..yyyyyyyy..",
    "...yyyyyy...",
    "..yyyyyyyy..",
    "..yyy..yyy..",
    "..y......y..",
];
const RUNNING: Art = [
    "..ll........",
    "..llll......",
    "..llllll....",
    "..llllllll..",
    "..llllllll..",
    "..llllll....",
    "..llll......",
    "..ll........",
];
const TUIOS: Art = [
    ".cccccccccc.",
    ".ckkkkkkkkc.",
    ".ckwkkkkkkc.",
    ".ckkwkkkkkc.",
    ".ckwkkwwwkc.",
    ".ckkkkkkkkc.",
    ".cccccccccc.",
    "...cc..cc...",
];
const CODE: Art = [
    "............",
    "...b..o.b...",
    "..b..oo..b..",
    ".b...o....b.",
    ".b...o....b.",
    "..b.oo...b..",
    "...bo...b...",
    "............",
];
const NETWORK: Art = [
    "...cccccc...",
    ".cc......cc.",
    "...bbbbbb...",
    "..b......b..",
    "....llll....",
    "............",
    ".....ww.....",
    ".....ww.....",
];
const ROBOT: Art = [
    ".....m......",
    "..gggggggg..",
    "..gccggccg..",
    ".mgccggccgm.",
    "..gggggggg..",
    "..gkwkwkwg..",
    "..gggggggg..",
    "...dd..dd...",
];
const SERVER: Art = [
    ".gggggggggg.",
    ".glkddddddg.",
    ".gggggggggg.",
    ".glkddddddg.",
    ".gggggggggg.",
    ".gokddddddg.",
    ".gggggggggg.",
    "............",
];
const MUSIC: Art = [
    "....mmmmmm..",
    "....mmmmmm..",
    "....m....m..",
    "....m....m..",
    "....m....m..",
    "..mmm..mmm..",
    "..mmm..mmm..",
    "............",
];
const CHECKLIST: Art = [
    "..........l.",
    ".l......ll..",
    "..l.llll....",
    "............",
    "..........l.",
    ".l......ll..",
    "..l.llll....",
    "............",
];
const DOCUMENTS: Art = [
    "...tttttt...",
    "...tnnnnt...",
    ".wwwwwwtt...",
    ".wddddwnt...",
    ".wwwwwwtt...",
    ".wdddwwtt...",
    ".wwwwww.....",
    "............",
];
const INVADER: Art = [
    "...l....l...",
    "....l..l....",
    "...llllll...",
    "..ll.ll.ll..",
    ".llllllllll.",
    ".l.llllll.l.",
    ".l.l....l.l.",
    "....ll.ll...",
];
const PROMPT: Art = [
    ".dddddddddd.",
    ".dkkkkkkkkd.",
    ".dklkkkkkkd.",
    ".dkklkkkkkd.",
    ".dklkkkkkkd.",
    ".dkkklllkkd.",
    ".dddddddddd.",
    "............",
];
const BOOK: Art = [
    "............",
    ".wwww..wwww.",
    ".wggwwwwggw.",
    ".wwwwggwwww.",
    ".wggwggwggw.",
    ".wwwwggwwww.",
    ".nnnnnnnnnn.",
    "............",
];
const CHIP: Art = [
    "...g.gg.g...",
    "..GGGGGGGG..",
    ".gGkkkkkkGg.",
    "..GkyykkkG..",
    "..GkkkkkkG..",
    ".gGkkkkkkGg.",
    "..GGGGGGGG..",
    "...g.gg.g...",
];
const FLASK: Art = [
    "....wwww....",
    ".....ww.....",
    ".....ww.....",
    "....w..w....",
    "...wppppw...",
    "..wpppmppw..",
    "..wpmppppw..",
    "...wwwwww...",
];
const LOCK: Art = [
    "....gggg....",
    "...g....g...",
    "...g....g...",
    "..yyyyyyyy..",
    "..yyykkyyy..",
    "..yyykkyyy..",
    "..yyyyyyyy..",
    "............",
];
const PARCEL: Art = [
    "............",
    ".nnnnttnnnn.",
    ".nnnnttnnnn.",
    ".tttttttttt.",
    ".nnnnttnnnn.",
    ".nnnnttnnnn.",
    ".nnnnttnnnn.",
    "............",
];
const MOON: Art = [
    "...yyy...b..",
    "..yyy...bb..",
    ".yyy....bbb.",
    ".yyy........",
    ".yyyy....y..",
    "..yyyyyyyy..",
    "...yyyyyy...",
    "............",
];

// ── Lookup ───────────────────────────────────────────────────────────────────

/// The icon for a tile, from its action ("app:Notes", "page:settings", …).
pub fn for_action(action: &str, label: &str) -> Pixels {
    let art = match action {
        "app:Clock" => return clock(),
        "page:taskmanager" => return monitor(),
        "app:Notes" => &NOTES,
        "app:FileExplorer" => &FILES,
        "app:TextEditor" => &EDITOR,
        "app:CharacterSet" => &CHARACTERS,
        "page:appstore" => &STORE,
        "page:settings" => &GEAR,
        "page:logs" => &LOGS,
        "system:restart" => &RESTART,
        "system:shutdown" => &POWER,
        "system:open_repo" => &BRANCH,
        "dashboard:Dashboard-1" => &DASH_CLOCK,
        "dashboard:Dashboard-2" => &DASH_STATS,
        _ => return badge(label, badge_colour(action)),
    };
    parse(art)
}

/// The colour a tile is outlined in, matching its icon.
pub fn tint(action: &str) -> Color {
    let c = match action {
        "app:Clock" | "dashboard:Dashboard-1" => 'c',
        "app:Notes" | "app:FileExplorer" => 'y',
        "app:TextEditor" | "page:appstore" => 'b',
        "app:CharacterSet" => 'm',
        "page:taskmanager" => 'l',
        "page:settings" | "page:logs" => 'g',
        "system:restart" | "system:open_repo" => 'o',
        "system:shutdown" => 'r',
        "dashboard:Dashboard-2" => 'p',
        _ => return badge_colour(action),
    };
    colour(c).unwrap_or(Color::Gray)
}

pub fn for_category(category: &str) -> Pixels {
    parse(category_art(category).1)
}

/// A category's name, short enough for a tile.
pub fn category_name(category: &str) -> &str {
    let short = category_art(category).0;
    if short.is_empty() { category } else { short }
}

pub fn category_tint(category: &str) -> Color {
    // The commonest colour in the art, greys aside
    let art = category_art(category).1;
    let count = |c: char| art.iter().flat_map(|l| l.chars()).filter(|x| *x == c).count();
    let main = "roylGcCbBpPmnt".chars().max_by_key(|c| count(*c)).filter(|c| count(*c) > 4);
    main.and_then(colour).unwrap_or(Color::Indexed(250))
}

fn category_art(category: &str) -> (&'static str, &'static Art) {
    match category {
        crate::tuios::registry::BUILTIN_APP_CATEGORY => ("tuiOS Apps", &TUIOS),
        "Development Tools" => ("Dev Tools", &CODE),
        "Networking and Internet" => ("Networking", &NETWORK),
        "AI and Agents" => ("AI & Agents", &ROBOT),
        "System Administration" => ("System Admin", &SERVER),
        "Music and Media" => ("Music & Media", &MUSIC),
        "Productivity and Planning" => ("Productivity", &CHECKLIST),
        "Files, Data, and Documents" => ("Files & Data", &DOCUMENTS),
        "Games" => ("Games", &INVADER),
        "Terminal Workflow" => ("Terminal", &PROMPT),
        "Reading and Learning" => ("Reading", &BOOK),
        "Hardware and Embedded" => ("Hardware", &CHIP),
        "Science, Math, and Exploration" => ("Science", &FLASK),
        "Security and Identity" => ("Security", &LOCK),
        _ => ("", &PARCEL),
    }
}

pub fn all_apps() -> Pixels {
    parse(&ALL_APPS)
}

pub fn star() -> Pixels {
    parse(&STAR)
}

pub fn running() -> Pixels {
    parse(&RUNNING)
}

pub fn gear() -> Pixels {
    parse(&GEAR)
}

pub fn moon() -> Pixels {
    parse(&MOON)
}

// ── Live icons ───────────────────────────────────────────────────────────────

/// A clock face showing the real time.
fn clock() -> Pixels {
    let now = Local::now();
    clock_at(now.hour(), now.minute())
}

fn clock_at(hour: u32, minute: u32) -> Pixels {
    let mut px = parse(&CLOCK_FACE);
    let mut hand = |turn: f64, length: f64, c: char| {
        let (sin, cos) = (turn * std::f64::consts::TAU).sin_cos();
        let mut r = 0.4;
        while r <= length {
            // The centre of the face is between pixels
            let (x, y) = (5.5 + sin * r, 3.5 - cos * r);
            px[y.round() as usize][x.round() as usize] = colour(c);
            r += 0.4;
        }
    };
    let minutes = minute as f64 / 60.0;
    hand(minutes, 2.6, 'w');
    hand((hour as f64 % 12.0 + minutes) / 12.0, 1.7, 'r');
    px
}

/// A little monitor graphing the CPU's last few samples.
fn monitor() -> Pixels {
    let m = crate::task_manager::metrics::read();
    monitor_with(&m.cpu.tail(8).copied().collect::<Vec<f32>>())
}

fn monitor_with(samples: &[f32]) -> Pixels {
    let mut px = parse(&MONITOR);
    for (i, cpu) in samples.iter().rev().take(8).enumerate() {
        let bars = (cpu / 20.0).ceil().clamp(1.0, 5.0) as usize;
        for y in 0..bars {
            px[5 - y][9 - i] = Some(heat(*cpu as f64));
        }
    }
    px
}

// ── Initials ─────────────────────────────────────────────────────────────────

const BADGES: [u8; 10] = [167, 172, 136, 71, 37, 32, 63, 134, 169, 66];

fn badge_colour(key: &str) -> Color {
    // FNV-1a, which keeps similar names apart
    let hash = key.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    Color::Indexed(BADGES[(hash >> 16) as usize % BADGES.len()])
}

/// Two letters that stand for a name: "alphai-tui" → AL, "Star Wars" → SW.
fn initials(label: &str) -> String {
    let words: Vec<&str> = label.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // Half of these apps end in "-tui"
    let telling: Vec<&str> =
        words.iter().copied().filter(|w| !matches!(w.to_lowercase().as_str(), "tui" | "rs" | "cli" | "the")).collect();
    let words = if telling.is_empty() { words } else { telling };
    let letters: String = match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect(),
        [a, b, ..] => a.chars().take(1).chain(b.chars().take(1)).collect(),
    };
    letters.to_uppercase()
}

fn letter(c: char) -> [&'static str; 5] {
    match c {
        'A' => [".##.", "#..#", "####", "#..#", "#..#"],
        'B' => ["###.", "#..#", "###.", "#..#", "###."],
        'C' => [".###", "#...", "#...", "#...", ".###"],
        'D' => ["###.", "#..#", "#..#", "#..#", "###."],
        'E' => ["####", "#...", "###.", "#...", "####"],
        'F' => ["####", "#...", "###.", "#...", "#..."],
        'G' => [".###", "#...", "#.##", "#..#", ".###"],
        'H' => ["#..#", "#..#", "####", "#..#", "#..#"],
        'I' => ["###", ".#.", ".#.", ".#.", "###"],
        'J' => ["..##", "...#", "...#", "#..#", ".##."],
        'K' => ["#..#", "#.#.", "##..", "#.#.", "#..#"],
        'L' => ["#...", "#...", "#...", "#...", "####"],
        'M' => ["#...#", "##.##", "#.#.#", "#...#", "#...#"],
        'N' => ["#..#", "##.#", "#.##", "#..#", "#..#"],
        'O' => [".##.", "#..#", "#..#", "#..#", ".##."],
        'P' => ["###.", "#..#", "###.", "#...", "#..."],
        'Q' => [".##.", "#..#", "#..#", "#.#.", ".#.#"],
        'R' => ["###.", "#..#", "###.", "#.#.", "#..#"],
        'S' => [".###", "#...", ".##.", "...#", "###."],
        'T' => ["###", ".#.", ".#.", ".#.", ".#."],
        'U' => ["#..#", "#..#", "#..#", "#..#", ".##."],
        'V' => ["#..#", "#..#", "#..#", ".##.", ".##."],
        'W' => ["#...#", "#...#", "#.#.#", "##.##", "#...#"],
        'X' => ["#...#", ".#.#.", "..#..", ".#.#.", "#...#"],
        'Y' => ["#.#", "#.#", ".#.", ".#.", ".#."],
        'Z' => ["####", "...#", ".##.", "#...", "####"],
        '0' => [".##.", "#..#", "#..#", "#..#", ".##."],
        '1' => [".#", "##", ".#", ".#", ".#"],
        '2' => ["###.", "...#", ".##.", "#...", "####"],
        '3' => ["###.", "...#", ".##.", "...#", "###."],
        '4' => ["#..#", "#..#", "####", "...#", "...#"],
        '5' => ["####", "#...", "###.", "...#", "###."],
        '6' => [".##.", "#...", "###.", "#..#", ".##."],
        '7' => ["####", "...#", "..#.", ".#..", ".#.."],
        '8' => [".##.", "#..#", ".##.", "#..#", ".##."],
        '9' => [".##.", "#..#", ".###", "...#", ".##."],
        _ => ["##.", "..#", ".#.", "...", ".#."],
    }
}

/// An app's initials on a rounded badge.
fn badge(label: &str, fill: Color) -> Pixels {
    let mut px = [[Some(fill); W]; H];
    for (y, x) in [(0, 0), (0, W - 1), (H - 1, 0), (H - 1, W - 1)] {
        px[y][x] = None;
    }
    let glyphs: Vec<_> = initials(label).chars().take(2).map(letter).collect();
    let width = glyphs.iter().map(|g| g[0].len()).sum::<usize>() + glyphs.len() - 1;
    let mut x0 = W.saturating_sub(width) / 2;
    for glyph in glyphs {
        for (y, bits) in glyph.iter().enumerate() {
            for (x, _) in bits.bytes().enumerate().filter(|(_, b)| *b == b'#') {
                px[y + 1][x0 + x] = Some(Color::Indexed(255));
            }
        }
        x0 += glyph[0].len() + 1;
    }
    px
}

// ── Drawing ──────────────────────────────────────────────────────────────────

/// Draw an icon with its top left corner at (`x`, `y`), clipped to `clip`. `faded` shows
/// it in grey. See-through pixels keep the background that is already there.
pub fn draw(buf: &mut Buffer, clip: Rect, x: u16, y: u16, icon: &Pixels, scale: u16, faded: bool) {
    let scale = scale.max(1) as usize;
    // Three greys, so the drawing can still be made out
    let grey = |c: Color| match c {
        Color::Indexed(232..=243) => Color::Indexed(235),
        Color::Indexed(250..=255) => Color::Indexed(243),
        _ => Color::Indexed(239),
    };
    let shade = |px: Option<Color>| px.map(|c| if faded { grey(c) } else { c });
    for row in 0..ROWS as usize * scale {
        for col in 0..W * scale {
            let at = (x + col as u16, y + row as u16);
            if !clip.contains(at.into()) {
                continue;
            }
            let pixel = |half: usize| shade(icon[(row * 2 + half) / scale][col / scale]);
            let Some(cell) = buf.cell_mut(at) else { continue };
            match (pixel(0), pixel(1)) {
                (None, None) => {}
                (Some(top), None) => {
                    cell.set_symbol("▀").set_style(Style::default().fg(top));
                }
                (None, Some(bottom)) => {
                    cell.set_symbol("▄").set_style(Style::default().fg(bottom));
                }
                (Some(top), Some(bottom)) => {
                    cell.set_symbol("▀").set_style(Style::default().fg(top).bg(bottom));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_is_the_right_size_and_uses_known_colours() {
        let all: &[(&str, &Art)] = &[
            ("notes", &NOTES), ("files", &FILES), ("editor", &EDITOR), ("characters", &CHARACTERS),
            ("clock", &CLOCK_FACE), ("store", &STORE), ("monitor", &MONITOR), ("gear", &GEAR), ("logs", &LOGS),
            ("restart", &RESTART), ("power", &POWER), ("branch", &BRANCH), ("dash clock", &DASH_CLOCK),
            ("dash stats", &DASH_STATS), ("all", &ALL_APPS), ("star", &STAR), ("running", &RUNNING),
            ("tuios", &TUIOS), ("code", &CODE), ("network", &NETWORK), ("robot", &ROBOT), ("server", &SERVER),
            ("music", &MUSIC), ("checklist", &CHECKLIST), ("documents", &DOCUMENTS), ("invader", &INVADER),
            ("prompt", &PROMPT), ("book", &BOOK), ("chip", &CHIP), ("flask", &FLASK), ("lock", &LOCK),
            ("parcel", &PARCEL), ("moon", &MOON),
        ];
        for (name, art) in all {
            for line in *art {
                assert_eq!(line.chars().count(), W, "{}: {:?}", name, line);
                assert!(line.chars().all(|c| c == '.' || colour(c).is_some()), "{}: {:?}", name, line);
            }
        }
    }

    #[test]
    fn initials_skip_words_every_app_has() {
        assert_eq!(initials("alphai-tui"), "AL");
        assert_eq!(initials("md-tui"), "MD");
        assert_eq!(initials("Star Wars"), "SW");
        assert_eq!(initials("tui"), "TU");
        assert_eq!(initials("—"), "?");
    }

    #[test]
    fn the_widest_initials_fit_and_live_icons_never_overflow() {
        for label in ["MW", "WM", "Q", "9", "é"] {
            badge(label, Color::Red);
        }
        for minute in 0..60 {
            for hour in 0..24 {
                clock_at(hour, minute);
            }
        }
        monitor_with(&[0.0, 250.0, 50.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        monitor_with(&[]);
    }
}
