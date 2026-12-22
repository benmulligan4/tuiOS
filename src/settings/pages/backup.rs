/// Backup & Restore settings — export, import (choosing what to bring in from a preview of
/// what changes) and Restore Defaults. Import's list of backups is the `SubPage::Backups`
/// sub-page.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    layout::{Constraint, Direction, Layout, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
    Frame,
};

use crate::settings::backup::{self, BackupInfo, BackupKind, ImportPlan, Pick};
use crate::settings::persistence;
use crate::settings::state::{SettingsState, SubPage};
use crate::tuios::models::Action;
use crate::touch::hits::{self, Scroll, Target};
use crate::utilities::onscreen_keyboard::{OnScreenKeyboard, OskResult};

const LABEL_MAX: usize = 32;
const MENU: [&str; 3] = ["Preview & Import", "Delete", "Cancel"];

#[derive(Debug, Clone)]
pub enum Dialog {
    /// Optional label for a new export.
    Label { text: String },
    /// What to do with the selected backup.
    Menu { index: usize, cursor: usize },
    ConfirmDelete { index: usize, cursor: usize },
    /// Everything the import would change, to tick or untick. `button` is Import or Cancel
    /// while one of them is selected; otherwise the cursor is on `row` of the checklist.
    Preview { plan: ImportPlan, row: usize, button: Option<usize> },
    /// "N apps will be added to the install queue", with `queue_buttons`. `row` is where
    /// the preview was.
    ConfirmQueue { plan: ImportPlan, row: usize, cursor: usize },
}

#[derive(Debug, Clone)]
pub struct BackupUi {
    pub list: Vec<BackupInfo>,
    pub dialog: Option<Dialog>,
    pub osk: OnScreenKeyboard,
    /// A confirmed import (plan, also queue missing apps) for the main loop, which owns
    /// the App Store's install queue.
    pub pending: Option<(ImportPlan, bool)>,
}

impl BackupUi {
    pub fn new() -> Self {
        Self { list: Vec::new(), dialog: None, osk: OnScreenKeyboard::new(), pending: None }
    }

    pub fn refresh(&mut self) {
        self.list = backup::list();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Row {
    Export,
    Import,
    RestoreDefaults,
}

const ROWS: &[Row] = &[Row::Export, Row::Import, Row::RestoreDefaults];

fn row_label(row: Row) -> &'static str {
    match row {
        Row::Export => "Export Settings",
        Row::Import => "Import Settings ›",
        Row::RestoreDefaults => "Restore tuiOS Settings to Default",
    }
}

pub(super) fn row_style(selected: bool) -> Style {
    if selected {
        Style::default().fg(Color::Black).bg(Color::Cyan)
    } else {
        Style::default().fg(Color::White)
    }
}

pub(super) fn dim() -> Style {
    Style::default().fg(Color::DarkGray)
}

// ── Rendering ────────────────────────────────────────────────────────────────

pub fn render(frame: &mut Frame, area: Rect, cursor: usize, ui: &BackupUi) {
    let mut lines: Vec<Line> = ROWS
        .iter()
        .enumerate()
        .map(|(i, row)| {
            super::hit_row(area, i, i, None);
            let prefix = if i == cursor { "  » " } else { "    " };
            Line::from(Span::styled(format!("{}{}", prefix, row_label(*row)), row_style(i == cursor)))
        })
        .collect();
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled("    Backups are saved in:", dim())));
    lines.push(Line::from(Span::styled(
        format!("    {}", backup::backups_dir().display()),
        Style::default().fg(Color::White),
    )));
    lines.push(Line::from(""));
    for note in [
        "    An export holds your settings plus the list of installed apps and dashboards.",
        "    To move settings to another device, copy the file into its backups folder,",
        "    then use Import Settings there. Device-specific settings and startup apps",
        "    are never imported. Every import or restore saves an automatic backup first.",
    ] {
        lines.push(Line::from(Span::styled(note, dim())));
    }
    if let Some(row) = ROWS.get(cursor) {
        let hint = match row {
            Row::Export => "Save everything to a new backup file (you can add a label).",
            Row::Import => "Pick a backup, choose what to import from it, then import it.",
            Row::RestoreDefaults => "Reset every setting to its default (your current settings are backed up first).",
        };
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(format!("    {}", hint), dim())));
    }
    frame.render_widget(Paragraph::new(lines), area);

    if let Some(Dialog::Label { text }) = &ui.dialog {
        let words = TextPrompt { title: " Export Settings ", label: "Label (optional):", action: "Export" };
        render_text_prompt(frame, area, words, text, &ui.osk);
    }
}

