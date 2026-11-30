//! README viewer backend for the App Store.
//!
//! Resolves an app's repository link, fetches its README over HTTPS and caches it
//! under `downloads/readmes/` (git-ignored). Cached copies show instantly and are
//! refreshed in the background once they are more than a week old.

use std::cell::{Cell, Ref, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ratatui::style::Color;
use ratatui::text::Line;
use serde::{Deserialize, Serialize};

use crate::utilities::logging;

/// Cached READMEs older than this are shown immediately but refreshed in the background.
pub const STALE_AFTER_SECS: u64 = 7 * 24 * 60 * 60;
/// Parallel connections used by "Download READMEs".
const DOWNLOAD_WORKERS: usize = 4;
/// Write the index every N downloads so an interrupted run keeps its progress.
const INDEX_FLUSH_EVERY: usize = 20;
/// Consecutive network-level failures after which "Download READMEs" assumes it is offline.
const OFFLINE_AFTER_FAILURES: usize = 8;
const INDEX_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// Repository links
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    /// Lowercase host without `www.`
    pub host: String,
    /// Owner, or the full group path on GitLab (`group/subgroup`)
    pub owner: String,
    pub repo: String,
    pub git_ref: Option<String>,
    /// Sub-directory the link points into ("" for the repository root)
    pub dir: String,
    /// Exact Markdown file the link points at, if any
    pub file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadmeSource {
    Repo(RepoRef),
    /// crates.io page — resolved to the crate's repository when fetched
    Crate(String),
}

impl ReadmeSource {
    /// Parse a repository link. None for links without a repository, e.g. a homepage.
    pub fn parse(url: &str) -> Option<Self> {
        let mut s = url.trim();
        if let Some(i) = s.find('#') {
            s = &s[..i];
        }
        if let Some(i) = s.find('?') {
            s = &s[..i];
        }
        let s = s
            .strip_prefix("https://")
            .or_else(|| s.strip_prefix("http://"))
            .unwrap_or(s);
        let mut parts = s.split('/').filter(|p| !p.is_empty());
        let host = parts.next()?.to_ascii_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
        let segs: Vec<&str> = parts.collect();

        if host == "crates.io" {
            return match segs.as_slice() {
                ["crates", name, ..] => Some(ReadmeSource::Crate(name.to_string())),
                _ => None,
            };
        }

        let (owner, repo, rest): (String, &str, &[&str]) = if host.contains("gitlab") {
            // GitLab projects can sit in nested groups; `/-/` starts the route part
            let end = segs.iter().position(|p| *p == "-").unwrap_or(segs.len());
            if end < 2 {
                return None;
            }
            (segs[..end - 1].join("/"), segs[end - 1], segs.get(end + 1..).unwrap_or(&[]))
        } else {
            if segs.len() < 2 {
                return None;
            }
            (segs[0].to_string(), segs[1], &segs[2..])
        };
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        if repo.is_empty() {
            return None;
        }

        // `tree|blob/<ref>/<path>` (GitHub, GitLab) or `src/branch|tag|commit/<ref>/<path>` (Forgejo)
        let (git_ref, path, points_at_file): (Option<String>, &[&str], bool) = match rest {
            [kind, r, path @ ..] if *kind == "tree" || *kind == "blob" => {
                (Some(r.to_string()), path, *kind == "blob")
            }
            ["src", kind, r, path @ ..] if matches!(*kind, "branch" | "tag" | "commit") => {
                let file = path.last().is_some_and(|n| n.contains('.') || is_readme_name(n));
                (Some(r.to_string()), path, file)
            }
            _ => (None, &[], false),
        };
        let joined = path.join("/");
        let (dir, file) = if points_at_file {
            let (parent, name) = joined.rsplit_once('/').unwrap_or(("", joined.as_str()));
            (parent.to_string(), is_markdown_name(name).then(|| joined.clone()))
        } else {
            (joined.clone(), None)
        };

        Some(ReadmeSource::Repo(RepoRef {
            host,
            owner,
            repo: repo.to_string(),
            git_ref,
            dir,
            file,
        }))
    }

    /// Stable cache key, e.g. `github.com/ratatui/ratatui`.
    pub fn slug(&self) -> String {
        match self {
            ReadmeSource::Crate(name) => format!("crates.io/{}", name.to_ascii_lowercase()),
            ReadmeSource::Repo(r) => {
                let mut s = format!("{}/{}/{}", r.host, r.owner, r.repo);
                if !r.dir.is_empty() {
                    s.push('/');
                    s.push_str(&r.dir);
                }
                s.to_ascii_lowercase()
            }
        }
    }

    pub fn host(&self) -> &str {
        match self {
            ReadmeSource::Crate(_) => "crates.io",
            ReadmeSource::Repo(r) => &r.host,
        }
    }
}

fn is_readme_name(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("readme")
}

fn is_markdown_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    is_readme_name(&lower)
        || [".md", ".markdown", ".mdown", ".mkd", ".mkdn"]
            .iter()
            .any(|ext| lower.ends_with(ext))
}

