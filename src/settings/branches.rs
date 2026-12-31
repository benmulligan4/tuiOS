//! Switch branch or update, build the result, and hand over to the new program.
//!
//! Everything runs in the background. tuiOS only restarts once the build has worked; if it
//! fails or is cancelled, the checkout goes back to where it was.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use crate::app_store::actions::project_root;
use crate::utilities::logging;

const CANCELLED: &str = "Cancelled";
const LOG_FILE: &str = "logs/developer.log";

// ── The running program ──────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct Checkout {
    /// "HEAD" when no branch is checked out.
    pub branch: String,
    pub commit: String,
}

impl Checkout {
    pub fn short(&self) -> &str {
        self.commit.get(..7).unwrap_or(&self.commit)
    }
}

static RUNNING: OnceLock<Option<Checkout>> = OnceLock::new();

/// Note what is checked out as tuiOS starts, to tell later whether it has moved on.
pub fn remember_running() {
    let _ = RUNNING.set(checked_out(&project_root()));
}

pub fn running() -> Option<&'static Checkout> {
    RUNNING.get().and_then(|r| r.as_ref())
}

pub fn current() -> Option<Checkout> {
    checked_out(&project_root())
}

fn checked_out(root: &Path) -> Option<Checkout> {
    let out = git(root, &["rev-parse", "HEAD", "--abbrev-ref", "HEAD"]).ok()?;
    let mut lines = out.lines();
    Some(Checkout { commit: lines.next()?.to_string(), branch: lines.next()?.to_string() })
}

// ── Commands ─────────────────────────────────────────────────────────────────

/// A command that can be stopped with [`kill_tree`].
pub(crate) fn command(root: &Path, program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(root)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("CARGO_TERM_COLOR", "never");
    // Its own session: a password prompt can't take over the screen, and cancelling can
    // stop cargo together with every compiler it started
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe and touches no memory
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    cmd
}

/// Run a quick git command and return what it printed.
fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = command(root, "git").args(args).output().map_err(|e| format!("Could not run git: {}", e))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

// ── Branch list ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    pub name: String,
    pub current: bool,
    /// Only on GitHub so far; switching to it creates the local copy.
    pub remote_only: bool,
    /// Never pushed.
    pub local_only: bool,
    /// "3 days ago"
    pub age: String,
    /// "ahead 1, behind 2", or empty when level or untracked.
    pub track: String,
}

/// The current branch, then local ones, then those only on GitHub; newest first. Closed
/// branches (deleted on GitHub, as after a merge) are left out unless one is checked out.
pub fn list() -> Vec<Branch> {
    list_in(&project_root())
}

fn list_in(root: &Path) -> Vec<Branch> {
    let format =
        "--format=%(refname)%09%(HEAD)%09%(committerdate:relative)%09%(upstream)%09%(upstream:track,nobracket)";
    let refs = ["for-each-ref", "--sort=-committerdate", format, "refs/heads", "refs/remotes/origin"];
    parse_branches(&git(root, &refs).unwrap_or_default())
}

fn parse_branches(text: &str) -> Vec<Branch> {
    let mut out: Vec<Branch> = Vec::new();
    let mut remote = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let [name, head, age, upstream, track] = fields[..] else { continue };
        let (current, closed) = (head == "*", track == "gone");
        let branch = |name: &str, remote_only| Branch {
            name: name.to_string(),
            current,
            remote_only,
            local_only: !remote_only && upstream.is_empty(),
            age: age.to_string(),
            track: if closed { "deleted on GitHub".into() } else { track.to_string() },
        };
        if let Some(name) = name.strip_prefix("refs/heads/") {
            if current || !closed {
                out.push(branch(name, false));
            }
        } else if let Some(name) = name.strip_prefix("refs/remotes/origin/").filter(|n| *n != "HEAD") {
            remote.push(branch(name, true));
        }
    }
    for local in &mut out {
        // Pushed without being set to track the copy on GitHub
        local.local_only &= !remote.iter().any(|r| r.name == local.name);
    }
    remote.retain(|r| !out.iter().any(|b| b.name == r.name));
    out.sort_by_key(|b| !b.current);
    out.extend(remote);
    out
}

/// One fetch at a time: git fails when two update the same branches at once.
static FETCHING: Mutex<()> = Mutex::new(());

/// --prune forgets branches that were deleted on GitHub. Local branches are never touched.
const FETCH: [&str; 3] = ["fetch", "--prune", "origin"];