fn list_row(info: &BackupInfo) -> (String, String) {
    let tag = if info.kind == BackupKind::Auto { "Auto" } else { "Export" };
    (
        format!("{:<7}{}", tag, info.title()),
        format!("{} · {} · {}", info.device, info.os, info.created),
    )
}

pub fn render_list(frame: &mut Frame, area: Rect, cursor: usize, ui: &BackupUi) {
    let mut lines: Vec<Line> = Vec::new();
    if ui.list.is_empty() {
        lines.push(Line::from(Span::styled("    No backups yet.", Style::default().fg(Color::White))));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "    Use Export Settings, or copy a backup file from another device into:",
            dim(),
        )));
        lines.push(Line::from(Span::styled(format!("    {}", backup::backups_dir().display()), dim())));
    } else {
        let visible = (area.height as usize).saturating_sub(2).max(1);
        let scroll = cursor.saturating_sub(visible - 1).min(ui.list.len().saturating_sub(1));
        let title_w = (area.width as usize).saturating_sub(8).min(40);
        hits::scroll(area, Scroll::Backups(hits::List { first: scroll, visible, total: ui.list.len() }));
        for (i, info) in ui.list.iter().enumerate().skip(scroll).take(visible) {
            let selected = i == cursor;
            super::hit_row(area, lines.len(), i, None);
            let prefix = if selected { "  » " } else { "    " };
            let (title, details) = list_row(info);
            let title: String = title.chars().take(title_w).collect();
            lines.push(Line::from(vec![
                Span::styled(format!("{}{:<w$}", prefix, title, w = title_w), row_style(selected)),
                Span::styled(format!("  {}", details), if selected { row_style(true) } else { dim() }),
            ]));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("    Enter: preview & import, or delete · newest first", dim())));
    }
    frame.render_widget(Paragraph::new(lines), area);

    match &ui.dialog {
        Some(Dialog::Menu { index, cursor }) => {
            let title = ui.list.get(*index).map(|i| i.title()).unwrap_or_default();
            let lines: Vec<Line> = MENU
                .iter()
                .enumerate()
                .map(|(i, label)| {
                    let prefix = if i == *cursor { " » " } else { "   " };
                    Line::from(Span::styled(format!("{}{}", prefix, label), row_style(i == *cursor)))
                })
                .collect();
            let inner = popup(frame, area, &format!(" {} ", title), lines, 36, Color::Cyan);
            for i in 0..MENU.len() {
                hits::button(hits::line(inner, i), Target::SettingsDialog(i));
            }
        }
        Some(Dialog::ConfirmDelete { index, cursor }) => {
            let name = ui.list.get(*index).map(|i| i.file_name()).unwrap_or_default();
            let lines = vec![
                Line::from(Span::styled("Delete this backup? This cannot be undone.", Style::default().fg(Color::White))),
                Line::from(Span::styled(name, dim())),
                Line::from(""),
                buttons(&["Delete", "Cancel"], *cursor),
            ];
            let last = lines.len() - 1;
            let row = lines[last].clone();
            let inner = popup(frame, area, " Delete Backup ", lines, 60, Color::Red);
            hit_buttons(inner, last, &row);
        }
        Some(Dialog::Preview { plan, row, button }) => render_preview(frame, area, plan, *row, *button),
        Some(Dialog::ConfirmQueue { plan, cursor, .. }) => {
            let n = plan.apps().count();
            let unknown = plan.apps().filter(|m| m.unknown_here()).count();
            let mut lines = vec![
                Line::from(Span::styled(
                    format!(
                        "Are you sure? {} app{} will be added to the install queue,",
                        n,
                        if n == 1 { "" } else { "s" }
                    ),
                    Style::default().fg(Color::White),
                )),
                Line::from(Span::styled("and the App Store will open to install them.", Style::default().fg(Color::White))),
            ];
            if unknown > 0 {
                lines.push(Line::from(Span::styled(
                    format!("{} of them will be added to this App Store first (experimental).", unknown),
                    Style::default().fg(Color::Yellow),
                )));
            }
            lines.push(Line::from(""));
            let labels = queue_buttons(plan);
            lines.push(buttons(&labels.iter().map(String::as_str).collect::<Vec<_>>(), *cursor));
            let last = lines.len() - 1;
            let row = lines[last].clone();
            let inner = popup(frame, area, " Reinstall Missing Apps? ", lines, 66, Color::Yellow);
            hit_buttons(inner, last, &row);
        }
        _ => {}
    }
}

