/// Credits — who made tuiOS, with links.

use ratatui::{
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use crate::settings::page::SettingsAction;

const LINKS: &[(&str, &str)] = &[
    ("LinkedIn", "https://www.linkedin.com/in/ben-mulligan-87972323b/"),
    ("Website", "https://benmulligandev.com/"),
];

pub fn render(frame: &mut Frame, area: Rect, cursor: usize) {
    let value_style = Style::default().fg(Color::White);

    let mut lines: Vec<Line> = vec![
        Line::from(Span::styled("  Made by Ben Mulligan", value_style)),
        Line::from(""),
    ];
    for (i, (label, url)) in LINKS.iter().enumerate() {
        let prefix = if i == cursor { "  » " } else { "    " };
        let style = if i == cursor {
            Style::default().fg(Color::Black).bg(Color::Cyan)
        } else {
            value_style
        };
        // Shortened so it fits, and can still be typed if no browser opens
        let shown = url.trim_start_matches("https://").trim_end_matches('/');
        super::hit_row(area, lines.len(), i, None);
        lines.push(Line::from(vec![
            Span::styled(format!("{}{:<10}", prefix, label), style),
            Span::styled(shown, Style::default().fg(Color::DarkGray)),
        ]));
    }

    frame.render_widget(Paragraph::new(lines), area);
}

pub fn item_count() -> usize { LINKS.len() }

pub fn handle_enter(cursor: usize) -> SettingsAction {
    let Some((label, url)) = LINKS.get(cursor) else {
        return SettingsAction::None;
    };
    if crate::app_store::actions::open_url(url) {
        SettingsAction::ShowPopup(format!("Opening {}...", label))
    } else {
        SettingsAction::ShowPopup(format!("Visit: {}", url))
    }
}