// ---------------------------------------------------------------------------
// Cache layout: downloads/readmes/<host>/<owner>/<repo>[/<dir>]/README.md
// ---------------------------------------------------------------------------

pub fn readmes_dir() -> PathBuf {
    super::actions::downloads_dir().join("readmes")
}

fn index_path() -> PathBuf {
    readmes_dir().join("index.json")
}

pub fn cache_path(slug: &str) -> PathBuf {
    let mut path = readmes_dir();
    for seg in slug.split('/') {
        path.push(sanitize_segment(seg));
    }
    path.push("README.md");
    path
}

/// Keeps cache paths inside downloads/readmes whatever the link contains.
fn sanitize_segment(seg: &str) -> String {
    let s: String = seg
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' })
        .collect();
    if s.is_empty() || s == "." || s == ".." {
        "_".to_string()
    } else {
        s
    }
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), n));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn is_stale(fetched_at: u64, now: u64) -> bool {
    now.saturating_sub(fetched_at) >= STALE_AFTER_SECS
}

pub fn format_age(secs: u64) -> String {
    let plural = |n: u64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    match secs {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => plural(secs / 3600, "hour"),
        _ => plural(secs / 86_400, "day"),
    }
}

pub fn format_size(bytes: usize) -> String {
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1_048_575 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

// ---------------------------------------------------------------------------
// Index (downloads/readmes/index.json) — what was fetched and when
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum EntryStatus {
    Found,
    /// The repository has no README; remembered so it isn't re-requested every time
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexEntry {
    status: EntryStatus,
    fetched_at: u64,
    /// Repository link the README was requested for
    #[serde(default)]
    source: String,
    /// URL the README was actually downloaded from
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default)]
    bytes: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    entries: BTreeMap<String, IndexEntry>,
}

static INDEX: Mutex<Option<Index>> = Mutex::new(None);

fn with_index<R>(f: impl FnOnce(&mut Index) -> R) -> R {
    let mut guard = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(load_index))
}

fn load_index() -> Index {
    let Ok(text) = std::fs::read_to_string(index_path()) else {
        return Index::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|e| {
        logging::warn(&format!("README: index.json is unreadable ({e}) — starting a new one"));
        Index::default()
    })
}

fn save_index(idx: &Index) {
    match serde_json::to_string_pretty(idx) {
        Ok(text) => {
            if let Err(e) = write_atomic(&index_path(), text.as_bytes()) {
                logging::warn(&format!("README: couldn't write index.json: {e}"));
            }
        }
        Err(e) => logging::warn(&format!("README: couldn't serialise index.json: {e}")),
    }
}

pub fn flush_index() {
    with_index(|idx| save_index(idx));
}

fn update_index(slug: &str, entry: IndexEntry, persist: bool) {
    with_index(|idx| {
        idx.version = INDEX_VERSION;
        idx.entries.insert(slug.to_string(), entry);
        if persist {
            save_index(idx);
        }
    });
}

#[derive(Debug, Clone)]
pub enum CacheState {
    Fresh { markdown: String, fetched_at: u64 },
    /// Older than a week — show it, but refresh in the background
    Stale { markdown: String, fetched_at: u64 },
    /// Checked recently and the repository has no README
    KnownMissing,
    Absent,
}

pub fn cache_lookup(slug: &str) -> CacheState {
    let Some(entry) = with_index(|idx| idx.entries.get(slug).cloned()) else {
        return CacheState::Absent;
    };
    let stale = is_stale(entry.fetched_at, now_secs());
    match entry.status {
        EntryStatus::Found => match std::fs::read_to_string(cache_path(slug)) {
            Ok(markdown) if stale => CacheState::Stale { markdown, fetched_at: entry.fetched_at },
            Ok(markdown) => CacheState::Fresh { markdown, fetched_at: entry.fetched_at },
            // Deleted by hand — fetch it again
            Err(_) => CacheState::Absent,
        },
        EntryStatus::Missing if stale => CacheState::Absent,
        EntryStatus::Missing => CacheState::KnownMissing,
    }
}

/// Freshness check for the download job that doesn't read the README itself.
fn is_up_to_date(slug: &str) -> bool {
    let entry = with_index(|idx| idx.entries.get(slug).map(|e| (e.status, e.fetched_at)));
    match entry {
        Some((status, at)) if !is_stale(at, now_secs()) => {
            status == EntryStatus::Missing || cache_path(slug).is_file()
        }
        _ => false,
    }
}

/// Save a fetch result to disk and the index. Failures are not recorded, so the
/// last good copy stays in place.
fn store(slug: &str, source_url: &str, outcome: &FetchOutcome, persist: bool) {
    let entry = match outcome {
        FetchOutcome::Found { markdown, url } => {
            if let Err(e) = write_atomic(&cache_path(slug), markdown.as_bytes()) {
                logging::warn(&format!("README: couldn't save {slug}: {e}"));
                return;
            }
            IndexEntry {
                status: EntryStatus::Found,
                fetched_at: now_secs(),
                source: source_url.to_string(),
                url: Some(url.clone()),
                bytes: markdown.len() as u64,
            }
        }
        FetchOutcome::NotFound => IndexEntry {
            status: EntryStatus::Missing,
            fetched_at: now_secs(),
            source: source_url.to_string(),
            url: None,
            bytes: 0,
        },
        FetchOutcome::Offline(_) | FetchOutcome::Failed(_) => return,
    };
    update_index(slug, entry, persist);
}