pub(super) fn buttons(labels: &[&str], cursor: usize) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, label) in labels.iter().enumerate() {
        let style = if i == cursor {
            Style::default().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        spans.push(Span::styled(format!("[ {} ]", label), style));
        spans.push(Span::raw("  "));
    }
    Line::from(spans)
}

/// Make the labels of a `buttons` line tappable.
pub(super) fn hit_buttons(area: Rect, line: usize, row: &Line) {
    hits::spans(area, line, &row.spans, |i| (i % 2 == 0).then_some(Target::SettingsDialog(i / 2)));
}

/// A centred box over `area`, sized to its content. Returns the area inside it.
pub(super) fn popup(frame: &mut Frame, area: Rect, title: &str, lines: Vec<Line>, width: u16, colour: Color) -> Rect {
    let width = width.min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    };
    hits::dialog(area, rect);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(title.to_string())
        .style(Style::default().fg(colour).bg(Color::Black));
    let inner = block.inner(rect).inner(Margin { horizontal: 1, vertical: 0 });
    frame.render_widget(block, rect);
    frame.render_widget(Paragraph::new(lines), inner);
    inner
}

pub(super) struct TextPrompt<'a> {
    pub title: &'a str,
    pub label: &'a str,
    /// What Enter does; also the button's label.
    pub action: &'a str,
}

/// A one-line text box, with the on-screen keyboard under it when that is on.
pub(super) fn render_text_prompt(frame: &mut Frame, area: Rect, words: TextPrompt, text: &str, osk: &OnScreenKeyboard) {
    let TextPrompt { title, label, action } = words;
    let (top, osk_area) = if osk.visible {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Fill(1), Constraint::Length(osk.height())])
            .split(area);
        (rows[0], Some(rows[1]))
    } else {
        (area, None)
    };
    let hint = if osk.visible {
        format!("Arrows pick a key · Enter on ↵ to {} · q cancel", action.to_lowercase())
    } else {
        format!("Enter {} · Esc cancel", action.to_lowercase())
    };
    let mut lines = vec![
        Line::from(Span::styled(label.to_string(), Style::default().fg(Color::White))),
        Line::from(vec![
            Span::styled(text.to_string(), Style::default().fg(Color::Yellow)),
            Span::styled("▏", Style::default().fg(Color::Yellow)),
        ]),
        Line::from(""),
        Line::from(Span::styled(hint, dim())),
    ];
    if !hits::active() {
        popup(frame, top, title, lines, 60, Color::Cyan);
    } else {
        let last = lines.len() - 1;
        lines[last] = buttons(&[action, "Cancel"], 0);
        let row = lines[last].clone();
        let inner = popup(frame, top, title, lines, 60, Color::Cyan);
        hit_buttons(inner, last, &row);
        if crate::touch::config::has_soft_keyboard() {
            hits::button(hits::line(inner, 1), Target::Bar(crate::touch::bar::BarButton::Keyboard));
        }
    }
    if let Some(rect) = osk_area {
        frame.render_widget(Clear, rect);
        osk.render(frame, rect);
    }
}

/// The preview as a list to tick. Built the same way for drawing, keys and swipes, so they
/// always agree on what each row is.
struct Checklist<'a> {
    plan: &'a ImportPlan,
    cursor: Option<usize>,
    /// What each row ticks. None = shown but never imported.
    picks: Vec<Option<Pick>>,
    /// Every line, with the row it belongs to.
    lines: Vec<(Option<usize>, Line<'static>)>,
}