/// A look at GitHub in the background that says nothing if it fails.
#[derive(Debug, Clone)]
pub struct QuietCheck(Arc<AtomicBool>);

impl QuietCheck {
    pub fn start() -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        thread::spawn(move || {
            if let Ok(_turn) = FETCHING.lock() {
                // Give up on a stalled connection, or it would hold up an update
                let stall = ["-c", "http.lowSpeedLimit=1000", "-c", "http.lowSpeedTime=10"];
                let args: Vec<&str> = stall.into_iter().chain(FETCH).collect();
                if let Err(e) = git(&project_root(), &args) {
                    logging::warn(&format!("Developer: could not check GitHub for branches: {}", e));
                }
            }
            flag.store(true, Ordering::Release);
        });
        Self(done)
    }

    pub fn is_done(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

// ── Jobs ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum Task {
    /// Look for new branches and commits without changing anything.
    Fetch,
    Update,
    Switch { branch: String, remote_only: bool },
}

impl Task {
    pub fn label(&self) -> String {
        match self {
            Task::Fetch => "Checking GitHub".into(),
            Task::Update => "Updating".into(),
            Task::Switch { branch, .. } => format!("Switching to {}", branch),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Fetched,
    UpToDate(String),
    /// Built, and ready to take over from the running program.
    Ready { exe: PathBuf, branch: String },
    /// Files with uncommitted changes; nothing was touched.
    Blocked(Vec<String>),
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct Job {
    pub task: Task,
    started: Instant,
    output: Arc<Mutex<Vec<String>>>,
    outcome: Arc<Mutex<Option<Outcome>>>,
    finished: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    pub fn start(task: Task) -> Self {
        let job = Job {
            task: task.clone(),
            started: Instant::now(),
            output: Arc::default(),
            outcome: Arc::default(),
            finished: Arc::default(),
            cancel: Arc::default(),
        };
        logging::info(&format!("Developer: {}", task.label()));
        let runner = Runner {
            root: project_root(),
            running: running().map(|r| r.commit.clone()),
            output: job.output.clone(),
            cancel: job.cancel.clone(),
        };
        let (outcome, finished) = (job.outcome.clone(), job.finished.clone());
        thread::spawn(move || {
            let result = runner.run(&task, &Runner::cargo_build);
            match &result {
                Outcome::Failed(e) => logging::error(&format!("Developer: {} failed: {}", task.label(), e)),
                other => logging::info(&format!("Developer: {} finished: {:?}", task.label(), other)),
            }
            let text = runner.output.lock().map(|o| o.join("\n")).unwrap_or_default();
            let _ = std::fs::write(LOG_FILE, text);
            if let Ok(mut slot) = outcome.lock() {
                *slot = Some(result);
            }
            finished.store(true, Ordering::Release);
        });
        job
    }

    pub fn is_running(&self) -> bool {
        !self.finished.load(Ordering::Acquire)
    }

    /// The result, once.
    pub fn take_outcome(&self) -> Option<Outcome> {
        if self.is_running() {
            return None;
        }
        self.outcome.lock().ok()?.take()
    }

    /// The last `count` lines of output.
    pub fn tail(&self, count: usize) -> Vec<String> {
        self.output.lock().map(|o| o[o.len().saturating_sub(count)..].to_vec()).unwrap_or_default()
    }

    pub fn elapsed(&self) -> String {
        let secs = self.started.elapsed().as_secs();
        if secs < 60 { format!("{}s", secs) } else { format!("{}m {:02}s", secs / 60, secs % 60) }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancelling(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Stop before tuiOS exits, giving the checkout time to go back.
    pub fn cancel_and_wait(&self) {
        self.cancel();
        let deadline = Instant::now() + Duration::from_secs(15);
        while self.is_running() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
    }
}

struct Runner {
    root: PathBuf,
    /// Commit the running program was started from.
    running: Option<String>,
    output: Arc<Mutex<Vec<String>>>,
    cancel: Arc<AtomicBool>,
}

type Build<'a> = &'a dyn Fn(&Runner) -> Result<PathBuf, String>;

impl Runner {
    fn say(&self, line: impl Into<String>) {
        push(&self.output, line.into());
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        git(&self.root, args)
    }

    /// Run a command with its progress shown live. Returns its stdout, which is only shown
    /// when `show_stdout`.
    fn stream(&self, program: &str, args: &[&str], show_stdout: bool) -> Result<Vec<String>, String> {
        self.say(format!("$ {} {}", program, args.join(" ")));
        let mut child = command(&self.root, program)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Could not run {}: {}", program, e))?;

        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let (out_buf, err_buf) = (self.output.clone(), self.output.clone());
        let out_reader = thread::spawn(move || {
            let mut lines = Vec::new();
            for line in stdout.into_iter().flat_map(|s| BufReader::new(s).lines()).map_while(Result::ok) {
                if show_stdout {
                    push(&out_buf, line.clone());
                }
                lines.push(line);
            }
            lines
        });
        let err_reader = thread::spawn(move || {
            for line in stderr.into_iter().flat_map(|s| BufReader::new(s).lines()).map_while(Result::ok) {
                push(&err_buf, line);
            }
        });

        let status = loop {
            if self.cancel.load(Ordering::Relaxed) {
                kill_tree(&mut child);
                break child.wait();
            }
            match child.try_wait() {
                Ok(None) => thread::sleep(Duration::from_millis(50)),
                Ok(Some(status)) => break Ok(status),
                Err(e) => break Err(e),
            }
        };
        let lines = out_reader.join().unwrap_or_default();
        let _ = err_reader.join();
        if self.cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        match status {
            Ok(s) if s.success() => Ok(lines),
            _ => Err(format!("{} {} failed", program, args.first().unwrap_or(&""))),
        }
    }

    fn run(&self, task: &Task, build: Build) -> Outcome {
        let result = match task {
            Task::Fetch => self.fetch().map(|_| Outcome::Fetched),
            Task::Update => self.update(build),
            Task::Switch { branch, remote_only } => self.switch(branch, *remote_only, build),
        };
        match result {
            Ok(outcome) => outcome,
            Err(e) if e == CANCELLED => {
                self.say("Cancelled.");
                Outcome::Cancelled
            }
            Err(e) => {
                self.say(format!("✗ {}", e));
                Outcome::Failed(e)
            }
        }
    }

    fn fetch(&self) -> Result<(), String> {
        let _turn = loop {
            match FETCHING.try_lock() {
                Err(TryLockError::WouldBlock) if self.cancel.load(Ordering::Relaxed) => return Err(CANCELLED.into()),
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(50)),
                turn => break turn,
            }
        };
        self.stream("git", &FETCH, true)
            .map(|_| ())
            .map_err(|e| if e == CANCELLED { e } else { "Could not reach GitHub. See the output for why.".into() })
    }

    /// Tracked files with uncommitted changes.
    fn uncommitted(&self) -> Result<Vec<String>, String> {
        let out = self.git(&["status", "--porcelain", "--untracked-files=no"])?;
        Ok(out.lines().filter_map(|l| l.get(3..)).map(str::to_string).collect())
    }

    fn switch(&self, branch: &str, remote_only: bool, build: Build) -> Result<Outcome, String> {
        let changed = self.uncommitted()?;
        if !changed.is_empty() {
            return Ok(Outcome::Blocked(changed));
        }
        self.need_cargo()?;
        let before = checked_out(&self.root).ok_or("Could not tell which branch is checked out")?;
        let origin = format!("origin/{}", branch);
        if remote_only {
            self.stream("git", &["checkout", "-b", branch, "--track", &origin], true)?;
        } else {
            self.stream("git", &["checkout", branch, "--"], true)?;
        }
        let back = if before.branch == "HEAD" { &before.commit } else { &before.branch };
        self.build_or_undo(build, branch, &["checkout", back, "--"], back)
    }

    fn update(&self, build: Build) -> Result<Outcome, String> {
        self.fetch()?;
        let before = checked_out(&self.root).ok_or("Could not tell which branch is checked out")?;
        if before.branch == "HEAD" {
            return Err("No branch is checked out, so there is nothing to update.".into());
        }
        let branch = &before.branch;
        let upstream = self
            .git(&["rev-parse", "--abbrev-ref", "@{upstream}"])
            .or_else(|_| self.git(&["rev-parse", "--abbrev-ref", &format!("origin/{}", branch)]))
            .map_err(|_| format!("{} isn't on GitHub, so there is nothing to update from.", branch))?;
        let counts = self.git(&["rev-list", "--left-right", "--count", &format!("HEAD...{}", upstream)])?;
        let mut counts = counts.split_whitespace().map(|n| n.parse::<usize>().unwrap_or(0));
        let (ahead, behind) = (counts.next().unwrap_or(0), counts.next().unwrap_or(0));

        if behind == 0 {
            if self.running.as_ref().is_some_and(|r| *r != before.commit) {
                // Pulled or committed since tuiOS started: the code is current, the program isn't
                self.say(format!("{} is up to date, but this tuiOS was started from older code.", branch));
                self.need_cargo()?;
                let exe = build(self)?;
                self.undo_lock_change();
                return Ok(Outcome::Ready { exe, branch: branch.clone() });
            }
            self.say(format!("✓ {} is up to date.", branch));
            return Ok(Outcome::UpToDate(branch.clone()));
        }
        if ahead > 0 {
            return Err(format!(
                "{} has {} commit{} that GitHub doesn't, and GitHub has {} that you don't. Merge or rebase it yourself first.",
                branch,
                ahead,
                if ahead == 1 { "" } else { "s" },
                behind
            ));
        }
        let changed = self.uncommitted()?;
        if !changed.is_empty() {
            return Ok(Outcome::Blocked(changed));
        }
        self.need_cargo()?;
        self.stream("git", &["merge", "--ff-only", &upstream], true)?;
        // --keep refuses rather than overwrite anything edited while the build ran
        self.build_or_undo(build, branch, &["reset", "--keep", &before.commit], before.short())
    }

    fn build_or_undo(&self, build: Build, branch: &str, undo: &[&str], back: &str) -> Result<Outcome, String> {
        let built = build(self);
        self.undo_lock_change();
        match built {
            Ok(exe) => {
                self.say(format!("✓ Built {}.", branch));
                Ok(Outcome::Ready { exe, branch: branch.to_string() })
            }
            Err(e) => {
                self.say(format!("Going back to {}…", back));
                match self.git(undo) {
                    Ok(_) => Err(if e == CANCELLED { e } else { format!("{}. tuiOS is back on {}.", e, back) }),
                    Err(why) => Err(format!("{}, and git couldn't go back to {}: {}", e, back, why)),
                }
            }
        }
    }

    /// Cargo may rewrite Cargo.lock for an older branch. The tree was clean before the build,
    /// so put it back rather than leave a change that blocks the next switch.
    fn undo_lock_change(&self) {
        if self.uncommitted().is_ok_and(|files| files == ["Cargo.lock"]) {
            let _ = self.git(&["checkout", "--", "Cargo.lock"]);
        }
    }

    fn need_cargo(&self) -> Result<(), String> {
        match command(&self.root, "cargo").arg("--version").output() {
            Ok(out) if out.status.success() => Ok(()),
            _ => Err("cargo isn't available, so tuiOS can't be built here".into()),
        }
    }

    /// Build the same way as the running program (debug or release) and return the program.
    fn cargo_build(&self) -> Result<PathBuf, String> {
        let parked = park_running_exe();
        let result = self.cargo_build_with(None).or_else(|e| {
            let starved = e != CANCELLED && self.output.lock().is_ok_and(|o| ran_out_of_memory(&o));
            if !starved {
                return Err(e);
            }
            self.say("The build ran out of memory. Trying again with 2 jobs…");
            self.cargo_build_with(Some("2"))
        });
        if let (Err(_), Some((exe, old))) = (&result, parked) {
            if !exe.exists() {
                let _ = std::fs::rename(old, exe);
            }
        }
        result
    }

    fn cargo_build_with(&self, jobs: Option<&str>) -> Result<PathBuf, String> {
        let mut args = vec!["build", "--message-format=json-render-diagnostics"];
        if !cfg!(debug_assertions) {
            args.push("--release");
        }
        if let Some(jobs) = jobs {
            args.extend(["-j", jobs]);
        }
        let lines = self
            .stream("cargo", &args, false)
            .map_err(|e| if e == CANCELLED { e } else { "The build failed".to_string() })?;
        built_program(&lines).ok_or_else(|| "The build produced no program to run".into())
    }
}

fn push(output: &Mutex<Vec<String>>, line: String) {
    if let Ok(mut out) = output.lock() {
        out.push(line.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).collect());
    }
}

/// Stop a child started from [`command`], together with everything it started.
pub(crate) fn kill_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    // SAFETY: kill(2) only takes integers. The child leads its own group (see `command`)
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGTERM);
    }
    #[cfg(windows)]
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    #[cfg(not(any(unix, windows)))]
    let _ = child.kill();
}

