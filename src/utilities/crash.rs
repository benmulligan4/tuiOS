//! Crash reports: when tuiOS panics, put the terminal back and save what happened to
//! `logs/crashes/`, for Settings › Developer › Crash Reports.

use std::backtrace::Backtrace;
use std::fs;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};

use crossterm::{
    cursor::Show,
    event::DisableMouseCapture,
    execute,
    terminal::{disable_raw_mode, LeaveAlternateScreen},
};

use super::logging;

/// Older reports are deleted.
const KEEP: usize = 20;
const LOG_LINES: usize = 40;
/// Present until the user has been told about the latest crash.
const UNSEEN: &str = ".unseen";

fn dir() -> PathBuf {
    PathBuf::from("logs").join("crashes")
}

/// Call once, from the main thread.
pub fn install() {
    let main = std::thread::current().id();
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let fatal = std::thread::current().id() == main;
        let saved = save(&dir(), &report(info), fatal);
        if !fatal {
            // tuiOS carries on, so leave the screen alone
            logging::error(&format!("A background task crashed: {}", message(info)));
            return;
        }
        let _ = disable_raw_mode();
        let _ = execute!(std::io::stdout(), DisableMouseCapture, LeaveAlternateScreen, Show);
        print(info);
        if let Ok(path) = saved {
            eprintln!("tuiOS crashed. The details are in {}", path.display());
        }
    }));
}

fn message(info: &PanicHookInfo) -> String {
    let payload = info.payload();
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown error".into())
}

fn report(info: &PanicHookInfo) -> String {
    let (cols, rows) = crossterm::terminal::size().unwrap_or((0, 0));
    let code = crate::settings::branches::running()
        .map(|r| format!("{} at {}", r.branch, r.short()))
        .unwrap_or_else(|| "unknown".into());
    let log = logging::read_log_lines();
    format!(
        "Message:  {}\nWhere:    {}\nWhen:     {}\nThread:   {}\nBranch:   {}\nBuild:    {}\nSystem:   {} {}\nTerminal: {}x{}\n\nLast log lines:\n{}\n\nBacktrace:\n{}\n",
        message(info).replace('\n', " "),
        info.location().map(|l| l.to_string()).unwrap_or_else(|| "unknown".into()),
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        std::thread::current().name().unwrap_or("unnamed"),
        code,
        if cfg!(debug_assertions) { "debug" } else { "release" },
        std::env::consts::OS,
        std::env::consts::ARCH,
        cols,
        rows,
        log[log.len().saturating_sub(LOG_LINES)..].join("\n"),
        Backtrace::force_capture(),
    )
}

fn save(dir: &Path, text: &str, fatal: bool) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("crash-{}.txt", chrono::Local::now().format("%Y-%m-%d_%H%M%S%.3f")));
    fs::write(&path, text)?;
    if fatal {
        fs::write(dir.join(UNSEEN), "")?;
    }
    for old in files(dir).into_iter().skip(KEEP) {
        let _ = fs::remove_file(old);
    }
    Ok(path)
}

/// Report files, newest first.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    out.sort();
    out.reverse();
    out
}

#[derive(Debug, Clone)]
pub struct CrashReport {
    pub path: PathBuf,
    pub when: String,
    pub message: String,
}

pub fn list() -> Vec<CrashReport> {
    list_in(&dir())
}

fn list_in(dir: &Path) -> Vec<CrashReport> {
    files(dir)
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path).unwrap_or_default();
            let field = |name: &str| {
                text.lines().find_map(|l| l.strip_prefix(name)).map(|v| v.trim().to_string()).unwrap_or_default()
            };
            CrashReport { when: field("When:"), message: field("Message:"), path }
        })
        .collect()
}

/// True once after each crash that closed tuiOS.
pub fn take_unseen() -> bool {
    fs::remove_file(dir().join(UNSEEN)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_reports_and_reads_them_back() {
        let dir = std::env::temp_dir().join(format!("tuios-crash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for i in 0..KEEP {
            fs::write(dir.join(format!("crash-2020-01-01_0000{:02}.000.txt", i)), "Message:  old\n").unwrap();
        }
        save(&dir, "Message:  index out of bounds\nWhen:     today\n", true).unwrap();
        let reports = list_in(&dir);
        assert_eq!(reports.len(), KEEP);
        assert_eq!((reports[0].message.as_str(), reports[0].when.as_str()), ("index out of bounds", "today"));
        assert!(!dir.join("crash-2020-01-01_000000.000.txt").exists(), "the oldest one made room");
        let _ = fs::remove_dir_all(&dir);
    }
}