impl Checklist<'_> {
    fn text(&mut self, text: impl Into<String>, style: Style) {
        self.lines.push((None, Line::from(Span::styled(text.into(), style))));
    }

    fn row(&mut self, indent: &str, pick: Option<Pick>, text: Vec<Span<'static>>) {
        let selected = self.cursor == Some(self.picks.len());
        let tick = match pick.as_ref().map_or((0, 0), |p| self.plan.ticked(p)) {
            (_, 0) => "   ",
            (0, _) => "[ ]",
            (on, all) if on == all => "[✓]",
            _ => "[-]",
        };
        let prefix = if selected { "» " } else { "  " };
        let mut spans = vec![Span::styled(format!("{}{}{} ", prefix, indent, tick), row_style(false))];
        spans.extend(text);
        if selected {
            spans.iter_mut().for_each(|s| s.style = row_style(true));
        }
        self.lines.push((Some(self.picks.len()), Line::from(spans)));
        self.picks.push(pick);
    }

    /// A row that ticks everything under it.
    fn heading(&mut self, title: &str, pick: Pick) {
        let title = match self.plan.ticked(&pick) {
            (_, 0) => title.to_string(),
            (on, all) => format!("{} ({} of {})", title, on, all),
        };
        let style = Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD);
        self.row("", Some(pick), vec![Span::styled(title, style)]);
    }

    /// More about the row above.
    fn detail(&mut self, text: String, style: Style) {
        let row = self.picks.len().checked_sub(1);
        self.lines.push((row, Line::from(Span::styled(format!("        {}", text), style))));
    }
}

fn checklist(plan: &ImportPlan, cursor: Option<usize>) -> Checklist<'_> {
    let white = Style::default().fg(Color::White);
    let info = &plan.info;
    let mut list = Checklist { plan, cursor, picks: Vec::new(), lines: Vec::new() };
    list.text(format!("{} — from {} ({}), {}", info.title(), info.device, info.os, info.created), white);
    list.text("", white);
    if plan.is_empty() {
        list.text("Nothing to import — this device already matches.", white);
    } else {
        list.heading("Everything", Pick::Everything);
    }

    let mut section = None;
    for (i, c) in plan.changes.iter().enumerate() {
        if section != Some(&c.section) {
            section = Some(&c.section);
            list.text("", white);
            list.heading(&c.section, Pick::Section(c.section.clone()));
        }
        list.row(
            "  ",
            Some(Pick::Setting(i)),
            vec![
                Span::styled(format!("{}: ", c.name), white),
                Span::styled(format!("{} → ", c.old), dim()),
                Span::styled(c.new.clone(), Style::default().fg(Color::Green)),
            ],
        );
        if let Some(app) = &c.needs {
            list.detail(format!("only if {} is reinstalled", app), dim());
        }
    }

    if !plan.missing.is_empty() {
        list.text("", white);
        list.heading("Installed there but not here", Pick::Apps);
    }
    for (i, m) in plan.missing.iter().enumerate() {
        let kind = if m.dashboard { "Dashboard" } else { "App" };
        let about = match m.location {
            Some(location) => format!("({}) → {}", kind, location.label()),
            None => format!("({})", kind),
        };
        let text = vec![Span::styled(format!("{} ", m.label), white), Span::styled(about, dim())];
        list.row("  ", m.location.map(|_| Pick::App(i)), text);
        if m.location.is_none() {
            list.detail("can't be installed: not in either App Store list".into(), Style::default().fg(Color::Red));
        } else if m.unknown_here() {
            list.detail(format!("new to this App Store: {}", m.repository), Style::default().fg(Color::Yellow));
        }
    }

    let skipped = [
        ("Not imported — device-specific", &plan.device_specific),
        ("Not imported — the app they use can't be installed here", &plan.unavailable),
    ];
    for (title, names) in skipped {
        if names.is_empty() {
            continue;
        }
        list.text("", white);
        list.text(format!("      {} ({})", title, names.len()), dim().add_modifier(Modifier::BOLD));
        for name in names {
            list.row("  ", None, vec![Span::styled(name.clone(), dim())]);
        }
    }
    list
}