// ---------------------------------------------------------------------------
// Fetching
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum FetchOutcome {
    Found { markdown: String, url: String },
    NotFound,
    /// The network or host couldn't be reached at all
    Offline(String),
    Failed(String),
}

enum Attempt {
    Got(String),
    Missing,
    Limited(u16),
    Offline(String),
    Error(String),
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(20))
            .user_agent(concat!("tuiOS-readme-viewer/", env!("CARGO_PKG_VERSION")))
            .build()
    })
}

fn get(url: &str, accept: Option<&str>) -> Attempt {
    let mut req = agent().get(url);
    if let Some(accept) = accept {
        req = req.set("Accept", accept);
    }
    match req.call() {
        Ok(resp) => {
            // Hosts that answer unknown paths with a web page instead of a 404
            if resp.content_type().eq_ignore_ascii_case("text/html") {
                return Attempt::Missing;
            }
            match resp.into_string() {
                Ok(body) => Attempt::Got(body),
                Err(e) => Attempt::Error(format!("couldn't read the response: {e}")),
            }
        }
        Err(ureq::Error::Status(404 | 410, _)) => Attempt::Missing,
        Err(ureq::Error::Status(code @ (403 | 429), _)) => Attempt::Limited(code),
        Err(ureq::Error::Status(code, _)) => Attempt::Error(format!("HTTP {code}")),
        Err(ureq::Error::Transport(t)) => Attempt::Offline(t.to_string()),
    }
}

/// Try each URL in turn. Some(outcome) means stop: found it, or the network is down.
fn try_urls(urls: &[String], accept: Option<&str>, last_error: &mut Option<String>) -> Option<FetchOutcome> {
    for url in urls {
        match get(url, accept) {
            Attempt::Got(markdown) => {
                return Some(FetchOutcome::Found { markdown, url: url.clone() });
            }
            Attempt::Offline(e) => return Some(FetchOutcome::Offline(e)),
            Attempt::Limited(code) => *last_error = Some(format!("HTTP {code} (rate limited)")),
            Attempt::Error(e) => *last_error = Some(e),
            Attempt::Missing => {}
        }
    }
    None
}

fn dir_prefix(dir: &str) -> String {
    if dir.is_empty() { String::new() } else { format!("{dir}/") }
}

pub fn fetch(source: &ReadmeSource) -> FetchOutcome {
    match source {
        ReadmeSource::Crate(name) => fetch_crate(name),
        ReadmeSource::Repo(r) => fetch_repo(r),
    }
}

fn fetch_repo(r: &RepoRef) -> FetchOutcome {
    if r.host == "github.com" {
        fetch_github(r)
    } else if r.host.contains("gitlab") {
        fetch_gitlab(r)
    } else {
        fetch_forgejo(r)
    }
}

fn fetch_github(r: &RepoRef) -> FetchOutcome {
    let git_ref = r.git_ref.as_deref().unwrap_or("HEAD");
    let raw = |path: &str| {
        format!("https://raw.githubusercontent.com/{}/{}/{}/{}", r.owner, r.repo, git_ref, path)
    };
    let dir = dir_prefix(&r.dir);
    let mut last_error = None;

    // Most repos have README.md at the root, which raw.githubusercontent.com serves
    // without touching the 60-requests-an-hour API limit.
    let mut first = Vec::new();
    if let Some(file) = &r.file {
        first.push(raw(file));
    }
    first.push(raw(&format!("{dir}README.md")));
    if let Some(done) = try_urls(&first, None, &mut last_error) {
        return done;
    }

    // The API finds any README variant (readme.md, README.rst, ...)
    let mut api = format!("https://api.github.com/repos/{}/{}/readme", r.owner, r.repo);
    if !r.dir.is_empty() {
        api.push('/');
        api.push_str(&r.dir);
    }
    if let Some(g) = &r.git_ref {
        api.push_str("?ref=");
        api.push_str(g);
    }
    let rate_limited = match get(&api, Some("application/vnd.github.raw")) {
        Attempt::Got(markdown) => return FetchOutcome::Found { markdown, url: api },
        Attempt::Missing => return FetchOutcome::NotFound,
        Attempt::Offline(e) => return FetchOutcome::Offline(e),
        Attempt::Limited(code) => {
            logging::info(&format!(
                "README: GitHub API returned {code} for {}/{} — guessing file names instead",
                r.owner, r.repo
            ));
            true
        }
        Attempt::Error(e) => {
            last_error = Some(e);
            false
        }
    };

    let guesses: Vec<String> = ["readme.md", "Readme.md", "README.MD", "README.markdown", "README"]
        .iter()
        .map(|name| raw(&format!("{dir}{name}")))
        .collect();
    if let Some(done) = try_urls(&guesses, None, &mut last_error) {
        return done;
    }
    if rate_limited {
        // Don't record "no README" when the one lookup that would know was refused
        return FetchOutcome::Failed("GitHub rate limit reached — try again in an hour".to_string());
    }
    last_error.map_or(FetchOutcome::NotFound, FetchOutcome::Failed)
}

