//! README viewer widget, drawn inside the Details pane or the browser's detail view.

use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Wrap};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use super::readme_manager::{ReadmeContent, ReadmeView, BUTTONS};
use crate::touch::hits::{self, Scroll, StoreTap, Target};

const HINT: &str = " ↑↓ scroll · PgUp/PgDn · ←→ buttons · Enter select · q back ";

pub fn render_readme(frame: &mut Frame, area: Rect, view: &ReadmeView, accent: Color, focused: bool) {
    if area.height < 4 || area.width < 12 {
        return;
    }
    let row = |offset: u16| Rect { y: area.y + offset, height: 1, ..area };
    let body = Rect { y: area.y + 3, height: area.height - 3, ..area };
    let dim = Style::default().fg(Color::DarkGray);

    // Body first, so the header can show the scroll position
    let mut position = String::new();
    match &view.content {
        ReadmeContent::Ready(_) => {
            let text_width = body.width.saturating_sub(2).max(1);
            let h = body.height as usize;
            let visible: Vec<Line<'static>> = match view.rendered_lines(text_width, accent) {
                Some(lines) => {
                    let total = lines.len();
                    view.view_height.set(h);
                    view.total_lines.set(total);
                    let max = total.saturating_sub(h);
                    let scroll = view.scroll.min(max);
                    if max > 0 {
                        position = format!(" · {}%", scroll * 100 / max);
                        let mut sb = ScrollbarState::new(max).position(scroll);
                        frame.render_stateful_widget(
                            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                                .begin_symbol(None)
                                .end_symbol(None)
                                .track_style(dim)
                                .thumb_style(Style::default().fg(accent)),
                            body,
                            &mut sb,
                        );
                    }
                    lines[scroll..(scroll + h).min(total)].to_vec()
                }
                None => Vec::new(),
            };
            frame.render_widget(Paragraph::new(visible), Rect { width: text_width, ..body });
        }
        content => {
            view.view_height.set(body.height as usize);
            view.total_lines.set(0);
            let host = view.source.as_ref().map(|s| s.host()).unwrap_or("the repository");
            let mut lines = vec![Line::default()];
            match content {
                ReadmeContent::Loading => {
                    lines.push(Line::from(Span::styled(format!("Fetching README from {host}…"), dim)));
                }
                ReadmeContent::Unavailable(msg) => {
                    lines.extend(msg.lines().map(|l| Line::from(Span::styled(l.to_string(), dim))));
                }
                ReadmeContent::Failed(msg) => {
                    lines.push(Line::from(Span::styled(
                        "Couldn't load the README",
                        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                    )));
                    lines.push(Line::default());
                    lines.extend(msg.lines().map(|l| Line::from(Span::styled(l.to_string(), dim))));
                    lines.push(Line::default());
                    lines.push(Line::from(Span::styled("Select ↻ Refresh to try again.", dim)));
                }
                ReadmeContent::Ready(_) => {}
            }
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), body);
        }
    }

    // Header: title left, status right
    let status = format!("{}{}", view.status_text(), position);
    let title = format!("README · {}", view.slug.as_deref().unwrap_or(&view.label));
    let title_room = (area.width as usize).saturating_sub(status.width() + 2);
    frame.render_widget(
        Paragraph::new(Span::styled(
            truncate(&title, title_room),
            Style::default().fg(accent).add_modifier(Modifier::BOLD),
        )),
        row(0),
    );
    frame.render_widget(Paragraph::new(Span::styled(status, dim)).alignment(Alignment::Right), row(0));

    // Buttons
    let mut spans = Vec::new();
    for (i, label) in BUTTONS.iter().enumerate() {
        let style = if focused && view.button_cursor == i {
            Style::default().fg(Color::Black).bg(accent).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(accent)
        };
        spans.push(Span::styled(format!("[ {label} ]"), style));
        spans.push(Span::raw(" "));
    }
    hits::scroll(area, Scroll::Readme);
    hits::spans(row(1), 0, &spans, |i| (i % 2 == 0).then_some(Target::Store(StoreTap::ReadmeButton(i / 2))));
    frame.render_widget(Paragraph::new(Line::from(spans)), row(1));

    // Note (refresh result, warnings) or a separator with key hints
    let third = match &view.note {
        Some((msg, warn)) => {
            let color = if *warn { Color::Yellow } else { Color::Green };
            Line::from(Span::styled(truncate(msg, area.width as usize), Style::default().fg(color)))
        }
        None => {
            let w = area.width as usize;
            let hint = if focused && !hits::active() && HINT.width() + 2 <= w { HINT } else { "" };
            let tail = w.saturating_sub(hint.width() + 1);
            Line::from(vec![
                Span::styled("─", dim),
                Span::styled(hint, dim),
                Span::styled("─".repeat(tail), dim),
            ])
        }
    };
    frame.render_widget(Paragraph::new(third), row(2));
}

fn truncate(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0;
    for ch in s.chars() {
        let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}
