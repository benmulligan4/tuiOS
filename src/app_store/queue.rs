/// Install queue — serialised install/uninstall jobs with per-item output logs.
///
/// Jobs run one at a time. Each item keeps its own captured terminal output so the
/// user can select a finished job and re-read what happened.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::state::InstallLocation;

/// Per-item log cap. Long `cargo build` runs can produce tens of thousands of
/// lines, and every item keeps its own copy.
pub const MAX_LOG_LINES: usize = 2000;

/// Where an operation acts. Two apps can be installed from different sources but
/// only ever land in one of these two places, so this is what conflicts are keyed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueTarget {
    Path,
    Downloads,
    /// The README cache in downloads/readmes
    Readmes,
}

impl QueueTarget {
    pub fn label(&self) -> &'static str {
        match self {
            QueueTarget::Path => "PATH",
            QueueTarget::Downloads => "Downloads",
            QueueTarget::Readmes => "READMEs",
        }
    }
}

/// Queue key of the "Download READMEs" job — there is never more than one.
pub const READMES_QUEUE_KEY: &str = "__readmes__";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueOp {
    Install(InstallLocation),
    Uninstall { path: bool, downloads: bool },
    /// Fetch every missing or stale README into downloads/readmes
    DownloadReadmes,
}

impl QueueOp {
    pub fn is_install(&self) -> bool {
        matches!(self, QueueOp::Install(_))
    }

    pub fn verb(&self) -> &'static str {
        match self {
            QueueOp::Install(_) => "Install",
            QueueOp::Uninstall { .. } => "Uninstall",
            QueueOp::DownloadReadmes => "Download",
        }
    }

    pub fn targets(&self) -> Vec<QueueTarget> {
        match self {
            QueueOp::Install(InstallLocation::Local) => vec![QueueTarget::Downloads],
            QueueOp::Install(_) => vec![QueueTarget::Path],
            QueueOp::Uninstall { path, downloads } => {
                let mut v = Vec::new();
                if *path { v.push(QueueTarget::Path); }
                if *downloads { v.push(QueueTarget::Downloads); }
                v
            }
            QueueOp::DownloadReadmes => vec![QueueTarget::Readmes],
        }
    }

    /// Short destination text for the queue row, e.g. "PATH (Git)".
    pub fn target_label(&self) -> String {
        match self {
            QueueOp::Install(InstallLocation::Global) => "PATH".to_string(),
            QueueOp::Install(InstallLocation::Git) => "PATH (Git)".to_string(),
            QueueOp::Install(InstallLocation::Local) => "Downloads".to_string(),
            QueueOp::Uninstall { .. } => self
                .targets()
                .iter()
                .map(|t| t.label())
                .collect::<Vec<_>>()
                .join(" + "),
            QueueOp::DownloadReadmes => "downloads/readmes".to_string(),
        }
    }

    /// Arrow shown between the app name and the destination.
    pub fn arrow(&self) -> &'static str {
        match self {
            QueueOp::Uninstall { .. } => "←",
            _ => "→",
        }
    }

    /// "Installing to PATH" / "Uninstalling from Downloads"
    pub fn destination_phrase(&self) -> String {
        match self {
            QueueOp::Install(_) => format!("Installing to {}", self.target_label()),
            QueueOp::Uninstall { .. } => format!("Uninstalling from {}", self.target_label()),
            QueueOp::DownloadReadmes => format!("Downloading to {}", self.target_label()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueStatus {
    Pending,
    Running,
    Done,
    Failed,
    /// Stopped by the user part way through.
    Cancelled,
}

impl QueueStatus {
    pub fn label(&self) -> &'static str {
        match self {
            QueueStatus::Pending => "pending",
            QueueStatus::Running => "running",
            QueueStatus::Done => "done",
            QueueStatus::Failed => "failed",
            QueueStatus::Cancelled => "cancelled",
        }
    }

    pub fn glyph(&self) -> &'static str {
        match self {
            QueueStatus::Pending => "○",
            QueueStatus::Running => "▸",
            QueueStatus::Done => "✓",
            QueueStatus::Failed => "✗",
            QueueStatus::Cancelled => "⊘",
        }
    }

    pub fn is_finished(&self) -> bool {
        matches!(self, QueueStatus::Done | QueueStatus::Failed | QueueStatus::Cancelled)
    }

    pub fn can_retry(&self) -> bool {
        matches!(self, QueueStatus::Failed | QueueStatus::Cancelled)
    }
}

#[derive(Debug, Clone)]
pub struct QueueItem {
    pub id: u64,
    pub key: String,
    pub label: String,
    pub op: QueueOp,
    pub status: QueueStatus,
    pub log: Vec<String>,
    /// Failure reason or "files left behind" warning, shown under the row.
    pub note: Option<String>,
    /// Already included in a drain summary, so the next summary skips it.
    pub summarised: bool,
    /// Set to ask the running job to stop. Shared with its background thread.
    pub cancel: Arc<AtomicBool>,
    /// The queue was cleared while this was running, so its row goes once it has stopped.
    pub clear_when_stopped: bool,
}

impl QueueItem {
    /// Asked to stop, but its process hasn't gone yet.
    pub fn is_cancelling(&self) -> bool {
        self.status == QueueStatus::Running && self.cancel.load(Ordering::Relaxed)
    }

    pub fn status_label(&self) -> &'static str {
        if self.is_cancelling() { "cancelling…" } else { self.status.label() }
    }

    /// "Installing", or "Cancelling" once it has been asked to stop.
    pub fn progress_verb(&self) -> String {
        if self.is_cancelling() { "Cancelling".to_string() } else { format!("{}ing", self.op.verb()) }
    }

    /// Only installs can be stopped part way: half an uninstall is worse than a whole one.
    fn can_cancel(&self) -> bool {
        match self.status {
            QueueStatus::Pending => true,
            QueueStatus::Running => self.op.is_install() && !self.is_cancelling(),
            _ => false,
        }
    }

    pub fn push_log(&mut self, line: String) {
        self.log.push(line);
        self.trim_log();
    }

    pub fn extend_log(&mut self, lines: impl IntoIterator<Item = String>) {
        self.log.extend(lines);
        self.trim_log();
    }

    fn trim_log(&mut self) {
        if self.log.len() > MAX_LOG_LINES {
            let overflow = self.log.len() - MAX_LOG_LINES;
            self.log.drain(0..overflow);
            self.log.insert(0, format!("… {} earlier lines trimmed …", overflow));
        }
    }
}

