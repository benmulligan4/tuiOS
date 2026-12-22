/// Developer settings — developer mode, and what it unlocks: branches and updates, app
/// approvals and names, the default settings, the settings inspector and crash reports.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    layout::{Constraint, Layout, Margin, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph},
    Frame,
};

use super::backup::{buttons, dim, hit_buttons, popup, render_text_prompt, row_style, TextPrompt};
use crate::app_store::page::wrap_text;
use crate::settings::backup;
use crate::settings::branches::{self, Branch, Checkout, Job, Outcome, QuietCheck, Task};
use crate::settings::developer::{self, AppRow, Difference, SavePlan};
use crate::settings::page::SettingsAction;
use crate::settings::persistence;
use crate::settings::state::{SettingsState, SubPage};
use crate::touch::hits::{self, List, Scroll};
use crate::tuios::models::Action;
use crate::utilities::crash::{self, CrashReport};
use crate::utilities::onscreen_keyboard::{OnScreenKeyboard, OskResult};

const NAME_MAX: usize = 32;

#[derive(Debug, Clone)]
pub enum Dialog {
    Ask { title: String, text: Vec<String>, buttons: Vec<&'static str>, cursor: usize, scroll: usize, ask: Ask },
    Rename { app: AppRow, text: String },
}

/// What the first button does, unless noted.
#[derive(Debug, Clone)]
pub enum Ask {
    Switch(Branch),
    SaveDefaults(SavePlan),
    RestoreDefaults,
    RestoreFactory,
    Reset(Difference),
    /// Close, Delete.
    Crash(PathBuf),
    Note,
}

#[derive(Debug, Clone)]
struct Ready {
    exe: PathBuf,
    branch: String,
}

#[derive(Debug, Clone)]
pub struct DevUi {
    pub dialog: Option<Dialog>,
    osk: OnScreenKeyboard,
    apps: Vec<AppRow>,
    /// None = tuiOS isn't running from a git clone.
    checkout: Option<Checkout>,
    branches: Vec<Branch>,
    /// Looking for closed and new branches since the page was opened.
    check: Option<QuietCheck>,
    differences: Vec<Difference>,
    crashes: Vec<CrashReport>,
    pub job: Option<Job>,
    /// A finished build waiting for a restart.
    ready: Option<Ready>,
    /// The item on each line of the list, as last drawn.
    line_items: Vec<Option<usize>>,
}

impl DevUi {
    pub fn new() -> Self {
        Self {
            dialog: None,
            osk: OnScreenKeyboard::new(),
            apps: Vec::new(),
            checkout: None,
            branches: Vec::new(),
            check: None,
            differences: Vec::new(),
            crashes: Vec::new(),
            job: None,
            ready: None,
            line_items: Vec::new(),
        }
    }

    fn busy(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.is_running())
    }

    /// The result of the background job, once.
    pub fn poll(&self) -> Option<Outcome> {
        self.job.as_ref()?.take_outcome()
    }

    /// The program a restart should switch to.
    pub fn take_ready(&mut self) -> Option<PathBuf> {
        self.ready.take().map(|r| r.exe).filter(|exe| exe.exists())
    }

    fn refresh_branches(&mut self) {
        self.checkout = branches::current();
        self.branches = branches::list();
    }
}

// ── Rows ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
enum Row {
    Mode,
    Update,
    Branches,
    Approvals,
    Rename,
    SaveDefaults,
    RestoreDefaults,
    RestoreFactory,
    Inspector,
    Crashes,
}

/// Rows under their headings. Everything but the switch is hidden while developer mode is off.
fn groups(on: bool) -> Vec<(&'static str, Vec<Row>)> {
    let mut out = vec![("", vec![Row::Mode])];
    if on {
        out.push(("Code", vec![Row::Update, Row::Branches]));
        out.push(("Apps", vec![Row::Approvals, Row::Rename]));
        out.push(("Default settings", vec![Row::SaveDefaults, Row::RestoreDefaults, Row::RestoreFactory]));
        out.push(("Diagnostics", vec![Row::Inspector, Row::Crashes]));
    }
    out
}

fn rows() -> Vec<Row> {
    groups(developer::enabled()).into_iter().flat_map(|(_, rows)| rows).collect()
}