fn fetch_gitlab(r: &RepoRef) -> FetchOutcome {
    let base = format!("https://{}/{}/{}", r.host, r.owner, r.repo);
    let git_ref = r.git_ref.as_deref().unwrap_or("HEAD");
    let dir = dir_prefix(&r.dir);
    let mut last_error = None;

    let mut first = Vec::new();
    if let Some(file) = &r.file {
        first.push(format!("{base}/-/raw/{git_ref}/{file}"));
    }
    if !r.dir.is_empty() || r.git_ref.is_some() {
        first.push(format!("{base}/-/raw/{git_ref}/{dir}README.md"));
    }
    if let Some(done) = try_urls(&first, None, &mut last_error) {
        return done;
    }

    if r.dir.is_empty() {
        let project = format!("{}/{}", r.owner, r.repo).replace('/', "%2F");
        let api = format!("https://{}/api/v4/projects/{project}", r.host);
        match get(&api, Some("application/json")) {
            Attempt::Got(body) => {
                let readme_url = serde_json::from_str::<serde_json::Value>(&body)
                    .ok()
                    .and_then(|v| v.get("readme_url")?.as_str().map(str::to_string));
                match readme_url {
                    Some(url) => {
                        let raw = url.replacen("/-/blob/", "/-/raw/", 1);
                        if let Some(done) = try_urls(&[raw], None, &mut last_error) {
                            return done;
                        }
                    }
                    None => return FetchOutcome::NotFound,
                }
            }
            Attempt::Offline(e) => return FetchOutcome::Offline(e),
            Attempt::Limited(code) => last_error = Some(format!("HTTP {code} (rate limited)")),
            Attempt::Error(e) => last_error = Some(e),
            Attempt::Missing => {}
        }
    }

    let guesses: Vec<String> = ["README.md", "readme.md", "README"]
        .iter()
        .map(|name| format!("{base}/-/raw/{git_ref}/{dir}{name}"))
        .collect();
    if let Some(done) = try_urls(&guesses, None, &mut last_error) {
        return done;
    }
    last_error.map_or(FetchOutcome::NotFound, FetchOutcome::Failed)
}

/// Codeberg and other Forgejo/Gitea hosts; unknown hosts fall back to GitLab-style URLs.
fn fetch_forgejo(r: &RepoRef) -> FetchOutcome {
    let api = format!("https://{}/api/v1/repos/{}/{}/raw/", r.host, r.owner, r.repo);
    let query = r.git_ref.as_ref().map(|g| format!("?ref={g}")).unwrap_or_default();
    let dir = dir_prefix(&r.dir);
    let mut names: Vec<String> = r.file.iter().cloned().collect();
    names.extend(["README.md", "readme.md", "Readme.md", "README"].iter().map(|n| format!("{dir}{n}")));
    let urls: Vec<String> = names.iter().map(|n| format!("{api}{n}{query}")).collect();
    let mut last_error = None;
    if let Some(done) = try_urls(&urls, None, &mut last_error) {
        return done;
    }
    match fetch_gitlab(r) {
        FetchOutcome::NotFound => last_error.map_or(FetchOutcome::NotFound, FetchOutcome::Failed),
        other => other,
    }
}

fn fetch_crate(name: &str) -> FetchOutcome {
    let api = format!("https://crates.io/api/v1/crates/{name}");
    match get(&api, Some("application/json")) {
        Attempt::Got(body) => {
            let repo = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("crate")?.get("repository")?.as_str().map(str::to_string));
            match repo.as_deref().and_then(ReadmeSource::parse) {
                Some(ReadmeSource::Repo(r)) => fetch_repo(&r),
                _ => FetchOutcome::NotFound,
            }
        }
        Attempt::Missing => FetchOutcome::NotFound,
        Attempt::Offline(e) => FetchOutcome::Offline(e),
        Attempt::Limited(code) => FetchOutcome::Failed(format!("crates.io returned HTTP {code}")),
        Attempt::Error(e) => FetchOutcome::Failed(e),
    }
}

fn log_outcome(slug: &str, outcome: &FetchOutcome, took: Duration) {
    match outcome {
        FetchOutcome::Found { markdown, url } => logging::info(&format!(
            "README: ✓ {slug} — {} from {url} in {} ms",
            format_size(markdown.len()),
            took.as_millis()
        )),
        FetchOutcome::NotFound => logging::info(&format!("README: {slug} has no README")),
        FetchOutcome::Offline(e) => logging::warn(&format!("README: {slug} — network unreachable: {e}")),
        FetchOutcome::Failed(e) => logging::warn(&format!("README: {slug} — fetch failed: {e}")),
    }
}