fn render_preview(frame: &mut Frame, area: Rect, plan: &ImportPlan, row: usize, button: Option<usize>) {
    hits::overlay(area, Target::Nothing);
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Choose What to Import ")
        .style(Style::default().fg(Color::Cyan).bg(Color::Black));
    let inner = block.inner(area).inner(Margin { horizontal: 1, vertical: 0 });
    frame.render_widget(block, area);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Fill(1), Constraint::Length(1), Constraint::Length(1)])
        .split(inner);

    let list = checklist(plan, button.is_none().then_some(row));
    let visible = (rows[0].height as usize).max(1);
    // Scrolled so that the whole selected row stays on screen, details included
    let bottom = list.lines.iter().rposition(|(r, _)| *r == Some(row)).unwrap_or(0);
    let first = bottom.saturating_sub(visible - 1);
    hits::scroll(area, Scroll::ImportPreview(hits::List { first, visible, total: list.lines.len() }));
    let hint = match button {
        None => "↑↓ move · Enter or Space tick · ←→ Import / Cancel",
        Some(_) if list.picks.is_empty() => "←→ choose · Enter confirm",
        Some(_) => "←→ choose · Enter confirm · ↑ back to the list",
    };
    let mut shown = Vec::new();
    for (row, line) in list.lines.into_iter().skip(first).take(visible) {
        if let Some(row) = row {
            hits::row(hits::line(rows[0], shown.len()), Target::ImportRow(row));
        }
        shown.push(line);
    }
    frame.render_widget(Paragraph::new(shown), rows[0]);
    frame.render_widget(Paragraph::new(Span::styled(hint, dim())), rows[1]);
    let import = match plan.ticked(&Pick::Everything).0 {
        0 => "Import".to_string(),
        n => format!("Import {}", n),
    };
    let row = buttons(&[&import, "Cancel"], button.unwrap_or(usize::MAX));
    hit_buttons(rows[2], 0, &row);
    frame.render_widget(Paragraph::new(row), rows[2]);
}

/// Import and queue the ticked apps, import only the settings (when any can go without
/// the apps), back.
fn queue_buttons(plan: &ImportPlan) -> Vec<String> {
    let mut labels = vec![format!("Import & Queue {}", plan.apps().count())];
    if plan.settings(false).next().is_some() {
        labels.push("Settings Only".into());
    }
    labels.push("Back".into());
    labels
}

// ── Keys ─────────────────────────────────────────────────────────────────────

pub fn item_count() -> usize {
    ROWS.len()
}

pub fn list_count(ui: &BackupUi) -> usize {
    ui.list.len()
}

/// Enter on the Backup & Restore page. Some(message) = show a popup.
pub fn handle_enter(ss: &mut SettingsState) -> Option<String> {
    match ROWS.get(ss.right_cursor)? {
        Row::Export => {
            let settings = persistence::load();
            if persistence::get_bool(&settings, "utilities.onscreen_keyboard_enabled", false) {
                ss.backup.osk.show();
            } else {
                ss.backup.osk.hide();
            }
            ss.backup.dialog = Some(Dialog::Label { text: String::new() });
            None
        }
        Row::Import => {
            ss.backup.refresh();
            ss.subpage = Some(SubPage::Backups);
            ss.right_cursor = 0;
            None
        }
        Row::RestoreDefaults => Some(backup::restore_defaults().unwrap_or_else(|e| e)),
    }
}

/// Enter on a backup in the Import list.
pub fn handle_list_enter(ss: &mut SettingsState) {
    if ss.right_cursor < ss.backup.list.len() {
        ss.backup.dialog = Some(Dialog::Menu { index: ss.right_cursor, cursor: 0 });
    }
}

fn do_export(ss: &mut SettingsState, label: &str) -> Option<String> {
    ss.backup.dialog = None;
    ss.backup.osk.hide();
    let result = backup::export(label, BackupKind::Export);
    ss.backup.refresh();
    Some(match result {
        Ok(info) => format!("Settings exported to backups/{}", info.file_name()),
        Err(e) => e,
    })
}

fn step(cursor: &mut usize, len: usize, forward: bool) {
    *cursor = if forward { (*cursor + 1).min(len - 1) } else { cursor.saturating_sub(1) };
}