/// One entry in the menu that opens under a selected queue row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueItemAction {
    ViewLog,
    Retry,
    Cancel,
    MoveUp,
    MoveDown,
}

impl QueueItemAction {
    pub fn label(&self) -> &'static str {
        match self {
            QueueItemAction::ViewLog => "View Log",
            QueueItemAction::Retry => "Retry Job",
            QueueItemAction::Cancel => "Cancel Job",
            QueueItemAction::MoveUp => "Move Up",
            QueueItemAction::MoveDown => "Move Down",
        }
    }
}

#[derive(Debug, Clone)]
pub struct InstallQueue {
    pub items: Vec<QueueItem>,
    pub cursor: usize,
    /// The row at `cursor` is selected and showing its per-job options.
    pub item_focused: bool,
    /// Position within the selected row's option menu.
    pub option_cursor: usize,
    /// When paused the current item finishes but nothing new starts.
    pub paused: bool,
    next_id: u64,
}

impl InstallQueue {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            cursor: 0,
            item_focused: false,
            option_cursor: 0,
            paused: false,
            next_id: 1,
        }
    }

    /// Options offered for a row, in menu order.
    pub fn item_actions(&self, index: usize) -> Vec<QueueItemAction> {
        let Some(item) = self.items.get(index) else { return Vec::new() };
        let mut out = vec![QueueItemAction::ViewLog];
        if item.status.can_retry() {
            out.push(QueueItemAction::Retry);
        }
        if item.can_cancel() {
            out.push(QueueItemAction::Cancel);
        }
        if self.can_move(index, true) {
            out.push(QueueItemAction::MoveUp);
        }
        if self.can_move(index, false) {
            out.push(QueueItemAction::MoveDown);
        }
        out
    }

    pub fn clamp_option_cursor(&mut self) {
        let len = self.item_actions(self.cursor).len();
        if self.option_cursor >= len {
            self.option_cursor = len.saturating_sub(1);
        }
    }

    /// Queue a job, or explain why it clashes with something already queued.
    pub fn enqueue(&mut self, key: &str, label: &str, op: QueueOp) -> Result<u64, String> {
        if let Some(msg) = self.conflict(key, label, op) {
            return Err(msg);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(QueueItem {
            id,
            key: key.to_string(),
            label: label.to_string(),
            op,
            status: QueueStatus::Pending,
            log: Vec::new(),
            note: None,
            summarised: false,
            cancel: Arc::default(),
            clear_when_stopped: false,
        });
        Ok(id)
    }

    /// An app may be queued twice for different destinations, but never twice for
    /// the same one, and an install may not race an uninstall of the same place.
    fn conflict(&self, key: &str, label: &str, op: QueueOp) -> Option<String> {
        let wanted = op.targets();
        for item in &self.items {
            if item.key != key || item.status.is_finished() {
                continue;
            }
            let clash = item.op.targets().into_iter().find(|t| wanted.contains(t))?;
            let running = item.status == QueueStatus::Running;
            if op == QueueOp::DownloadReadmes || item.op == QueueOp::DownloadReadmes {
                return Some(if running {
                    "READMEs are already being downloaded".to_string()
                } else {
                    "READMEs are already queued to download".to_string()
                });
            }
            return Some(match (item.op.is_install(), running) {
                (true, true) => format!("{} is currently being installed to {}", label, clash.label()),
                (true, false) => format!("{} is already queued to install to {}", label, clash.label()),
                (false, true) => format!("{} is currently being uninstalled from {}", label, clash.label()),
                (false, false) => {
                    format!("{} is already queued to uninstall from {}", label, clash.label())
                }
            });
        }
        None
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Anything still to do — drives the UI lock.
    pub fn is_active(&self) -> bool {
        self.items
            .iter()
            .any(|i| matches!(i.status, QueueStatus::Pending | QueueStatus::Running))
    }

    pub fn has_active_for(&self, key: &str) -> bool {
        self.items.iter().any(|i| {
            i.key == key && matches!(i.status, QueueStatus::Pending | QueueStatus::Running)
        })
    }

    pub fn running_index(&self) -> Option<usize> {
        self.items.iter().position(|i| i.status == QueueStatus::Running)
    }

    pub fn running(&self) -> Option<&QueueItem> {
        self.running_index().map(|i| &self.items[i])
    }

    pub fn running_mut(&mut self) -> Option<&mut QueueItem> {
        self.running_index().map(move |i| &mut self.items[i])
    }

    pub fn item_by_id(&self, id: u64) -> Option<&QueueItem> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_by_id_mut(&mut self, id: u64) -> Option<&mut QueueItem> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    pub fn pending_count(&self) -> usize {
        self.items.iter().filter(|i| i.status == QueueStatus::Pending).count()
    }

    pub fn active_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i.status, QueueStatus::Pending | QueueStatus::Running))
            .count()
    }

    /// 1-based position of the running item among the active set, for "(2 of 5)".
    pub fn running_position(&self) -> Option<(usize, usize)> {
        let total = self.items.iter().filter(|i| !i.status.is_finished()).count();
        let idx = self
            .items
            .iter()
            .filter(|i| !i.status.is_finished())
            .position(|i| i.status == QueueStatus::Running)?;
        Some((idx + 1, total))
    }

    /// Promote the next pending job to running. Returns its id.
    pub fn start_next(&mut self) -> Option<u64> {
        if self.paused || self.running_index().is_some() {
            return None;
        }
        let idx = self.items.iter().position(|i| i.status == QueueStatus::Pending)?;
        self.items[idx].status = QueueStatus::Running;
        Some(self.items[idx].id)
    }

    /// A pending job is dropped entirely — it never ran, so there is nothing to show.
    /// A running install is asked to stop, and keeps its row and log.
    pub fn cancel(&mut self, index: usize) -> Result<String, String> {
        let item = self.items.get(index).ok_or_else(|| "No item selected".to_string())?;
        match item.status {
            QueueStatus::Pending => {
                let msg = format!("Cancelled {} {}", item.op.verb().to_lowercase(), item.label);
                self.items.remove(index);
                self.item_focused = false;
                self.clamp_cursor();
                Ok(msg)
            }
            QueueStatus::Running if item.is_cancelling() => {
                Err(format!("Already cancelling the install of {}", item.label))
            }
            QueueStatus::Running if item.can_cancel() => {
                item.cancel.store(true, Ordering::Relaxed);
                let msg = format!("Cancelling the install of {}…", item.label);
                self.clamp_option_cursor();
                Ok(msg)
            }
            QueueStatus::Running => Err(format!(
                "{} has already started and cannot be cancelled",
                if item.op == QueueOp::DownloadReadmes { "This download" } else { "This uninstall" }
            )),
            _ => Err("This job has already finished".to_string()),
        }
    }

    pub fn cancel_all_pending(&mut self) -> usize {
        let before = self.items.len();
        self.items.retain(|i| i.status != QueueStatus::Pending);
        self.item_focused = false;
        self.clamp_cursor();
        before - self.items.len()
    }

    /// Stop the running install, if there is one, and drop its row once it has stopped.
    /// Returns its label.
    pub fn clear_running_install(&mut self) -> Option<String> {
        let item = self.running_mut().filter(|i| i.op.is_install())?;
        item.cancel.store(true, Ordering::Relaxed);
        item.clear_when_stopped = true;
        Some(item.label.clone())
    }

    pub fn clear_finished(&mut self) -> usize {
        let before = self.items.len();
        self.items.retain(|i| !i.status.is_finished());
        self.clamp_cursor();
        before - self.items.len()
    }

    /// Re-queue a failed or cancelled job at the back of the queue.
    pub fn retry(&mut self, index: usize) -> Result<String, String> {
        let (key, label, op, status) = {
            let item = self.items.get(index).ok_or_else(|| "No item selected".to_string())?;
            (item.key.clone(), item.label.clone(), item.op, item.status)
        };
        if !status.can_retry() {
            return Err("Only failed or cancelled jobs can be retried".to_string());
        }
        self.enqueue(&key, &label, op)?;
        self.items.remove(index);
        self.clamp_cursor();
        Ok(format!("Re-queued {} {}", op.verb().to_lowercase(), label))
    }

    /// Reorder within the pending block. A job can never be moved above the one
    /// that is running, or above anything that has already finished.
    pub fn can_move(&self, index: usize, up: bool) -> bool {
        if self.items.get(index).map(|i| i.status) != Some(QueueStatus::Pending) {
            return false;
        }
        let other = if up {
            match index.checked_sub(1) {
                Some(o) => o,
                None => return false,
            }
        } else if index + 1 < self.items.len() {
            index + 1
        } else {
            return false;
        };
        self.items[other].status == QueueStatus::Pending
    }

    pub fn move_item(&mut self, index: usize, up: bool) -> bool {
        if !self.can_move(index, up) {
            return false;
        }
        let other = if up { index - 1 } else { index + 1 };
        self.items.swap(index, other);
        self.cursor = other;
        true
    }

    pub fn clamp_cursor(&mut self) {
        if self.items.is_empty() {
            self.cursor = 0;
            self.item_focused = false;
        } else if self.cursor >= self.items.len() {
            self.cursor = self.items.len() - 1;
        }
        self.clamp_option_cursor();
    }

    pub fn selected(&self) -> Option<&QueueItem> {
        self.items.get(self.cursor)
    }

    /// Roll up everything that finished since the last summary.
    pub fn take_summary(&mut self) -> Option<String> {
        let mut done = 0;
        let mut failed = 0;
        let mut cancelled = 0;
        let mut notes: Vec<String> = Vec::new();
        for item in self.items.iter_mut().filter(|i| i.status.is_finished() && !i.summarised) {
            item.summarised = true;
            match item.status {
                QueueStatus::Done => done += 1,
                QueueStatus::Cancelled => cancelled += 1,
                _ => {
                    failed += 1;
                    if let Some(n) = &item.note {
                        notes.push(format!("{}: {}", item.label, n));
                    }
                }
            }
        }
        if done + failed + cancelled == 0 {
            return None;
        }
        let mut parts = Vec::new();
        if done > 0 { parts.push(format!("{} succeeded", done)); }
        if failed > 0 { parts.push(format!("{} failed", failed)); }
        if cancelled > 0 { parts.push(format!("{} cancelled", cancelled)); }
        let mut msg = format!("Install queue finished — {}", parts.join(", "));
        for note in notes.iter().take(2) {
            msg.push_str(&format!("  •  {}", note));
        }
        Some(msg)
    }
}