pub type FetchJob = Arc<Mutex<Option<FetchOutcome>>>;

/// Fetch one README on a background thread; the thread also writes the cache.
pub fn spawn_fetch(source: ReadmeSource, slug: String, source_url: String) -> FetchJob {
    let job: FetchJob = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&job);
    std::thread::spawn(move || {
        let started = Instant::now();
        let outcome = fetch(&source);
        store(&slug, &source_url, &outcome, true);
        log_outcome(&slug, &outcome, started.elapsed());
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
    });
    job
}

// ---------------------------------------------------------------------------
// "Download READMEs" install-queue job
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct DownloadTarget {
    pub slug: String,
    pub source: ReadmeSource,
    pub url: String,
}

/// Parse and de-duplicate repository links (several apps can share one repository).
pub fn collect_targets<S: AsRef<str>>(urls: &[S]) -> Vec<DownloadTarget> {
    let mut seen = HashSet::new();
    urls.iter()
        .filter_map(|u| {
            let url = u.as_ref();
            let source = ReadmeSource::parse(url)?;
            let slug = source.slug();
            seen.insert(slug.clone()).then(|| DownloadTarget { slug, source, url: url.to_string() })
        })
        .collect()
}

/// Live progress of the download job, shown on the browser's button.
#[derive(Debug, Clone, Default)]
pub struct ReadmeProgress {
    pub done: Arc<AtomicUsize>,
    pub total: Arc<AtomicUsize>,
}

impl ReadmeProgress {
    pub fn counts(&self) -> (usize, usize) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }
}

pub struct DownloadJob {
    /// Repository links of the apps registered in the App Store
    pub store_urls: Vec<String>,
    /// Awesome Ratatui links; None when the browser hasn't loaded the list yet
    pub awesome_urls: Option<Vec<String>>,
    pub progress: ReadmeProgress,
    pub output: Arc<Mutex<Vec<String>>>,
    pub done: Arc<AtomicBool>,
    pub success: Arc<AtomicBool>,
    pub warning: Arc<Mutex<Option<String>>>,
}

pub fn spawn_download_all(job: DownloadJob) {
    std::thread::spawn(move || {
        let ok = run_download_all(&job);
        job.success.store(ok, Ordering::Relaxed);
        job.done.store(true, Ordering::Relaxed);
    });
}

fn run_download_all(job: &DownloadJob) -> bool {
    let say = |line: String| super::actions::push_output(&job.output, line);

    let mut urls = job.store_urls.clone();
    match &job.awesome_urls {
        Some(list) => urls.extend(list.iter().cloned()),
        None => {
            say("Loading the Awesome Ratatui list…".to_string());
            match super::awesome_ratatui_manager::load_or_fetch() {
                Ok((apps, _)) => urls.extend(apps.into_iter().map(|a| a.repo_url)),
                Err(e) => say(format!(
                    "⚠ Couldn't load the Awesome Ratatui list ({e}) — App Store apps only"
                )),
            }
        }
    }
    let no_repo = urls.iter().filter(|u| ReadmeSource::parse(u).is_none()).count();
    let (todo, up_to_date): (Vec<_>, Vec<_>) =
        collect_targets(&urls).into_iter().partition(|t| !is_up_to_date(&t.slug));
    let total = todo.len();

    say(format!(
        "{} repositories · {} to download · {} already up to date",
        total + up_to_date.len(),
        total,
        up_to_date.len()
    ));
    if no_repo > 0 {
        say(format!("– {no_repo} link(s) aren't repositories and were skipped"));
    }
    logging::info(&format!(
        "README: download all — {total} to fetch, {} up to date, {no_repo} without a repository",
        up_to_date.len()
    ));
    job.progress.done.store(0, Ordering::Relaxed);
    job.progress.total.store(total, Ordering::Relaxed);
    if total == 0 {
        say("✓ Every README is already up to date".to_string());
        return true;
    }

    let next = AtomicUsize::new(0);
    let found = AtomicUsize::new(0);
    let missing = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let net_failures = AtomicUsize::new(0);
    let width = total.to_string().len();

    std::thread::scope(|scope| {
        for _ in 0..DOWNLOAD_WORKERS.min(total) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(target) = todo.get(i) else { break };
                let offline = net_failures.load(Ordering::Relaxed) >= OFFLINE_AFTER_FAILURES;
                let outcome = if offline {
                    FetchOutcome::Offline("skipped — the network looks unreachable".to_string())
                } else {
                    let started = Instant::now();
                    let outcome = fetch(&target.source);
                    store(&target.slug, &target.url, &outcome, false);
                    log_outcome(&target.slug, &outcome, started.elapsed());
                    outcome
                };
                let n = job.progress.done.fetch_add(1, Ordering::Relaxed) + 1;
                let line = match &outcome {
                    FetchOutcome::Found { markdown, .. } => {
                        found.fetch_add(1, Ordering::Relaxed);
                        net_failures.store(0, Ordering::Relaxed);
                        format!("[{n:>width$}/{total}] ✓ {} ({})", target.slug, format_size(markdown.len()))
                    }
                    FetchOutcome::NotFound => {
                        missing.fetch_add(1, Ordering::Relaxed);
                        net_failures.store(0, Ordering::Relaxed);
                        format!("[{n:>width$}/{total}] – {} — no README", target.slug)
                    }
                    FetchOutcome::Offline(e) => {
                        failed.fetch_add(1, Ordering::Relaxed);
                        if !offline {
                            net_failures.fetch_add(1, Ordering::Relaxed);
                        }
                        format!("[{n:>width$}/{total}] ✗ {} — {e}", target.slug)
                    }
                    FetchOutcome::Failed(e) => {
                        failed.fetch_add(1, Ordering::Relaxed);
                        net_failures.store(0, Ordering::Relaxed);
                        format!("[{n:>width$}/{total}] ✗ {} — {e}", target.slug)
                    }
                };
                say(line);
                if n % INDEX_FLUSH_EVERY == 0 {
                    flush_index();
                }
            });
        }
    });
    flush_index();

    let (found, missing, failed) = (found.into_inner(), missing.into_inner(), failed.into_inner());
    say(String::new());
    say(format!(
        "Downloaded {found} · {missing} without a README · {failed} failed · {} already up to date",
        up_to_date.len()
    ));
    say(format!("Saved to {}", readmes_dir().display()));
    logging::info(&format!(
        "README: download all finished — {found} downloaded, {missing} without a README, {failed} failed"
    ));
    if failed == 0 {
        return true;
    }
    if found + missing == 0 {
        say("✗ Nothing could be downloaded — check your internet connection".to_string());
        logging::warn("README: download all failed — no README could be fetched");
        return false;
    }
    if let Ok(mut w) = job.warning.lock() {
        *w = Some(format!("{failed} README(s) couldn't be downloaded — see the log"));
    }
    true
}