/// Keys while a dialog is open. Some(message) = show a popup.
pub fn handle_dialog(action: Action, ss: &mut SettingsState) -> Option<String> {
    let dialog = ss.backup.dialog.take()?;
    match dialog {
        Dialog::Label { mut text } => {
            if action == Action::Back {
                ss.backup.osk.hide();
                return None;
            }
            if !ss.backup.osk.visible {
                if action == Action::Enter {
                    return do_export(ss, &text);
                }
                ss.backup.dialog = Some(Dialog::Label { text });
                return None;
            }
            let Some(code) = crate::tuios::input_handler::action_to_key_name(action) else {
                ss.backup.dialog = Some(Dialog::Label { text });
                return None;
            };
            match ss.backup.osk.handle_key(code) {
                OskResult::Char(c) if !c.is_control() && text.chars().count() < LABEL_MAX => text.push(c),
                OskResult::Backspace => {
                    text.pop();
                }
                OskResult::Enter => return do_export(ss, &text),
                _ => {}
            }
            ss.backup.dialog = Some(Dialog::Label { text });
            None
        }
        Dialog::Menu { index, mut cursor } => {
            match action {
                Action::Up | Action::Left => step(&mut cursor, MENU.len(), false),
                Action::Down | Action::Right => step(&mut cursor, MENU.len(), true),
                Action::Enter => match cursor {
                    0 => {
                        let info = ss.backup.list.get(index)?.clone();
                        return match backup::plan(&info) {
                            Ok(plan) => {
                                // Start on the button when there is nothing to choose
                                let button = plan.is_empty().then_some(0);
                                ss.backup.dialog = Some(Dialog::Preview { plan, row: 0, button });
                                None
                            }
                            Err(e) => Some(e),
                        };
                    }
                    1 => {
                        ss.backup.dialog = Some(Dialog::ConfirmDelete { index, cursor: 1 });
                        return None;
                    }
                    _ => return None,
                },
                Action::Back => return None,
                _ => {}
            }
            ss.backup.dialog = Some(Dialog::Menu { index, cursor });
            None
        }
        Dialog::ConfirmDelete { index, mut cursor } => {
            match action {
                Action::Left | Action::Up => cursor = 0,
                Action::Right | Action::Down => cursor = 1,
                Action::Enter if cursor == 0 => {
                    let info = ss.backup.list.get(index)?.clone();
                    let result = backup::delete(&info);
                    ss.backup.refresh();
                    ss.right_cursor = ss.right_cursor.min(ss.backup.list.len().saturating_sub(1));
                    return Some(match result {
                        Ok(()) => format!("Deleted {}", info.file_name()),
                        Err(e) => e,
                    });
                }
                Action::Enter | Action::Back => return None,
                _ => {}
            }
            ss.backup.dialog = Some(Dialog::ConfirmDelete { index, cursor });
            None
        }
        Dialog::Preview { mut plan, mut row, mut button } => {
            let picks = checklist(&plan, None).picks;
            let mut message = None;
            match (action, button) {
                (Action::Back, _) => return None,
                (Action::Enter, None) => {
                    if let Some(Some(pick)) = picks.get(row) {
                        plan.toggle(pick);
                    }
                }
                (Action::Enter, Some(0)) => {
                    if plan.is_empty() {
                        return Some("Nothing to import — this device already matches that backup.".into());
                    }
                    if plan.apps().next().is_some() {
                        ss.backup.dialog = Some(Dialog::ConfirmQueue { plan, row, cursor: 0 });
                        return None;
                    }
                    if plan.settings(false).next().is_some() {
                        ss.backup.pending = Some((plan, false));
                        return None;
                    }
                    message = Some("Nothing is ticked. Tick what you want to import first.".into());
                }
                (Action::Enter, Some(_)) => return None,
                (Action::Left, _) | (Action::Right, None) => button = Some(0),
                (Action::Right, Some(_)) => button = Some(1),
                (Action::Up, None) => row = row.saturating_sub(1),
                (Action::Up, Some(_)) if !picks.is_empty() => button = None,
                (Action::Down, None) if row + 1 < picks.len() => row += 1,
                (Action::Down, None) => button = Some(0),
                _ => {}
            }
            ss.backup.dialog = Some(Dialog::Preview { plan, row, button });
            message
        }
        Dialog::ConfirmQueue { plan, row, mut cursor } => {
            let back = queue_buttons(&plan).len() - 1;
            match action {
                Action::Left | Action::Up => step(&mut cursor, back + 1, false),
                Action::Right | Action::Down => step(&mut cursor, back + 1, true),
                Action::Enter if cursor < back => {
                    ss.backup.pending = Some((plan, cursor == 0));
                    return None;
                }
                Action::Enter | Action::Back => {
                    ss.backup.dialog = Some(Dialog::Preview { plan, row, button: None });
                    return None;
                }
                _ => {}
            }
            ss.backup.dialog = Some(Dialog::ConfirmQueue { plan, row, cursor });
            None
        }
    }
}

