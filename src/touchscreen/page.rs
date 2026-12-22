//! Draws the Touchscreen page: its frame and the Apps screen.

use std::collections::HashSet;

use ratatui::{
    layout::{Alignment, Margin, Rect},
    style::{Color, Style},
    widgets::{Block, BorderType, Borders},
    Frame,
};

use crate::touch::hits::{self, Scroll};
use crate::tuios::models::TuiosState;
use crate::tuios::sessions::Sessions;

use super::library::category_name;
use super::state::{Filter, Screen, TsTap};
use super::ui::{edit_button, Button, Card, Tone, Ui, Zones};
use super::{running, system};

/// Cards worth having on a page before they are made any bigger.
const APPS_PER_PAGE: usize = 12;
const SIDEBAR_W: u16 = 24;
/// Narrower than this, the categories are behind a button instead of down the side.
const SIDEBAR_FROM: u16 = 88;

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub border_style: Style,
    pub border_type: BorderType,
    pub accent: Color,
}

pub fn render(frame: &mut Frame, area: Rect, look: Look, state: &mut TuiosState, sessions: &mut Sessions) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(look.border_type)
        .title(" Touchscreen ")
        .title_alignment(Alignment::Right)
        .style(look.border_style);
    let mut inner = block.inner(area);
    frame.render_widget(block, area);
    state.touchscreen.begin_frame();
    if inner.width < 10 || inner.height < 3 {
        return;
    }
    hits::scroll(inner, Scroll::TsPages);
    if inner.width >= 60 {
        inner = inner.inner(Margin { horizontal: 1, vertical: 0 });
    }

    let mut ts = std::mem::take(&mut state.touchscreen);
    let screen = ts.screen;
    let mut ui = Ui { frame, ts: &mut ts, accent: look.accent };
    match screen {
        Screen::Apps => apps(&mut ui, inner, sessions.live_count(), &sessions.running_keys()),
        Screen::Running => running::render(&mut ui, inner, sessions),
        Screen::System => system::render(&mut ui, inner, state, sessions.live_count(), &sessions.running_keys()),
    }
    ts.end_frame();
    state.touchscreen = ts;
}

fn count_of(n: usize) -> String {
    format!("{} app{}", n, if n == 1 { "" } else { "s" })
}

fn apps(ui: &mut Ui, area: Rect, running: usize, live: &HashSet<String>) {
    let (editing, picker) = (ui.ts.editing, ui.ts.picker);
    let has_sidebar = area.width >= SIDEBAR_FROM && area.height >= 14 && !picker;
    let mut zones = Zones::new(area, if has_sidebar || editing || picker { 2 } else { 3 });
    let action = if picker { Button::new("Close", TsTap::Picker, Tone::Plain) } else { edit_button(editing) };
    ui.tabs(zones.tabs, running, Some(action));

    let groups = groups(ui);
    // Level with the heading, which is on the last of its rows. Entries three rows tall
    // have their text a row down.
    let padded = zones.heading.height > 1 && groups.len() * 3 <= (zones.main.height + 2) as usize;
    let top = zones.heading.bottom() - if padded { 2 } else { 1 };
    let side = Rect { y: top, width: SIDEBAR_W, height: zones.main.bottom() - top, ..zones.heading };
    if has_sidebar {
        for zone in [&mut zones.heading, &mut zones.main] {
            zone.x += SIDEBAR_W + 2;
            zone.width -= SIDEBAR_W + 2;
        }
    }

    if picker {
        ui.heading(zones.heading, "Categories", "Choose what to show");
        let current = TsTap::Filter(ui.ts.filter.clone());
        let cards: Vec<Card> = groups
            .into_iter()
            .map(|(tap, name, n)| Card { held: tap == current, ..Card::new(tap, name, count_of(n)) })
            .collect();
        ui.cards(zones.main, &cards, cards.len());
        ui.dock(zones.footer, live);
        return;
    }

    let tiles = ui.ts.tiles();
    let name = match &ui.ts.filter {
        Filter::All => "All apps",
        Filter::Favourites => "Favourites",
        Filter::Category(c) => category_name(c),
    }
    .to_string();
    if editing {
        ui.arranging(zones.heading);
    } else if has_sidebar {
        ui.heading(zones.heading, &name, &count_of(tiles.len()));
    } else {
        ui.select(zones.heading, &name, &count_of(tiles.len()), TsTap::Picker);
    }

    if !tiles.is_empty() {
        let cards: Vec<Card> = tiles.iter().map(|t| Card::for_tile(t, ui.ts, t.about.clone(), live)).collect();
        ui.cards(zones.main, &cards, APPS_PER_PAGE);
    } else if ui.ts.filter == Filter::All {
        let way_out = Button::new("Edit layout", TsTap::Edit, Tone::Primary);
        ui.empty(zones.main, "No apps to show", "They are all hidden. Edit the layout to bring them back.", way_out);
    } else {
        let way_out = Button::new("Show all apps", TsTap::Filter(Filter::All), Tone::Primary);
        ui.empty(zones.main, "Nothing here", "Every app in this group is hidden or gone.", way_out);
    }

    // After the cards, so that the arrow keys start on a card
    if has_sidebar {
        let current = TsTap::Filter(ui.ts.filter.clone());
        ui.sidebar(side, &groups, &current, TsTap::Picker);
    }
    if editing {
        ui.toolbar(zones.footer);
    } else {
        ui.dock(zones.footer, live);
    }
}