/// The kernel stops the compiler outright when memory runs out.
fn ran_out_of_memory(output: &[String]) -> bool {
    output.iter().any(|l| l.contains("SIGKILL") || l.contains("signal: 9"))
}

/// The program cargo reports having built. Its name differs on branches from before the
/// rename to tuiOS, so it can't be assumed.
fn built_program(lines: &[String]) -> Option<PathBuf> {
    lines
        .iter()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-artifact")
        .filter_map(|m| m["executable"].as_str().map(PathBuf::from))
        .last()
}

// ── Handing over ─────────────────────────────────────────────────────────────

/// Windows locks a running .exe, so move it aside for cargo. Returns (exe, where it went).
fn park_running_exe() -> Option<(PathBuf, PathBuf)> {
    if !cfg!(windows) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let old = exe.with_extension(format!("old-{}.exe", std::process::id()));
    std::fs::rename(&exe, &old).ok()?;
    Some((exe, old))
}

/// Delete programs moved aside by earlier updates, once nothing is running them.
pub fn clear_parked_exes() {
    if !cfg!(windows) {
        return;
    }
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) else { return };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().contains(".old-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Become the program at `exe`. Only returns if it could not be started.
pub fn relaunch(exe: &Path) -> std::io::Error {
    let mut cmd = Command::new(exe);
    cmd.args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.exec()
    }
    // Nothing can replace a process here, so wait for the new one to keep the terminal
    #[cfg(not(unix))]
    match cmd.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(0)),
        Err(e) => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clone in `mine` of a repository that `theirs` also pushes to.
    struct Repos {
        base: PathBuf,
        mine: PathBuf,
        theirs: PathBuf,
    }

    impl Drop for Repos {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }

    fn run_git(dir: &Path, args: &[&str]) {
        let id = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
        let all: Vec<&str> = id.iter().chain(args).copied().collect();
        git(dir, &all).unwrap_or_else(|e| panic!("git {:?}: {}", args, e));
    }

    fn commit(dir: &Path, text: &str) {
        std::fs::write(dir.join("code"), text).unwrap();
        run_git(dir, &["add", "code"]);
        run_git(dir, &["commit", "-m", text]);
    }

    impl Repos {
        fn new(name: &str) -> Self {
            let base = std::env::temp_dir().join(format!("tuios-branches-{}-{}", name, std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let (mine, theirs, origin) = (base.join("mine"), base.join("theirs"), base.join("origin"));
            std::fs::create_dir_all(&theirs).unwrap();
            run_git(&base, &["init", "--bare", "-b", "main", "origin"]);
            run_git(&theirs, &["init", "-b", "main"]);
            run_git(&theirs, &["remote", "add", "origin", origin.to_str().unwrap()]);
            commit(&theirs, "one");
            run_git(&theirs, &["push", "-u", "origin", "main"]);
            run_git(&theirs, &["checkout", "-b", "feature"]);
            commit(&theirs, "feature");
            run_git(&theirs, &["push", "-u", "origin", "feature"]);
            run_git(&theirs, &["checkout", "main"]);
            run_git(&base, &["clone", origin.to_str().unwrap(), "mine"]);
            Repos { base, mine, theirs }
        }

        fn publish(&self, text: &str) {
            commit(&self.theirs, text);
            run_git(&self.theirs, &["push"]);
        }

        fn code(&self) -> String {
            std::fs::read_to_string(self.mine.join("code")).unwrap()
        }

        fn run(&self, task: Task, build: Build) -> Outcome {
            let running = checked_out(&self.mine).map(|c| c.commit);
            self.run_from(running, task, build)
        }

        fn run_from(&self, running: Option<String>, task: Task, build: Build) -> Outcome {
            let runner =
                Runner { root: self.mine.clone(), running, output: Arc::default(), cancel: Arc::default() };
            runner.run(&task, build)
        }
    }

    fn builds(_: &Runner) -> Result<PathBuf, String> {
        Ok("program".into())
    }

    fn breaks(_: &Runner) -> Result<PathBuf, String> {
        Err("The build failed".into())
    }

    fn never(_: &Runner) -> Result<PathBuf, String> {
        panic!("nothing should be built")
    }

    fn ready(branch: &str) -> Outcome {
        Outcome::Ready { exe: "program".into(), branch: branch.into() }
    }

    #[test]
    fn updating_only_builds_when_there_is_something_new() {
        let repos = Repos::new("update");
        assert_eq!(repos.run(Task::Update, &never), Outcome::UpToDate("main".into()));

        let started = checked_out(&repos.mine).map(|c| c.commit);
        repos.publish("two");
        assert_eq!(repos.run(Task::Update, &builds), ready("main"));
        assert_eq!(repos.code(), "two");

        // Up to date now, but the program that is running is still the old one
        assert_eq!(repos.run_from(started, Task::Update, &builds), ready("main"));
    }

    #[test]
    fn a_failed_build_goes_back() {
        let repos = Repos::new("undo");
        repos.publish("two");
        assert!(matches!(repos.run(Task::Update, &breaks), Outcome::Failed(_)));
        assert_eq!(repos.code(), "one");

        let feature = Task::Switch { branch: "feature".into(), remote_only: true };
        assert!(matches!(repos.run(feature, &breaks), Outcome::Failed(_)));
        assert_eq!(checked_out(&repos.mine).unwrap().branch, "main");
    }

    #[test]
    fn uncommitted_changes_block_switching_and_updating() {
        let repos = Repos::new("dirty");
        repos.publish("two");
        std::fs::write(repos.mine.join("code"), "my edit").unwrap();
        let blocked = Outcome::Blocked(vec!["code".into()]);
        assert_eq!(repos.run(Task::Update, &never), blocked);
        let feature = Task::Switch { branch: "feature".into(), remote_only: true };
        assert_eq!(repos.run(feature, &never), blocked);
        assert_eq!(repos.code(), "my edit");
    }

    #[test]
    fn diverged_branches_are_left_alone() {
        let repos = Repos::new("diverged");
        repos.publish("two");
        commit(&repos.mine, "mine");
        assert!(matches!(repos.run(Task::Update, &never), Outcome::Failed(_)));
        assert_eq!(repos.code(), "mine");
    }

    #[test]
    fn switching_to_a_branch_from_github_creates_it_here() {
        let repos = Repos::new("switch");
        let before = list_in(&repos.mine);
        assert_eq!(
            before.iter().map(|b| (b.name.as_str(), b.current, b.remote_only)).collect::<Vec<_>>(),
            [("main", true, false), ("feature", false, true)]
        );
        let feature = Task::Switch { branch: "feature".into(), remote_only: true };
        assert_eq!(repos.run(feature, &builds), ready("feature"));
        assert_eq!(repos.code(), "feature");
        assert!(list_in(&repos.mine).iter().all(|b| !b.remote_only));
    }

    #[test]
    fn closed_branches_are_hidden_unless_checked_out() {
        let repos = Repos::new("closed");
        let names = || list_in(&repos.mine).into_iter().map(|b| b.name).collect::<Vec<_>>();
        run_git(&repos.mine, &["branch", "--track", "feature", "origin/feature"]);
        run_git(&repos.mine, &["branch", "draft"]);
        run_git(&repos.theirs, &["push", "origin", "--delete", "feature"]);

        assert_eq!(repos.run(Task::Fetch, &never), Outcome::Fetched);
        let mut open = names();
        open.sort();
        assert_eq!(open, ["draft", "main"]);
        assert!(list_in(&repos.mine).iter().all(|b| b.local_only == (b.name == "draft")));

        // Hidden, not deleted
        run_git(&repos.mine, &["checkout", "feature"]);
        assert_eq!(names()[0], "feature");
    }

    #[test]
    fn a_lock_file_rewritten_by_the_build_is_put_back() {
        let repos = Repos::new("lock");
        std::fs::write(repos.theirs.join("Cargo.lock"), "old").unwrap();
        run_git(&repos.theirs, &["add", "Cargo.lock"]);
        repos.publish("two");
        let rewrites = |r: &Runner| {
            std::fs::write(r.root.join("Cargo.lock"), "new").unwrap();
            Ok("program".into())
        };
        assert_eq!(repos.run(Task::Update, &rewrites), ready("main"));
        assert_eq!(std::fs::read_to_string(repos.mine.join("Cargo.lock")).unwrap(), "old");
    }

    #[test]
    fn finds_the_built_program_whatever_it_is_called() {
        let lines: Vec<String> = [
            r#"{"reason":"compiler-artifact","target":{"kind":["lib"]},"executable":null}"#,
            r#"{"reason":"compiler-artifact","target":{"kind":["bin"]},"executable":"/t/debug/tuix_rust"}"#,
            r#"{"reason":"build-finished","success":true}"#,
        ]
        .map(String::from)
        .into();
        assert_eq!(built_program(&lines), Some("/t/debug/tuix_rust".into()));
    }
}