// ---------------------------------------------------------------------------
// Viewer state
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadmeOrigin {
    /// App Store Details pane
    Details,
    /// Awesome Ratatui browser's detail view
    Browser,
}

#[derive(Debug, Clone)]
pub enum ReadmeContent {
    Loading,
    Ready(String),
    /// Nothing to show and nothing worth retrying, e.g. the repo has no README
    Unavailable(String),
    Failed(String),
}

pub const BUTTONS: [&str; 3] = ["← Back", "↻ Refresh", "Open in md-tui"];
pub const BUTTON_BACK: usize = 0;
pub const BUTTON_REFRESH: usize = 1;
pub const BUTTON_MDTUI: usize = 2;

/// Registry key of md-tui, the optional external viewer.
pub const MDTUI_KEY: &str = "md-tui";

#[derive(Debug, Clone)]
struct RenderCache {
    width: u16,
    version: u64,
    accent: Color,
    lines: Vec<Line<'static>>,
}

#[derive(Debug, Clone)]
pub struct ReadmeView {
    pub origin: ReadmeOrigin,
    /// App key (Details) or repository URL (browser) the view belongs to
    pub key: String,
    pub label: String,
    pub repo_url: String,
    pub source: Option<ReadmeSource>,
    pub slug: Option<String>,
    pub content: ReadmeContent,
    /// Showing a cached copy while a newer one is fetched
    pub refreshing: bool,
    pub fetched_at: Option<u64>,
    /// Status line under the buttons; true marks it as a warning
    pub note: Option<(String, bool)>,
    pub scroll: usize,
    pub button_cursor: usize,
    job: Option<FetchJob>,
    /// Bumped whenever the Markdown changes, to invalidate the render cache
    version: u64,
    render_cache: RefCell<Option<RenderCache>>,
    /// Geometry recorded by the renderer so key handling can clamp scrolling
    pub view_height: Cell<usize>,
    pub total_lines: Cell<usize>,
}

impl ReadmeView {
    pub fn open(origin: ReadmeOrigin, key: &str, label: &str, repo_url: &str) -> Self {
        let source = ReadmeSource::parse(repo_url);
        let slug = source.as_ref().map(|s| s.slug());
        let mut view = Self {
            origin,
            key: key.to_string(),
            label: label.to_string(),
            repo_url: repo_url.to_string(),
            source,
            slug: slug.clone(),
            content: ReadmeContent::Loading,
            refreshing: false,
            fetched_at: None,
            note: None,
            scroll: 0,
            button_cursor: BUTTON_BACK,
            job: None,
            version: 0,
            render_cache: RefCell::new(None),
            view_height: Cell::new(0),
            total_lines: Cell::new(0),
        };
        let Some(slug) = slug else {
            logging::info(&format!("README: {label} has no repository link ({repo_url:?})"));
            view.content = ReadmeContent::Unavailable(if repo_url.trim().is_empty() {
                "This app has no repository link, so there is no README to show.".to_string()
            } else {
                format!("No repository link — README not available.\n\nLink: {repo_url}")
            });
            return view;
        };
        match cache_lookup(&slug) {
            CacheState::Fresh { markdown, fetched_at } => {
                logging::info(&format!("README: opened {slug} from cache"));
                view.content = ReadmeContent::Ready(markdown);
                view.fetched_at = Some(fetched_at);
            }
            CacheState::Stale { markdown, fetched_at } => {
                logging::info(&format!("README: opened {slug} from cache (over a week old — refreshing)"));
                view.content = ReadmeContent::Ready(markdown);
                view.fetched_at = Some(fetched_at);
                view.start_fetch();
            }
            CacheState::KnownMissing => {
                logging::info(&format!("README: {slug} is known to have no README"));
                view.content = ReadmeContent::Unavailable(
                    "This repository has no README.\n\nSelect ↻ Refresh to check again.".to_string(),
                );
            }
            CacheState::Absent => {
                logging::info(&format!("README: {slug} isn't cached — fetching"));
                view.start_fetch();
            }
        }
        view
    }