/// Everything the apps can be narrowed down to, with how many each has.
fn groups(ui: &Ui) -> Vec<(TsTap, String, usize)> {
    let library = &ui.ts.library;
    let categories = library.categories(ui.ts.editing);
    let mut out = vec![(TsTap::Filter(Filter::All), "All apps".to_string(), categories.iter().map(|c| c.1).sum())];
    let favourites = library.apps.iter().filter(|t| t.favourite && (ui.ts.editing || !t.hidden)).count();
    if favourites > 0 {
        out.push((TsTap::Filter(Filter::Favourites), "Favourites".into(), favourites));
    }
    out.extend(categories.into_iter().map(|(category, n)| {
        let name = category_name(&category).to_string();
        (TsTap::Filter(Filter::Category(category)), name, n)
    }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::touch::hits::Target;
    use crate::touchscreen::library::Tile;
    use ratatui::{backend::TestBackend, Terminal};

    fn state() -> TuiosState {
        let app = |i: usize| Tile {
            action: format!("app:app-{}", i),
            label: format!("Application {}", i),
            category: ["Games", "Music and Media", "Something New"][i % 3].into(),
            favourite: i < 9,
            hidden: i == 4,
            ..Tile::default()
        };
        let page = |name: &str| Tile {
            action: format!("page:{}", name),
            label: name.into(),
            about: "What this page is for, at some length".into(),
            ..Tile::default()
        };
        let mut state = TuiosState::new("Dashboard-1".into());
        let library = &mut state.touchscreen.library;
        library.apps = (0..23).map(app).collect();
        library.dock = library.apps[..9].to_vec();
        library.system = ["appstore", "taskmanager", "settings", "logs"].map(page).to_vec();
        state
    }

    fn draw(state: &mut TuiosState, sessions: &mut Sessions, width: u16, height: u16) {
        let look = Look { border_style: Style::default(), border_type: BorderType::Rounded, accent: Color::Cyan };
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        hits::begin(true);
        terminal.draw(|f| render(f, f.area(), look, state, sessions)).unwrap();
    }

    /// Every screen, from tiny to large: nothing panics, and nothing covers anything else.
    #[test]
    fn everything_drawn_can_be_tapped_at_any_size() {
        let mut state = state();
        let mut sessions = Sessions::new();
        for _ in 0..3 {
            sessions.launch_internal("CharacterSet", "Character Set");
        }
        for (screen, editing, picker) in [
            (Screen::Apps, false, false),
            (Screen::Apps, true, false),
            (Screen::Apps, false, true),
            (Screen::Running, false, false),
            (Screen::System, false, false),
            (Screen::System, true, false),
        ] {
            let ts = &mut state.touchscreen;
            (ts.screen, ts.editing, ts.picker) = (screen, editing, picker);
            ts.picked = editing.then(|| "app:app-1".to_string());
            for width in (1..=130).step_by(9) {
                for height in (1..=50).step_by(3) {
                    draw(&mut state, &mut sessions, width, height);
                    for (rect, tap) in state.touchscreen.controls() {
                        assert!(rect.right() <= width && rect.bottom() <= height, "{:?} {:?} is off a {}x{} screen", tap, rect, width, height);
                        let hit = hits::tap_at(rect.x + rect.width / 2, rect.y + rect.height / 2).map(|h| h.target);
                        assert_eq!(hit, Some(Target::Ts(tap.clone())), "on a {}x{} screen", width, height);
                    }
                }
            }
        }
    }

    #[test]
    fn paging_shows_every_app_that_is_not_hidden_once() {
        for (width, height) in [(100, 25), (50, 40), (100, 16), (200, 55)] {
            let mut state = state();
            let mut sessions = Sessions::new();
            let mut seen = Vec::new();
            for _ in 0..23 {
                draw(&mut state, &mut sessions, width, height);
                for (_, tap) in state.touchscreen.controls() {
                    if let TsTap::Open(action) = tap {
                        if !seen.contains(action) {
                            seen.push(action.clone());
                        }
                    }
                }
                state.touchscreen.flip(true);
            }
            assert_eq!(seen.len(), 22, "{}x{}", width, height);
            assert!(!seen.contains(&"app:app-4".to_string()));
        }
    }

    /// Down the side when wide, cut short with a way to the rest when there are too many.
    #[test]
    fn every_category_can_be_reached() {
        let mut sessions = Sessions::new();
        let mut state = state();
        for (i, app) in state.touchscreen.library.apps.iter_mut().enumerate() {
            app.category = format!("Category {}", i);
        }
        let mut listed = |state: &mut TuiosState, width, height| {
            draw(state, &mut sessions, width, height);
            let taps = state.touchscreen.controls().iter().map(|(_, tap)| tap.clone()).collect::<Vec<_>>();
            (taps.iter().filter(|t| matches!(t, TsTap::Filter(_))).count(), taps.contains(&TsTap::Picker))
        };
        // 22 apps that are not hidden, All apps and Favourites
        assert_eq!(listed(&mut state, 120, 50), (24, false));
        let (some, more) = listed(&mut state, 120, 24);
        assert!(some > 0 && some < 24 && more, "{} {}", some, more);
        assert_eq!(listed(&mut state, 50, 40), (0, true));
        state.touchscreen.tap(TsTap::Picker);
        assert_eq!(listed(&mut state, 120, 50).0, 24);
    }
}