// ── Touch ────────────────────────────────────────────────────────────────────

/// Point the open dialog at its button (or menu row) `i`, ready for Enter.
pub fn select_button(ss: &mut SettingsState, i: usize) {
    match ss.backup.dialog.as_mut() {
        Some(Dialog::Label { .. }) => {
            // Enter now means "export" rather than "press the key under the cursor"
            ss.backup.osk.hide();
            if i != 0 {
                ss.backup.dialog = None;
            }
        }
        Some(Dialog::Preview { button, .. }) => *button = Some(i),
        Some(
            Dialog::Menu { cursor, .. } | Dialog::ConfirmDelete { cursor, .. } | Dialog::ConfirmQueue { cursor, .. },
        ) => *cursor = i,
        None => {}
    }
}

/// Move to row `i` of the preview, ready for Enter. True if it was selected already.
pub fn select_import_row(ss: &mut SettingsState, i: usize) -> bool {
    let Some(Dialog::Preview { row, button, .. }) = ss.backup.dialog.as_mut() else { return false };
    let was = button.is_none() && *row == i;
    *row = i;
    *button = None;
    was
}

/// Swipe the preview by `rows` lines; `shown` is the part of it on screen. The cursor
/// always gets to another row, even when the line that comes into view is not one.
pub fn scroll_preview(ss: &mut SettingsState, shown: hits::List, rows: i32) {
    let Some(Dialog::Preview { plan, row, .. }) = ss.backup.dialog.as_mut() else { return };
    let Some(line) = shown.cursor_after(rows) else { return };
    let list = checklist(plan, None);
    let last = list.picks.len().saturating_sub(1);
    let next = if rows > 0 {
        list.lines.iter().skip(line).find_map(|(r, _)| *r).unwrap_or(last).max(*row + 1)
    } else {
        list.lines.iter().take(line + 1).rev().find_map(|(r, _)| *r).unwrap_or(0).min(row.saturating_sub(1))
    };
    *row = next.min(last);
}

/// True for the "Restore tuiOS Settings to Default" row.
pub fn resets_everything(row: usize) -> bool {
    matches!(ROWS.get(row), Some(Row::RestoreDefaults))
}