    fn start_fetch(&mut self) {
        let (Some(source), Some(slug)) = (self.source.clone(), self.slug.clone()) else {
            return;
        };
        if matches!(self.content, ReadmeContent::Ready(_)) {
            self.refreshing = true;
        } else {
            self.content = ReadmeContent::Loading;
        }
        self.note = None;
        self.job = Some(spawn_fetch(source, slug, self.repo_url.clone()));
    }

    pub fn refresh(&mut self) {
        if self.job.is_some() || self.source.is_none() {
            return;
        }
        logging::info(&format!("README: refreshing {}", self.slug.as_deref().unwrap_or("?")));
        self.start_fetch();
    }

    pub fn is_fetching(&self) -> bool {
        self.job.is_some()
    }

    /// Pick up a finished background fetch. Returns true when the view changed.
    pub fn poll(&mut self) -> bool {
        let Some(job) = &self.job else { return false };
        let outcome = job.try_lock().ok().and_then(|mut slot| slot.take());
        let Some(outcome) = outcome else { return false };
        self.job = None;
        self.refreshing = false;
        let had_copy = matches!(self.content, ReadmeContent::Ready(_));
        match outcome {
            FetchOutcome::Found { markdown, .. } => {
                let changed = !matches!(&self.content, ReadmeContent::Ready(old) if *old == markdown);
                if changed {
                    self.version += 1;
                }
                self.content = ReadmeContent::Ready(markdown);
                self.fetched_at = Some(now_secs());
                if had_copy {
                    let msg = if changed { "✓ Updated to the latest README" } else { "✓ Already up to date" };
                    self.note = Some((msg.to_string(), false));
                }
            }
            FetchOutcome::NotFound if had_copy => {
                self.note = Some((
                    "The repository no longer has a README — showing the cached copy".to_string(),
                    true,
                ));
            }
            FetchOutcome::NotFound => {
                self.content = ReadmeContent::Unavailable("This repository has no README.".to_string());
            }
            FetchOutcome::Offline(msg) | FetchOutcome::Failed(msg) if had_copy => {
                let age = self
                    .fetched_at
                    .map(|t| format_age(now_secs().saturating_sub(t)))
                    .unwrap_or_else(|| "earlier".to_string());
                self.note = Some((format!("Couldn't refresh ({msg}) — showing the copy from {age}"), true));
            }
            FetchOutcome::Offline(msg) => {
                self.content = ReadmeContent::Failed(format!(
                    "Couldn't reach the server — are you offline?\n\n{msg}"
                ));
            }
            FetchOutcome::Failed(msg) => self.content = ReadmeContent::Failed(msg),
        }
        true
    }

    /// Status shown at the right of the header.
    pub fn status_text(&self) -> String {
        match (&self.content, self.fetched_at) {
            (ReadmeContent::Loading, _) => "Fetching…".to_string(),
            _ if self.refreshing => "Refreshing…".to_string(),
            (ReadmeContent::Ready(_), Some(t)) => {
                format!("fetched {}", format_age(now_secs().saturating_sub(t)))
            }
            _ => String::new(),
        }
    }

    /// The cached README file, if there is one to hand to md-tui.
    pub fn cache_file(&self) -> Option<PathBuf> {
        if !matches!(self.content, ReadmeContent::Ready(_)) {
            return None;
        }
        let path = cache_path(self.slug.as_ref()?);
        path.is_file().then_some(path)
    }

    /// Rendered Markdown for the given width, re-rendered only when something changed.
    pub fn rendered_lines(&self, width: u16, accent: Color) -> Option<Ref<'_, Vec<Line<'static>>>> {
        let ReadmeContent::Ready(markdown) = &self.content else { return None };
        let cached = matches!(
            &*self.render_cache.borrow(),
            Some(c) if c.width == width && c.version == self.version && c.accent == accent
        );
        if !cached {
            let lines = super::readme_markdown::render_markdown(markdown, width as usize, accent);
            *self.render_cache.borrow_mut() = Some(RenderCache { width, version: self.version, accent, lines });
        }
        Some(Ref::map(self.render_cache.borrow(), |c| {
            &c.as_ref().expect("render cache was filled above").lines
        }))
    }

