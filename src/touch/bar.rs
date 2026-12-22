//! The touch bar: Back, Home and Apps, plus arrow keys while an app needs them.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    layout::{Alignment, Margin, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, BorderType, Borders, Paragraph},
    Frame,
};

use super::config::Config;
use super::hits::{self, key, Target};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarButton {
    Back,
    Home,
    Apps,
    Keyboard,
    Left,
    Up,
    Down,
    Right,
    Ok,
    Space,
}

const ARROWS: [BarButton; 6] =
    [BarButton::Left, BarButton::Up, BarButton::Down, BarButton::Right, BarButton::Ok, BarButton::Space];

impl BarButton {
    fn label(self) -> &'static str {
        match self {
            BarButton::Back => "‹ Back",
            BarButton::Home => "⌂ Home",
            BarButton::Apps => "≡ Apps",
            BarButton::Keyboard => "Keyboard",
            BarButton::Left => "◀",
            BarButton::Up => "▲",
            BarButton::Down => "▼",
            BarButton::Right => "▶",
            BarButton::Ok => "OK",
            BarButton::Space => "Space",
        }
    }

    fn min_width(self) -> u16 {
        self.label().chars().count() as u16 + 4
    }

    /// The key this button stands for, if it is just a key.
    pub fn key(self) -> Option<KeyEvent> {
        Some(key(match self {
            BarButton::Left => KeyCode::Left,
            BarButton::Up => KeyCode::Up,
            BarButton::Down => KeyCode::Down,
            BarButton::Right => KeyCode::Right,
            BarButton::Ok => KeyCode::Enter,
            BarButton::Space => KeyCode::Char(' '),
            _ => return None,
        }))
    }
}

fn width_of(buttons: &[BarButton]) -> u16 {
    buttons.iter().map(|b| b.min_width()).sum()
}

/// The bar's rows, top to bottom. The arrows get a row of their own when they do not fit.
fn strips(width: u16, cfg: &Config, arrows: bool) -> Vec<Vec<BarButton>> {
    let mut main = vec![BarButton::Back, BarButton::Home, BarButton::Apps];
    if cfg.keyboard_button {
        main.push(BarButton::Keyboard);
    }
    if !arrows {
        return vec![main];
    }
    if width_of(&main) + width_of(&ARROWS) <= width {
        main.extend(ARROWS);
        return vec![main];
    }
    vec![ARROWS.to_vec(), main]
}

fn strip_height(screen: Rect, cfg: &Config) -> u16 {
    cfg.bar_rows.unwrap_or(match screen.height {
        0..=17 => 1,
        18..=29 => 2,
        _ => 3,
    })
}

/// Split the screen into (bar, everything else). The bar is None when it is switched off
/// or there is no room for it.
pub fn split(screen: Rect, cfg: &Config, arrows: bool) -> (Option<Rect>, Rect) {
    if !cfg.on || !cfg.bar {
        return (None, screen);
    }
    let height = strip_height(screen, cfg) * strips(screen.width, cfg, arrows).len() as u16;
    if screen.height < height + 6 || screen.width < 24 {
        return (None, screen);
    }
    let rest = Rect { height: screen.height - height, ..screen };
    if cfg.bar_top {
        (Some(Rect { height, ..screen }), Rect { y: screen.y + height, ..rest })
    } else {
        (Some(Rect { y: rest.bottom(), height, ..screen }), rest)
    }
}

/// Share the full width out in proportion to what each button needs.
fn share(row: Rect, buttons: &[BarButton]) -> Vec<(BarButton, Rect)> {
    let total = width_of(buttons).max(1) as u32;
    let edge = |taken: u16| row.x + (taken as u32 * row.width as u32 / total) as u16;
    let mut taken = 0;
    buttons
        .iter()
        .map(|b| {
            let x = edge(taken);
            taken += b.min_width();
            (*b, Rect { x, width: edge(taken) - x, ..row })
        })
        .collect()
}

pub fn render(frame: &mut Frame, area: Rect, cfg: &Config, arrows: bool, accent: Color, pressed: Option<BarButton>) {
    hits::overlay(area, Target::Nothing);
    let strips = strips(area.width, cfg, arrows);
    let height = area.height / strips.len() as u16;
    for (i, buttons) in strips.iter().enumerate() {
        let row = Rect { y: area.y + i as u16 * height, height, ..area };
        for (button, rect) in share(row, buttons) {
            draw_button(frame, rect, button, accent, pressed == Some(button));
            hits::button(rect, Target::Bar(button));
        }
    }
}

fn draw_button(frame: &mut Frame, rect: Rect, button: BarButton, accent: Color, pressed: bool) {
    let style = if pressed {
        Style::default().fg(Color::Black).bg(accent).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::White).bg(Color::Indexed(236)).add_modifier(Modifier::BOLD)
    };
    let label = Paragraph::new(button.label()).alignment(Alignment::Center);
    if rect.height >= 3 {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(if pressed { accent } else { Color::DarkGray }));
        frame.render_widget(block, rect);
        let style = if pressed { style } else { style.bg(Color::Reset) };
        frame.render_widget(label.style(style), rect.inner(Margin { horizontal: 1, vertical: 1 }));
    } else {
        // A column between neighbours keeps the solid buttons apart
        frame.render_widget(label.style(style), Rect { width: rect.width.saturating_sub(1), ..rect });
    }
}

/// With the bar switched off, pages still need a way back: a button on the top border.
pub fn render_back(frame: &mut Frame, main: Rect) {
    let text = " ‹ Back ";
    let rect = Rect { x: main.x + 2, y: main.y, width: text.chars().count() as u16, height: 1 }.intersection(main);
    let style = Style::default().fg(Color::Black).bg(Color::Gray).add_modifier(Modifier::BOLD);
    frame.render_widget(Paragraph::new(text).style(style), rect);
    hits::button(rect, Target::Bar(BarButton::Back));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> Config {
        Config { on: true, keyboard_button: false, ..Config::default() }
    }

    #[test]
    fn arrows_share_the_row_only_when_they_fit() {
        assert_eq!(strips(100, &on(), true).len(), 1);
        assert_eq!(strips(50, &on(), true).len(), 2);
        assert_eq!(strips(50, &on(), false).len(), 1);
    }

    #[test]
    fn buttons_fill_the_width_without_gaps() {
        for width in [24, 61, 100, 213] {
            let row = Rect::new(3, 0, width, 1);
            let cells = share(row, &strips(200, &on(), true)[0]);
            assert_eq!(cells[0].1.x, row.x);
            assert_eq!(cells.last().unwrap().1.right(), row.right());
            assert!(cells.windows(2).all(|w| w[0].1.right() == w[1].1.x));
        }
    }

    #[test]
    fn the_bar_gives_way_on_tiny_screens_and_when_disabled() {
        let screen = Rect::new(0, 0, 100, 30);
        let (bar, rest) = split(screen, &on(), false);
        assert_eq!(bar, Some(Rect::new(0, 27, 100, 3)));
        assert_eq!(rest, Rect::new(0, 0, 100, 27));
        assert_eq!(split(screen, &Config { bar: false, ..on() }, false), (None, screen));
        assert_eq!(split(screen, &Config { on: false, ..on() }, false), (None, screen));
        let tiny = Rect::new(0, 0, 100, 6);
        assert_eq!(split(tiny, &on(), false), (None, tiny));
        let (bar, rest) = split(screen, &Config { bar_top: true, ..on() }, false);
        assert_eq!((bar.unwrap().y, rest.y, rest.bottom()), (0, 3, 30));
    }
}