/// Raw keys while a dialog is open: Esc closes it, Space ticks a row of the preview, and
/// typing a label without the on-screen keyboard. None = not handled here; Some(popup) =
/// handled.
pub fn handle_raw(key: KeyEvent, ss: &mut SettingsState) -> Option<Option<String>> {
    if key.code == KeyCode::Esc {
        return Some(handle_dialog(Action::Back, ss));
    }
    if key.code == KeyCode::Char(' ') && matches!(ss.backup.dialog, Some(Dialog::Preview { button: None, .. })) {
        return Some(handle_dialog(Action::Enter, ss));
    }
    let typing = matches!(ss.backup.dialog, Some(Dialog::Label { .. })) && !ss.backup.osk.visible;
    if !typing {
        return None;
    }
    let Some(Dialog::Label { text }) = ss.backup.dialog.as_mut() else { return None };
    match key.code {
        KeyCode::Char(c) if !c.is_control() => {
            if text.chars().count() < LABEL_MAX {
                text.push(c);
            }
            Some(None)
        }
        KeyCode::Backspace => {
            text.pop();
            Some(None)
        }
        KeyCode::Enter => {
            let text = text.clone();
            Some(do_export(ss, &text))
        }
        _ => Some(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::backup::sample_plan;
    use ratatui::{backend::TestBackend, Terminal};

    fn preview() -> SettingsState {
        let mut ss = SettingsState::new();
        ss.backup.dialog = Some(Dialog::Preview { plan: sample_plan(), row: 0, button: None });
        ss
    }

    fn press(ss: &mut SettingsState, actions: &[Action]) -> Option<String> {
        actions.iter().fold(None, |_, action| handle_dialog(*action, ss))
    }

    fn at(ss: &SettingsState) -> usize {
        match &ss.backup.dialog {
            Some(Dialog::Preview { row, .. }) => *row,
            other => panic!("not in the preview: {:?}", other),
        }
    }

    fn screen(ss: &SettingsState, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| render_list(f, f.area(), 0, &ss.backup)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        buffer.content.chunks(width as usize).map(|row| row.iter().map(|c| c.symbol()).collect()).collect()
    }

    fn has(shown: &[String], text: &str) -> bool {
        shown.iter().any(|line| line.contains(text))
    }

    #[test]
    fn only_what_is_ticked_goes_to_the_import() {
        use Action::*;
        let mut ss = preview();
        // Untick everything, then tick Appearance › Accent Color
        press(&mut ss, &[Enter, Down, Down, Down, Down, Enter]);
        let shown = screen(&ss, 80, 30);
        assert!(has(&shown, "[-] Everything (1 of 5)") && has(&shown, "[-] Appearance (1 of 2)"), "{:#?}", shown);
        assert!(has(&shown, "»   [✓] Accent Color: Old → Red") && has(&shown, "[ ] Border Style"), "{:#?}", shown);

        press(&mut ss, &[Right, Enter]);
        assert!(!ss.dialog_open(), "no apps are ticked, so there is nothing more to ask");
        let (plan, queue_apps) = ss.backup.pending.take().unwrap();
        assert_eq!(plan.settings(queue_apps).map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Accent Color"]);
    }

    #[test]
    fn importing_nothing_keeps_the_preview_open() {
        let mut ss = preview();
        let message = press(&mut ss, &[Action::Enter, Action::Right, Action::Enter]);
        assert!(message.unwrap().contains("Nothing is ticked"));
        assert!(ss.dialog_open() && ss.backup.pending.is_none());
    }

    #[test]
    fn settings_only_is_offered_when_there_are_some() {
        use Action::*;
        let mut ss = preview();
        press(&mut ss, &[Right, Enter]);
        assert!(has(&screen(&ss, 80, 30), "[ Settings Only ]"));
        press(&mut ss, &[Back]);
        assert!(has(&screen(&ss, 80, 30), "[✓] Everything (5 of 5)"), "going back keeps the ticks");

        // Untick everything, then tick the hotkey, which brings its app along
        press(&mut ss, &[Enter, Down, Down, Down, Down, Down, Down, Down, Enter, Right, Enter]);
        let shown = screen(&ss, 80, 30);
        assert!(has(&shown, "[ Import & Queue 1 ]") && !has(&shown, "Settings Only"), "{:#?}", shown);
        press(&mut ss, &[Right, Enter]);
        assert!(ss.dialog_open() && ss.backup.pending.is_none(), "the second button is Back");
    }

    #[test]
    fn swipes_and_taps_reach_every_row() {
        let last = checklist(&sample_plan(), None).picks.len() - 1;
        for (width, height) in [(1, 1), (20, 5), (45, 9)] {
            let mut ss = preview();
            for rows in [1, -1, 3, -3] {
                for _ in 0..40 {
                    hits::begin(true);
                    let shown = screen(&ss, width, height);
                    if let Some(y) = shown.iter().position(|line| line.contains('»')) {
                        assert_eq!(hits::tap_at(3, y as u16).map(|h| h.target), Some(Target::ImportRow(at(&ss))));
                    }
                    let Some(Scroll::ImportPreview(list)) = hits::scroll_at(0, 0) else { panic!("can't be swiped") };
                    scroll_preview(&mut ss, list, rows);
                }
                assert_eq!(at(&ss) == last, rows > 0, "{}x{}: stuck on {}", width, height, at(&ss));
            }
        }
        hits::begin(false);
    }
}