    pub fn max_scroll(&self) -> usize {
        self.total_lines.get().saturating_sub(self.view_height.get())
    }

    pub fn page_size(&self) -> isize {
        self.view_height.get().saturating_sub(1).max(1) as isize
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let max = self.max_scroll() as isize;
        let current = (self.scroll as isize).min(max);
        self.scroll = (current + delta).clamp(0, max) as usize;
    }

    pub fn scroll_to_end(&mut self) {
        self.scroll = self.max_scroll();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(url: &str) -> RepoRef {
        match ReadmeSource::parse(url) {
            Some(ReadmeSource::Repo(r)) => r,
            other => panic!("{url} parsed as {other:?}"),
        }
    }

    fn slug(url: &str) -> String {
        ReadmeSource::parse(url).expect(url).slug()
    }

    #[test]
    fn parses_github_links_with_extras() {
        assert_eq!(slug("https://github.com/orf/gping/"), "github.com/orf/gping");
        assert_eq!(slug("https://github.com/MAIF/yozefu/"), "github.com/maif/yozefu");
        assert_eq!(slug("https://github.com/wcampbell0x2a/adsb_deku#radar-tui"), "github.com/wcampbell0x2a/adsb_deku");
        assert_eq!(slug("http://www.github.com/ratatui/ratatui.git"), "github.com/ratatui/ratatui");

        let r = repo("https://github.com/dividebysandwich/sparkplayer/tree/main");
        assert_eq!((r.git_ref.as_deref(), r.dir.as_str(), r.file.as_deref()), (Some("main"), "", None));

        // A link to the root README keys the same as the repository itself
        let r = repo("https://github.com/hcavarsan/kftray/blob/main/README.md#kftui");
        assert_eq!(r.file.as_deref(), Some("README.md"));
        assert_eq!(slug("https://github.com/hcavarsan/kftray/blob/main/README.md#kftui"), "github.com/hcavarsan/kftray");

        let r = repo("https://github.com/o/r/tree/dev/crates/tui");
        assert_eq!((r.git_ref.as_deref(), r.dir.as_str()), (Some("dev"), "crates/tui"));
        assert_eq!(slug("https://github.com/o/r/tree/dev/crates/tui"), "github.com/o/r/crates/tui");
    }

    #[test]
    fn parses_gitlab_forgejo_and_crates() {
        let r = repo("https://gitlab.com/thom-cameron/isw");
        assert_eq!((r.owner.as_str(), r.repo.as_str()), ("thom-cameron", "isw"));
        let r = repo("https://gitlab.com/group/sub/proj/-/tree/main/docs");
        assert_eq!((r.owner.as_str(), r.repo.as_str(), r.dir.as_str()), ("group/sub", "proj", "docs"));

        assert_eq!(slug("https://codeberg.org/kdwarn/pgtui"), "codeberg.org/kdwarn/pgtui");
        let r = repo("https://codeberg.org/o/r/src/branch/main/README.md");
        assert_eq!((r.dir.as_str(), r.file.as_deref()), ("", Some("README.md")));

        assert_eq!(
            ReadmeSource::parse("https://crates.io/crates/taskfinder"),
            Some(ReadmeSource::Crate("taskfinder".to_string()))
        );
        assert_eq!(slug("https://crates.io/crates/taskfinder"), "crates.io/taskfinder");
    }

    #[test]
    fn rejects_links_without_a_repository() {
        assert_eq!(ReadmeSource::parse("https://mddock.com"), None);
        assert_eq!(ReadmeSource::parse(""), None);
        assert_eq!(ReadmeSource::parse("https://github.com/only-owner"), None);
    }

    #[test]
    fn cache_paths_stay_inside_the_readme_folder() {
        assert_eq!(sanitize_segment(".."), "_");
        assert_eq!(sanitize_segment(""), "_");
        assert_eq!(sanitize_segment("a b:c"), "a_b_c");
        let path = cache_path("github.com/../../etc");
        assert!(path.starts_with(readmes_dir()));
        assert!(!path.components().any(|c| c == std::path::Component::ParentDir));
    }

    #[test]
    fn staleness_uses_a_seven_day_window() {
        let now = 10 * STALE_AFTER_SECS;
        assert!(!is_stale(now - STALE_AFTER_SECS + 1, now));
        assert!(is_stale(now - STALE_AFTER_SECS, now));
        // Clock skew: a timestamp in the future counts as fresh
        assert!(!is_stale(now + 60, now));
    }

    #[test]
    fn download_targets_are_deduplicated_by_slug() {
        let urls = [
            "https://github.com/a/reeve",
            "https://github.com/A/Reeve/",
            "https://mddock.com",
            "https://gitlab.com/x/y",
        ];
        let targets = collect_targets(&urls);
        let slugs: Vec<_> = targets.iter().map(|t| t.slug.as_str()).collect();
        assert_eq!(slugs, ["github.com/a/reeve", "gitlab.com/x/y"]);
    }
}