fn row_text(row: Row) -> (&'static str, &'static str) {
    match row {
        Row::Mode => ("Developer Mode", "Unlocks the tools below. Turning it off hides them but keeps what you changed."),
        Row::Update => ("Update & Run Latest", "Pull the latest code for this branch, build it and restart. Does nothing if you're up to date."),
        Row::Branches => ("Branches & Updates ›", "Switch to another branch: tuiOS builds it, then restarts on it."),
        Row::Approvals => ("tuiOS Approved Apps ›", "Choose which apps the App Store marks as tuiOS approved."),
        Row::Rename => ("Rename Apps ›", "Show an app under another name on this device."),
        Row::SaveDefaults => ("Save My Settings as the Defaults", "What new installs start with and Restore goes back to. Shows what will change first."),
        Row::RestoreDefaults => ("Restore the Defaults", "Put every setting back to the saved defaults. Your settings are backed up first."),
        Row::RestoreFactory => ("Restore the Factory Defaults", "Use the defaults built into the code instead. Your settings are backed up first."),
        Row::Inspector => ("Settings Inspector ›", "See every setting that differs from the defaults, and reset them one at a time."),
        Row::Crashes => ("Crash Reports ›", "What happened each time tuiOS crashed."),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BranchRow {
    Cancel,
    Restart,
    Update,
    Fetch,
    Branch(usize),
}

fn branch_rows(ui: &DevUi) -> Vec<BranchRow> {
    if ui.checkout.is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if ui.busy() {
        out.push(BranchRow::Cancel);
    } else {
        if ui.ready.is_some() {
            out.push(BranchRow::Restart);
        }
        out.extend([BranchRow::Update, BranchRow::Fetch]);
    }
    out.extend((0..ui.branches.len()).map(BranchRow::Branch));
    out
}

pub fn item_count(ss: &SettingsState) -> usize {
    match ss.subpage {
        Some(SubPage::DevBranches) => branch_rows(&ss.dev).len(),
        Some(SubPage::DevApprovals) => approvals(&ss.dev).count(),
        Some(SubPage::DevRename) => ss.dev.apps.len(),
        Some(SubPage::DevInspector) => ss.dev.differences.len(),
        Some(SubPage::DevCrashes) => ss.dev.crashes.len(),
        _ => rows().len(),
    }
}

/// Apps that ship with tuiOS are always approved, so they aren't offered.
fn approvals(ui: &DevUi) -> impl Iterator<Item = &AppRow> {
    ui.apps.iter().filter(|a| !a.builtin)
}

// ── Rendering ────────────────────────────────────────────────────────────────

type ListLine = (Option<usize>, Line<'static>);

fn note(text: impl Into<String>) -> ListLine {
    (None, Line::from(Span::styled(format!("    {}", text.into()), dim())))
}

fn blank() -> ListLine {
    (None, Line::default())
}

fn fit(text: &str, width: usize) -> String {
    let mut out: String = text.chars().take(width).collect();
    if text.chars().count() > width && width > 0 {
        out.pop();
        out.push('…');
    }
    format!("{:<width$}", out)
}

/// "  » name      detail"
fn item(i: usize, cursor: usize, name: &str, name_w: usize, detail: &str, detail_style: Style) -> ListLine {
    let selected = i == cursor;
    let prefix = if selected { "  » " } else { "    " };
    let spans = vec![
        Span::styled(format!("{}{}", prefix, fit(name, name_w)), row_style(selected)),
        Span::styled(format!("  {}", detail), if selected { row_style(true) } else { detail_style }),
    ];
    (Some(i), Line::from(spans))
}

pub fn render(frame: &mut Frame, area: Rect, cursor: usize, ss: &mut SettingsState) {
    let ui = &mut ss.dev;
    let (list_area, output_area) = match (&ss.subpage, &ui.job) {
        (Some(SubPage::DevBranches), Some(_)) => {
            let [list, output] = Layout::vertical([Constraint::Fill(1), Constraint::Percentage(45)]).areas(area);
            (list, Some(output))
        }
        _ => (area, None),
    };
    let name_w = (area.width as usize).saturating_sub(8).min(34);
    let lines = match ss.subpage {
        Some(SubPage::DevBranches) => branch_lines(ui, cursor, name_w, area.width),
        Some(SubPage::DevApprovals) => approval_lines(ui, cursor, name_w),
        Some(SubPage::DevRename) => rename_lines(ui, cursor, name_w),
        Some(SubPage::DevInspector) => inspector_lines(ui, cursor, name_w),
        Some(SubPage::DevCrashes) => crash_lines(ui, cursor),
        _ => main_lines(cursor, area.width),
    };
    ui.line_items = lines.iter().map(|(i, _)| *i).collect();
    draw_list(frame, list_area, lines, cursor);
    if let (Some(area), Some(job)) = (output_area, &ui.job) {
        render_output(frame, area, job);
    }
    render_dialog(frame, area, ui);
}

/// Draw the lines, scrolled so the selected item stays on screen.
fn draw_list(frame: &mut Frame, area: Rect, lines: Vec<ListLine>, cursor: usize) {
    let visible = (area.height as usize).max(1);
    let selected = lines.iter().position(|(i, _)| *i == Some(cursor)).unwrap_or(0);
    let first = selected.saturating_sub(visible - 1);
    hits::scroll(area, Scroll::Developer(List { first, visible, total: lines.len() }));
    let mut shown = Vec::new();
    for (item, line) in lines.into_iter().skip(first).take(visible) {
        if let Some(i) = item {
            super::hit_row(area, shown.len(), i, None);
        }
        shown.push(line);
    }
    frame.render_widget(Paragraph::new(shown), area);
}

fn main_lines(cursor: usize, width: u16) -> Vec<ListLine> {
    let on = developer::enabled();
    let mut lines = Vec::new();
    let mut i = 0;
    for (heading, rows) in groups(on) {
        if !heading.is_empty() {
            lines.push((None, Line::from(Span::styled(format!("  {}", heading), Style::default().fg(Color::Cyan)))));
        }
        for row in rows {
            let detail = match row {
                Row::Mode if on => "On",
                Row::Mode => "Off",
                _ => "",
            };
            lines.push(item(i, cursor, row_text(row).0, 34, detail, Style::default().fg(Color::White)));
            i += 1;
        }
    }
    lines.push(blank());
    if let Some(row) = rows().get(cursor) {
        lines.extend(wrap_text(row_text(*row).1, (width as usize).saturating_sub(6).max(10)).into_iter().map(note));
    }
    lines
}

fn branch_lines(ui: &DevUi, cursor: usize, name_w: usize, width: u16) -> Vec<ListLine> {
    let Some(here) = &ui.checkout else {
        return vec![
            note("tuiOS isn't running from a git clone here, so there are no"),
            note("branches to switch between and nothing to update."),
        ];
    };
    let branch = if here.branch == "HEAD" { "none" } else { &here.branch };
    let checking = if ui.check.is_some() { " · checking GitHub…" } else { "" };
    let mut lines = vec![note(format!("On {} at {}{}", branch, here.short(), checking))];
    if let Some(running) = branches::running().filter(|r| *r != here) {
        lines.push(note(format!("tuiOS was started from {} at {}", running.branch, running.short())));
    }
    lines.push(blank());

    let mut branch_heading = false;
    // Long names often differ only at the end, so give them the room they need
    let longest = ui.branches.iter().map(|b| b.name.chars().count()).max().unwrap_or(0);
    let branch_w = longest.clamp(name_w, (width as usize).saturating_sub(40).max(name_w));
    for (i, row) in branch_rows(ui).into_iter().enumerate() {
        if matches!(row, BranchRow::Branch(_)) && !branch_heading {
            branch_heading = true;
            lines.push(blank());
        }
        lines.push(match row {
            BranchRow::Cancel => {
                let what = ui.job.as_ref().map(|j| j.task.label()).unwrap_or_default();
                item(i, cursor, "Cancel", 6, &what, Style::default().fg(Color::Yellow))
            }
            BranchRow::Restart => {
                let branch = ui.ready.as_ref().map(|r| r.branch.as_str()).unwrap_or_default();
                item(i, cursor, "Restart to Run the New Build", name_w, branch, Style::default().fg(Color::Green))
            }
            BranchRow::Update => item(i, cursor, "Update & Run Latest", name_w, "", dim()),
            BranchRow::Fetch => item(i, cursor, "Check GitHub for Changes", name_w, "", dim()),
            BranchRow::Branch(b) => {
                let b = &ui.branches[b];
                let mut detail = vec![b.age.as_str()];
                if b.current {
                    detail.insert(0, "current");
                }
                if b.remote_only {
                    detail.push("on GitHub");
                }
                if b.local_only {
                    detail.push("only on this device");
                }
                if !b.track.is_empty() {
                    detail.push(&b.track);
                }
                let style = if b.current { Style::default().fg(Color::Green) } else { dim() };
                item(i, cursor, &b.name, branch_w, &detail.join(" · "), style)
            }
        });
    }
    lines
}

fn approval_lines(ui: &DevUi, cursor: usize, name_w: usize) -> Vec<ListLine> {
    let count = approvals(ui).filter(|a| a.approved).count();
    let mut lines: Vec<ListLine> = approvals(ui)
        .enumerate()
        .map(|(i, app)| {
            let name = format!("[{}] {}", if app.approved { "✓" } else { " " }, app.label);
            let style = if app.approved { Style::default().fg(Color::Green) } else { dim() };
            item(i, cursor, &name, name_w, &app.category, style)
        })
        .collect();
    lines.splice(0..0, [note(format!("{} approved. Enter changes the selected app.", count)), blank()]);
    lines.extend([blank(), note("Saved in config/registered-apps.json. Commit it to share the change.")]);
    lines
}

fn rename_lines(ui: &DevUi, cursor: usize, name_w: usize) -> Vec<ListLine> {
    let mut lines = vec![note("Enter renames the selected app, on this device only."), blank()];
    lines.extend(ui.apps.iter().enumerate().map(|(i, app)| {
        if app.label == app.original {
            item(i, cursor, &app.label, name_w, "", dim())
        } else {
            item(i, cursor, &app.label, name_w, &format!("was {}", app.original), Style::default().fg(Color::Yellow))
        }
    }));
    lines
}

fn inspector_lines(ui: &DevUi, cursor: usize, name_w: usize) -> Vec<ListLine> {
    if ui.differences.is_empty() {
        return vec![note("Every setting is at its default.")];
    }
    let mut lines = vec![note("Enter puts the selected setting back to its default."), blank()];
    lines.extend(ui.differences.iter().enumerate().map(|(i, d)| {
        let detail = format!("{}  (default {})", d.now, d.normal);
        item(i, cursor, &d.name, name_w.max(30), &detail, Style::default().fg(Color::Yellow))
    }));
    lines
}

fn crash_lines(ui: &DevUi, cursor: usize) -> Vec<ListLine> {
    if ui.crashes.is_empty() {
        return vec![note("tuiOS hasn't crashed since crash reports were added.")];
    }
    let mut lines = vec![note("Saved in logs/crashes. Enter opens the selected report."), blank()];
    lines.extend(
        ui.crashes.iter().enumerate().map(|(i, c)| item(i, cursor, &c.when, 19, &c.message, Style::default().fg(Color::Red))),
    );
    lines
}

fn render_output(frame: &mut Frame, area: Rect, job: &Job) {
    let (title, colour) = match (job.is_running(), job.cancelling()) {
        (true, true) => (format!(" Cancelling… {} ", job.elapsed()), Color::Yellow),
        (true, false) => (format!(" {}… {} ", job.task.label(), job.elapsed()), Color::Cyan),
        _ => (" Output (full log: logs/developer.log) ".to_string(), Color::DarkGray),
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(title)
        .style(Style::default().fg(colour));
    let inner = block.inner(area).inner(Margin { horizontal: 1, vertical: 0 });
    frame.render_widget(block, area);
    let lines: Vec<Line> = job
        .tail(inner.height as usize)
        .into_iter()
        .map(|l| {
            let colour = if l.starts_with("error") || l.starts_with('✗') { Color::Red } else { Color::Gray };
            Line::from(Span::styled(l, Style::default().fg(colour)))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_dialog(frame: &mut Frame, area: Rect, ui: &mut DevUi) {
    match ui.dialog.as_mut() {
        Some(Dialog::Ask { title, text, buttons: labels, cursor, scroll, ask }) => {
            let wide = matches!(ask, Ask::Crash(_) | Ask::SaveDefaults(_));
            let width = if wide { area.width } else { 64.min(area.width) };
            let wrapped: Vec<String> = text
                .iter()
                .flat_map(|l| if l.is_empty() { vec![String::new()] } else { wrap_text(l, (width as usize).saturating_sub(4).max(10)) })
                .collect();
            // Border, blank line and buttons
            let room = (area.height as usize).saturating_sub(4).max(1);
            let most = wrapped.len().saturating_sub(room);
            *scroll = (*scroll).min(most);
            let mut lines: Vec<Line> = wrapped
                .into_iter()
                .skip(*scroll)
                .take(room)
                .map(|l| Line::from(Span::styled(l, Style::default().fg(Color::White))))
                .collect();
            lines.push(if most > 0 {
                Line::from(Span::styled("↑↓ scroll · ←→ choose · Enter confirm", dim()))
            } else {
                Line::default()
            });
            lines.push(buttons(labels, *cursor));
            let last = lines.len() - 1;
            let row = lines[last].clone();
            let inner = popup(frame, area, &format!(" {} ", title), lines, width, Color::Cyan);
            hits::scroll(inner, Scroll::SettingsDialog);
            hit_buttons(inner, last, &row);
        }
        Some(Dialog::Rename { app, text }) => {
            let label = format!("New name for {} (empty for its own name):", app.original);
            let words = TextPrompt { title: " Rename App ", label: &label, action: "Rename" };
            render_text_prompt(frame, area, words, text, &ui.osk);
        }
        None => {}
    }
}

// ── Actions ──────────────────────────────────────────────────────────────────

fn ask(title: &str, text: Vec<String>, buttons: &[&'static str], ask: Ask) -> Option<Dialog> {
    Some(Dialog::Ask { title: title.into(), text, buttons: buttons.to_vec(), cursor: 0, scroll: 0, ask })
}

/// The same, starting on the second button (Cancel).
fn ask_carefully(title: &str, text: Vec<String>, buttons: &[&'static str], what: Ask) -> Option<Dialog> {
    let mut dialog = ask(title, text, buttons, what);
    if let Some(Dialog::Ask { cursor, .. }) = &mut dialog {
        *cursor = 1;
    }
    dialog
}

fn open(ss: &mut SettingsState, sub: SubPage) {
    match sub {
        SubPage::DevBranches => ss.dev.refresh_branches(),
        SubPage::DevApprovals | SubPage::DevRename => ss.dev.apps = developer::apps(),
        SubPage::DevInspector => ss.dev.differences = developer::differences(),
        SubPage::DevCrashes => ss.dev.crashes = crash::list(),
        _ => {}
    }
    ss.subpage = Some(sub);
    ss.right_cursor = 0;
    ss.editing_setting = false;
}

fn start(ss: &mut SettingsState, task: Task) -> SettingsAction {
    if ss.dev.busy() {
        return SettingsAction::ShowPopup("Wait for the current job to finish, or cancel it first.".into());
    }
    ss.dev.ready = None;
    ss.dev.job = Some(Job::start(task));
    // The rows above the branches have just been replaced by Cancel
    ss.right_cursor = 0;
    SettingsAction::None
}

pub fn handle_enter(ss: &mut SettingsState) -> SettingsAction {
    let cursor = ss.right_cursor;
    match ss.subpage {
        None => match rows().get(cursor) {
            Some(row) => return enter_row(ss, *row),
            None => return SettingsAction::None,
        },
        Some(SubPage::DevBranches) => match branch_rows(&ss.dev).get(cursor) {
            Some(BranchRow::Cancel) => {
                if let Some(job) = &ss.dev.job {
                    job.cancel();
                }
            }
            Some(BranchRow::Restart) => return SettingsAction::Restart,
            Some(BranchRow::Update) => return start(ss, Task::Update),
            Some(BranchRow::Fetch) => return start(ss, Task::Fetch),
            Some(BranchRow::Branch(i)) => {
                let branch = ss.dev.branches[*i].clone();
                if ss.dev.busy() {
                    return SettingsAction::ShowPopup("Wait for the current job to finish, or cancel it first.".into());
                }
                if branch.current {
                    return SettingsAction::ShowPopup("You're already on that branch. Use Update & Run Latest to refresh it.".into());
                }
                let text = vec![
                    format!("Switch to {}?", branch.name),
                    String::new(),
                    "tuiOS builds it first and keeps running meanwhile, then restarts on it. If the build fails, you stay on this branch.".into(),
                ];
                ss.dev.dialog = ask("Switch Branch", text, &["Switch & Run", "Cancel"], Ask::Switch(branch));
            }
            None => {}
        },
        Some(SubPage::DevApprovals) => {
            let Some(key) = approvals(&ss.dev).nth(cursor).map(|a| a.key.clone()) else { return SettingsAction::None };
            let changed = developer::toggle_approved(&key);
            ss.dev.apps = developer::apps();
            return match changed {
                Some(_) => SettingsAction::ReloadApps,
                None => SettingsAction::ShowPopup("That app is no longer in the App Store.".into()),
            };
        }
        Some(SubPage::DevRename) => {
            let Some(app) = ss.dev.apps.get(cursor).cloned() else { return SettingsAction::None };
            if persistence::get_bool(&persistence::load(), "utilities.onscreen_keyboard_enabled", false) {
                ss.dev.osk.show();
            } else {
                ss.dev.osk.hide();
            }
            ss.dev.dialog = Some(Dialog::Rename { text: app.label.clone(), app });
        }
        Some(SubPage::DevInspector) => {
            let Some(d) = ss.dev.differences.get(cursor).cloned() else { return SettingsAction::None };
            let text = vec![d.name.clone(), String::new(), format!("{} → {}", d.now, d.normal)];
            ss.dev.dialog = ask("Reset to Default", text, &["Reset", "Cancel"], Ask::Reset(d));
        }
        Some(SubPage::DevCrashes) => {
            let Some(report) = ss.dev.crashes.get(cursor) else { return SettingsAction::None };
            let text = std::fs::read_to_string(&report.path).unwrap_or_else(|e| format!("Could not read the report: {}", e));
            let lines = text.lines().map(|l| l.replace('\t', "    ")).collect();
            ss.dev.dialog = ask("Crash Report", lines, &["Close", "Delete"], Ask::Crash(report.path.clone()));
        }
        Some(_) => {}
    }
    SettingsAction::None
}

fn enter_row(ss: &mut SettingsState, row: Row) -> SettingsAction {
    match row {
        Row::Mode => {
            let on = developer::enabled();
            if on && ss.dev.busy() {
                return SettingsAction::ShowPopup("A branch is still being built. Wait for it, or cancel it first.".into());
            }
            developer::set_enabled(!on);
        }
        Row::Update => {
            open(ss, SubPage::DevBranches);
            if ss.dev.checkout.is_some() {
                return start(ss, Task::Update);
            }
        }
        Row::Branches => {
            open(ss, SubPage::DevBranches);
            if ss.dev.checkout.is_some() && !ss.dev.busy() && ss.dev.check.is_none() {
                ss.dev.check = Some(QuietCheck::start());
            }
        }
        Row::Approvals => open(ss, SubPage::DevApprovals),
        Row::Rename => open(ss, SubPage::DevRename),
        Row::Inspector => open(ss, SubPage::DevInspector),
        Row::Crashes => open(ss, SubPage::DevCrashes),
        Row::SaveDefaults => {
            let plan = developer::plan_save();
            if plan.changes.is_empty() {
                return SettingsAction::ShowPopup("Your settings already match the defaults, so there is nothing to save.".into());
            }
            let mut text = vec![
                "These become the defaults for everyone who gets tuiOS from this repository, once you commit config/default-settings.json:".into(),
                String::new(),
            ];
            text.extend(plan.changes.iter().map(|(name, old, new)| format!("• {}: {} → {}", name, old, new)));
            if !plan.left_out.is_empty() {
                text.extend([String::new(), "Left out, because they only suit you or this device:".into()]);
                text.extend(plan.left_out.iter().map(|name| format!("• {}", name)));
            }
            ss.dev.dialog = ask("Save as the Defaults", text, &["Save", "Cancel"], Ask::SaveDefaults(plan));
        }
        Row::RestoreDefaults => {
            let text = vec!["Put every setting back to the saved defaults? Your settings are backed up first.".into()];
            ss.dev.dialog = ask_carefully("Restore the Defaults", text, &["Restore", "Cancel"], Ask::RestoreDefaults);
        }
        Row::RestoreFactory => {
            let text = vec![
                "Put every setting back to the defaults built into the code? Your settings are backed up first.".into(),
                String::new(),
                "The saved defaults stay as they are.".into(),
            ];
            ss.dev.dialog = ask_carefully("Restore the Factory Defaults", text, &["Restore", "Cancel"], Ask::RestoreFactory);
        }
    }
    SettingsAction::None
}

/// Button `button` of an Ask dialog was pressed.
fn answer(ss: &mut SettingsState, what: Ask, button: usize) -> SettingsAction {
    if let Ask::Crash(path) = &what {
        if button == 1 {
            let deleted = std::fs::remove_file(path);
            ss.dev.crashes = crash::list();
            ss.right_cursor = ss.right_cursor.min(ss.dev.crashes.len().saturating_sub(1));
            return SettingsAction::ShowPopup(match deleted {
                Ok(()) => "Crash report deleted".into(),
                Err(e) => format!("Could not delete the report: {}", e),
            });
        }
        return SettingsAction::None;
    }
    if button != 0 {
        return SettingsAction::None;
    }
    let restored = |result: Result<String, String>| match result {
        Ok(message) => SettingsAction::Reload(message),
        Err(e) => SettingsAction::ShowPopup(e),
    };
    match what {
        Ask::Switch(branch) => start(ss, Task::Switch { branch: branch.name, remote_only: branch.remote_only }),
        Ask::SaveDefaults(plan) => {
            SettingsAction::ShowPopup(developer::save_defaults(&plan).unwrap_or_else(|e| e))
        }
        Ask::RestoreDefaults => restored(backup::restore_defaults()),
        Ask::RestoreFactory => restored(backup::restore_factory()),
        Ask::Reset(difference) => {
            let message = developer::reset(&difference);
            ss.dev.differences = developer::differences();
            ss.right_cursor = ss.right_cursor.min(ss.dev.differences.len().saturating_sub(1));
            SettingsAction::Reload(message)
        }
        Ask::Crash(_) | Ask::Note => SettingsAction::None,
    }
}

/// Once the check started by opening the branch list is done, show what it found.
pub fn finish_check(ss: &mut SettingsState) {
    if ss.dev.check.as_ref().is_some_and(|c| c.is_done()) {
        ss.dev.check = None;
        let branches = branches::list();
        update_branches(ss, branches);
    }
}

/// Replace the branch list, keeping the same branch selected.
fn update_branches(ss: &mut SettingsState, branches: Vec<Branch>) {
    let selected = match branch_rows(&ss.dev).get(ss.right_cursor) {
        Some(BranchRow::Branch(i)) => Some(ss.dev.branches[*i].name.clone()),
        _ => None,
    };
    ss.dev.branches = branches;
    if ss.subpage != Some(SubPage::DevBranches) {
        return;
    }
    let rows = branch_rows(&ss.dev);
    let same = |row: &BranchRow| matches!(row, BranchRow::Branch(i) if Some(&ss.dev.branches[*i].name) == selected.as_ref());
    let cursor = rows.iter().position(same).unwrap_or(ss.right_cursor.min(rows.len().saturating_sub(1)));
    ss.right_cursor = cursor;
}

/// A background job ended. `watching` = the user is here and nothing else is in progress, so
/// a new build can take over straight away. Returns a message and whether to restart now.
pub fn finish(ss: &mut SettingsState, outcome: Outcome, watching: bool) -> (Option<String>, bool) {
    ss.dev.refresh_branches();
    if ss.dev.job.as_ref().is_some_and(|j| j.tail(1).is_empty()) {
        ss.dev.job = None;
    }
    ss.right_cursor = if ss.subpage == Some(SubPage::DevBranches) { 0 } else { ss.right_cursor };
    match outcome {
        Outcome::Fetched => (Some("The branch list is up to date".into()), false),
        Outcome::UpToDate(branch) => (Some(format!("{} is already up to date", branch)), false),
        Outcome::Cancelled => (Some("Cancelled. Nothing changed.".into()), false),
        Outcome::Failed(why) => (Some(why), false),
        Outcome::Ready { exe, branch } => {
            let message = format!("{} is built. Restart tuiOS to run it.", branch);
            ss.dev.ready = Some(Ready { exe, branch });
            if watching { (None, true) } else { (Some(message), false) }
        }
        Outcome::Blocked(files) => {
            if !watching {
                return (Some("Commit your changes before switching or updating.".into()), false);
            }
            let mut text = vec!["Commit these changes first, then try again:".into(), String::new()];
            text.extend(files.iter().map(|f| format!("• {}", f)));
            ss.dev.dialog = ask("Uncommitted Changes", text, &["OK"], Ask::Note);
            (None, false)
        }
    }
}

// ── Dialog keys ──────────────────────────────────────────────────────────────

fn finish_rename(ss: &mut SettingsState, app: &AppRow, text: &str) -> SettingsAction {
    ss.dev.osk.hide();
    ss.dev.dialog = None;
    let message = developer::rename(app, text);
    ss.dev.apps = developer::apps();
    // The list is in name order, so follow the app to its new place
    ss.right_cursor = ss.dev.apps.iter().position(|a| a.key == app.key).unwrap_or(0);
    SettingsAction::Reload(message)
}

pub fn handle_dialog(action: Action, ss: &mut SettingsState) -> SettingsAction {
    match ss.dev.dialog.take() {
        Some(Dialog::Ask { title, text, buttons, mut cursor, mut scroll, ask }) => {
            match action {
                Action::Left => cursor = cursor.saturating_sub(1),
                Action::Right => cursor = (cursor + 1).min(buttons.len() - 1),
                Action::Up => scroll = scroll.saturating_sub(1),
                // Clamped when drawn, where the height is known
                Action::Down => scroll += 1,
                Action::Enter => return answer(ss, ask, cursor),
                Action::Back => return SettingsAction::None,
                _ => {}
            }
            ss.dev.dialog = Some(Dialog::Ask { title, text, buttons, cursor, scroll, ask });
        }
        Some(Dialog::Rename { app, mut text }) => {
            if action == Action::Back {
                ss.dev.osk.hide();
                return SettingsAction::None;
            }
            if !ss.dev.osk.visible {
                if action == Action::Enter {
                    return finish_rename(ss, &app, &text);
                }
            } else if let Some(key) = crate::tuios::input_handler::action_to_key_name(action) {
                match ss.dev.osk.handle_key(key) {
                    OskResult::Char(c) if !c.is_control() && text.chars().count() < NAME_MAX => text.push(c),
                    OskResult::Backspace => {
                        text.pop();
                    }
                    OskResult::Enter => return finish_rename(ss, &app, &text),
                    _ => {}
                }
            }
            ss.dev.dialog = Some(Dialog::Rename { app, text });
        }
        None => {}
    }
    SettingsAction::None
}

/// Raw keys while a dialog is open. None = let the normal key handling have it.
pub fn handle_raw(key: KeyEvent, ss: &mut SettingsState) -> Option<SettingsAction> {
    if key.code == KeyCode::Esc {
        return Some(handle_dialog(Action::Back, ss));
    }
    if ss.dev.osk.visible {
        return None;
    }
    let Some(Dialog::Rename { app, text }) = ss.dev.dialog.as_mut() else { return None };
    match key.code {
        KeyCode::Char(c) if !c.is_control() && text.chars().count() < NAME_MAX => text.push(c),
        KeyCode::Backspace => {
            text.pop();
        }
        KeyCode::Enter => {
            let (app, text) = (app.clone(), text.clone());
            return Some(finish_rename(ss, &app, &text));
        }
        _ => {}
    }
    Some(SettingsAction::None)
}

// ── Touch ────────────────────────────────────────────────────────────────────

pub fn select_button(ss: &mut SettingsState, i: usize) {
    match ss.dev.dialog.as_mut() {
        Some(Dialog::Ask { cursor, .. }) => *cursor = i,
        Some(Dialog::Rename { .. }) => {
            // Enter now means "rename" rather than "press the key under the cursor"
            ss.dev.osk.hide();
            if i != 0 {
                ss.dev.dialog = None;
            }
        }
        None => {}
    }
}

pub fn scroll_dialog(ss: &mut SettingsState, rows: isize) {
    if let Some(Dialog::Ask { scroll, .. }) = ss.dev.dialog.as_mut() {
        *scroll = scroll.saturating_add_signed(rows);
    }
}

/// Select the item on a line of the list, or the nearest one above it.
pub fn select_line(ss: &mut SettingsState, line: usize) {
    let items = &ss.dev.line_items;
    let upto = &items[..items.len().min(line + 1)];
    if let Some(i) = upto.iter().rev().flatten().next() {
        ss.right_cursor = *i;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::state::SettingsCategory;
    use ratatui::{backend::TestBackend, Terminal};

    fn screen(ss: &mut SettingsState, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let cursor = ss.right_cursor;
        terminal.draw(|f| render(f, f.area(), cursor, ss)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        buffer.content.chunks(width as usize).map(|row| row.iter().map(|c| c.symbol()).collect::<String>() + "\n").collect()
    }

    fn app(key: &str, approved: bool) -> AppRow {
        AppRow {
            key: key.into(),
            label: key.into(),
            original: key.into(),
            category: "Games".into(),
            approved,
            builtin: false,
        }
    }

    fn state(sub: SubPage) -> SettingsState {
        let mut ss = SettingsState::new();
        ss.category_cursor = SettingsCategory::ALL.iter().position(|c| *c == SettingsCategory::Developer).unwrap();
        ss.in_right_pane = true;
        ss.subpage = Some(sub);
        ss
    }

    #[test]
    fn long_lists_scroll_to_the_selected_app() {
        let mut ss = state(SubPage::DevApprovals);
        ss.dev.apps = (0..40).map(|i| app(&format!("app-{:02}", i), i == 39)).collect();
        assert!(screen(&mut ss, 70, 12).contains("app-00"));
        ss.right_cursor = 39;
        let shown = screen(&mut ss, 70, 12);
        assert!(shown.contains("» [✓] app-39") && !shown.contains("app-00"));
        // A swipe lands on an item even when the line it reaches is a heading or a note
        select_line(&mut ss, 41);
        assert_eq!(ss.right_cursor, 39);
        select_line(&mut ss, 5);
        assert_eq!(ss.right_cursor, 3);
    }

    #[test]
    fn a_finished_build_only_takes_over_while_you_are_watching() {
        let built = || Outcome::Ready { exe: "program".into(), branch: "feature".into() };
        let mut ss = state(SubPage::DevBranches);
        assert_eq!(finish(&mut ss, built(), true), (None, true));
        let (message, restart) = finish(&mut ss, built(), false);
        assert!(!restart && message.unwrap().contains("Restart"));
        assert_eq!(branch_rows(&ss.dev).first(), Some(&BranchRow::Restart));
    }

    #[test]
    fn the_selected_branch_stays_selected_when_closed_ones_go() {
        let branch = |name: &str| Branch {
            name: name.into(),
            current: false,
            remote_only: false,
            local_only: false,
            age: "today".into(),
            track: String::new(),
        };
        let mut ss = state(SubPage::DevBranches);
        ss.dev.checkout = Some(Checkout { branch: "main".into(), commit: "0123456789".into() });
        ss.dev.branches = vec![branch("main"), branch("closed"), branch("wanted")];
        // After Update and Check GitHub
        ss.right_cursor = 4;
        update_branches(&mut ss, vec![branch("main"), branch("wanted")]);
        assert_eq!(ss.right_cursor, 3);
        update_branches(&mut ss, vec![branch("main")]);
        assert_eq!(ss.right_cursor, 2, "the selected branch was closed too");
    }

    #[test]
    fn uncommitted_files_are_listed() {
        let mut ss = state(SubPage::DevBranches);
        finish(&mut ss, Outcome::Blocked(vec!["config/registered-apps.json".into()]), true);
        assert!(screen(&mut ss, 80, 20).contains("config/registered-apps.json"));
        handle_dialog(Action::Enter, &mut ss);
        assert!(!ss.dialog_open());
    }

    #[test]
    fn every_page_and_dialog_draws_at_any_size() {
        for sub in [SubPage::DevBranches, SubPage::DevApprovals, SubPage::DevRename, SubPage::DevInspector, SubPage::DevCrashes] {
            for (width, height) in [(1, 1), (20, 5), (45, 12), (120, 40)] {
                let mut ss = state(sub);
                ss.dev.apps = vec![app("one", true)];
                screen(&mut ss, width, height);
                ss.dev.dialog = ask("Title", vec!["word ".repeat(200)], &["OK", "Cancel"], Ask::Note);
                scroll_dialog(&mut ss, 500);
                screen(&mut ss, width, height);
                ss.dev.dialog = Some(Dialog::Rename { app: app("one", true), text: "x".repeat(NAME_MAX) });
                ss.dev.osk.show();
                screen(&mut ss, width, height);
            }
        }
    }
}