impl Default for InstallQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSTALL: QueueOp = QueueOp::Install(InstallLocation::Global);

    fn running(op: QueueOp) -> InstallQueue {
        let mut q = InstallQueue::new();
        q.enqueue("a", "A", op).unwrap();
        q.start_next().unwrap();
        q
    }

    #[test]
    fn cancelling_a_running_install_asks_it_to_stop_once() {
        let mut q = running(INSTALL);
        let flag = q.items[0].cancel.clone();
        assert!(q.item_actions(0).contains(&QueueItemAction::Cancel));

        assert!(q.cancel(0).is_ok());
        assert!(flag.load(Ordering::Relaxed));
        // Still running until its process has gone, so nothing else may start
        assert_eq!(q.items[0].status, QueueStatus::Running);
        assert_eq!(q.items[0].status_label(), "cancelling…");
        assert_eq!(q.start_next(), None);

        assert!(!q.item_actions(0).contains(&QueueItemAction::Cancel));
        assert!(q.cancel(0).is_err());
    }

    #[test]
    fn other_running_jobs_cannot_be_cancelled() {
        for op in [QueueOp::Uninstall { path: true, downloads: false }, QueueOp::DownloadReadmes] {
            let mut q = running(op);
            assert!(!q.item_actions(0).contains(&QueueItemAction::Cancel));
            assert!(q.cancel(0).is_err());
            assert!(!q.items[0].cancel.load(Ordering::Relaxed));
        }
    }

    #[test]
    fn a_cancelled_install_is_not_summed_up_as_failed_and_can_be_retried() {
        let mut q = running(INSTALL);
        q.items[0].status = QueueStatus::Cancelled;
        assert_eq!(q.take_summary().unwrap(), "Install queue finished — 1 cancelled");
        assert!(q.item_actions(0).contains(&QueueItemAction::Retry));

        // The new job must not start out cancelled
        q.items[0].cancel.store(true, Ordering::Relaxed);
        q.retry(0).unwrap();
        assert!(!q.items[0].cancel.load(Ordering::Relaxed));
    }
}
