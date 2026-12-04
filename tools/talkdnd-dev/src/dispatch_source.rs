//! `talkdnd-dev dispatch-source collect|poll`.
//!
//! Read-only GitHub source for the `github` base: it reads open Issues, their
//! `ORCH-DISPATCH-META` / `ORCH-TASK-REGISTRY` blocks and the changed files of
//! open PRs, and prints a snapshot in the exact TSV format that
//! `dispatch-preview` consumes. GitHub stays the single source of task state;
//! this command only reads, never comments, labels, claims or pushes, and it
//! never launches another agent.
//!
//! Trust rules (see `tools/talkdnd-dev/README.md`, "dispatch-source 输入约定"):
//! the registry block wins over the dispatch metadata when both name a status,
//! a `CLAIM:` comment or an open PR on the registered branch makes a task
//! non-selectable no matter what its status label says, and a task without the
//! `auto-dispatch` opt-in is never a candidate. Manual tasks (no metadata and
//! no dispatch label) are listed as ignored so their absence from the
//! candidate set is visible instead of silent.
//!
//! Failing closed: an unreadable page, an unusable status, a candidate
//! without locked paths and any invalid path or dependency refuse the whole
//! snapshot (exit 1) rather than previewing a half-understood state. Registry
//! drift (a registered `head_sha` that no longer matches the open PR, or a
//! registry older than the issue) is reported as a diagnostic while the PR's
//! paths keep counting as occupied.
//!
//! `poll` repeats that read-only pass for a bounded number of rounds; it can be
//! stopped by the round limit or a stop file, and an optional state file makes
//! a restarted process resume the round counter and report whether the
//! snapshot changed. Repeated rounds are idempotent: the same remote state
//! produces byte-identical rows, so duplicate rounds add no records.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::dispatch_preview;

/// Task statuses from `kit/orchestration.md` §2.
const STATUSES: &[&str] = &[
    "PLANNED",
    "READY",
    "DISPATCHED",
    "IN_PROGRESS",
    "PR_OPEN",
    "REVIEW_READY",
    "MASTER_REVIEW",
    "APPROVED",
    "MERGED",
    "VERIFIED",
    "BLOCKED",
    "NEEDS_HUMAN_DECISION",
    "FAILED",
    "CANCELED",
];

/// Statuses that hold an activity lock on their `locked_paths`.
const LOCKED_STATUSES: &[&str] = &[
    "DISPATCHED",
    "IN_PROGRESS",
    "PR_OPEN",
    "REVIEW_READY",
    "MASTER_REVIEW",
    "APPROVED",
];

/// Dispatch priority, best first; index is the rank the preview sorts on.
const PRIORITIES: &[&str] = &["P0", "P1", "P2", "P3"];

/// Label that opts a task into automatic claiming.
const OPT_IN_LABEL: &str = "auto-dispatch";

/// Placeholder values used inside the issue blocks for "nothing here".
const EMPTY_VALUES: &[&str] = &["", "(none)", "(unclaimed)", "(pending)"];

/// JSON nesting cap: a hostile or broken payload must not blow the stack.
const MAX_JSON_DEPTH: u32 = 64;

/// Default `per_page` for `gh api` paging.
const DEFAULT_PER_PAGE: u32 = 100;

/// Default page cap; hitting it while a page is still full is reported as a
/// truncated read instead of silently previewing a partial queue.
const DEFAULT_MAX_PAGES: u32 = 10;

/// One issue comment, trimmed to the two fields the source needs.
#[derive(Debug, Clone, Default)]
struct CommentView {
    body: String,
    created_at: String,
}

/// One open issue.
#[derive(Debug, Clone, Default)]
struct IssueView {
    number: u32,
    labels: Vec<String>,
    body: String,
    updated_at: String,
    comments: Vec<CommentView>,
    /// Read only because another task depends on it (usually a closed issue).
    /// Context rows can satisfy a dependency check but can never be candidates.
    context_only: bool,
}

/// One open pull request.
#[derive(Debug, Clone, Default)]
struct PrView {
    number: u32,
    draft: bool,
    head_ref: String,
    head_sha: String,
    files: Vec<String>,
}

/// Everything the source reads, before any dispatch judgement.
#[derive(Debug, Default)]
struct Raw {
    issues: Vec<IssueView>,
    prs: Vec<PrView>,
}

/// Task facts decoded from a body's blocks plus comments and open PRs.
#[derive(Debug)]
struct Facts {
    number: u32,
    status: String,
    opt_in: bool,
    priority: Option<usize>,
    seq: Option<u32>,
    paths: Vec<String>,
    deps: Vec<u32>,
    group: String,
    branch: String,
    head_sha: String,
    registry_updated: String,
    issue_updated: String,
    latest_comment: String,
    claimed: Option<String>,
    /// Read only to resolve a dependency: never a candidate, never a lock.
    context: bool,
}

/// A rendered snapshot: the TSV rows, the `#` diagnostics, the header lines.
#[derive(Debug, Default)]
struct Snapshot {
    header: Vec<String>,
    notes: Vec<String>,
    rows: Vec<String>,
}

impl Snapshot {
    /// Exactly what `dispatch-preview` parses: rows only, one per line.
    fn rows_text(&self) -> String {
        let mut out = String::new();
        for row in &self.rows {
            out.push_str(row);
            out.push('\n');
        }
        out
    }

    /// Human-readable pass: header, diagnostics, rows, summary.
    fn render(&self) -> String {
        let mut out = String::new();
        for line in &self.header {
            push_note(&mut out, line);
        }
        for line in &self.notes {
            push_note(&mut out, line);
        }
        out.push_str("# --- snapshot (feed the whole output to dispatch-preview) ---\n");
        out.push_str(&self.rows_text());
        push_note(
            &mut out,
            &format!(
                "end: {} row(s), {} diagnostic(s); read-only, nothing was claimed or started",
                self.rows.len(),
                self.notes.len()
            ),
        );
        out
    }
}

fn push_note(out: &mut String, text: &str) {
    if text.starts_with('#') {
        out.push_str(text);
    } else {
        out.push_str("# ");
        out.push_str(text);
    }
    out.push('\n');
}

/// CLI entry: `collect` for one read, `poll` for a bounded read-only loop.
pub fn run(args: &[String]) -> Result<u8, String> {
    match args.first().map(String::as_str) {
        Some("collect") => collect(&args[1..]),
        Some("poll") => poll(&args[1..]),
        _ => {
            eprintln!("{}", usage());
            Ok(2)
        }
    }
}

pub fn usage() -> String {
    "usage: talkdnd-dev dispatch-source <collect|poll> --repo <owner/repo> [options]\n\
     \x20      --fixtures <dir>      read synthetic issues.json/prs.json instead of GitHub\n\
     \x20      --slots <n>           also print a human-only dispatch-preview section\n\
     \x20      --gh <path>           gh executable (default: gh)\n\
     \x20      --per-page <n>        page size for gh api (default: 100)\n\
     \x20      --max-pages <n>       page cap before a read is refused (default: 10)\n\
     \x20      --rounds <n>          poll rounds (default: 1)\n\
     \x20      --interval-secs <n>   sleep between poll rounds (default: 0)\n\
     \x20      --state <file>        poll resume file, outside the repository\n\
     \x20      --stop-file <file>    stop polling once this file exists"
        .to_string()
}

#[derive(Debug, Clone)]
struct Options {
    repo: Option<String>,
    fixtures: Option<PathBuf>,
    slots: Option<u32>,
    gh: String,
    per_page: u32,
    max_pages: u32,
    rounds: u32,
    interval_secs: u64,
    state: Option<PathBuf>,
    stop_file: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            repo: None,
            fixtures: None,
            slots: None,
            gh: "gh".to_string(),
            per_page: DEFAULT_PER_PAGE,
            max_pages: DEFAULT_MAX_PAGES,
            rounds: 1,
            interval_secs: 0,
            state: None,
            stop_file: None,
        }
    }
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (arg.as_str(), None),
        };
        let (value, consumed) = match inline {
            Some(value) => (value, 1),
            None => match args.get(index + 1) {
                Some(value) => (value.clone(), 2),
                None => return Err(format!("{name} needs a value\n{}", usage())),
            },
        };
        match name {
            "--repo" => opts.repo = Some(parse_repo(&value)?),
            "--fixtures" => opts.fixtures = Some(PathBuf::from(value)),
            "--slots" => opts.slots = Some(parse_number(&value, "--slots", true)?),
            "--gh" => opts.gh = value,
            "--per-page" => opts.per_page = parse_number(&value, "--per-page", false)?,
            "--max-pages" => opts.max_pages = parse_number(&value, "--max-pages", false)?,
            "--rounds" => opts.rounds = parse_number(&value, "--rounds", false)?,
            "--interval-secs" => {
                opts.interval_secs = u64::from(parse_number(&value, "--interval-secs", true)?)
            }
            "--state" => opts.state = Some(PathBuf::from(value)),
            "--stop-file" => opts.stop_file = Some(PathBuf::from(value)),
            other => return Err(format!("unknown option `{other}`\n{}", usage())),
        }
        index += consumed;
    }
    if opts.repo.is_none() && opts.fixtures.is_none() {
        return Err(format!(
            "one of --repo or --fixtures is required\n{}",
            usage()
        ));
    }
    if opts.per_page == 0 {
        return Err("--per-page must be at least 1".to_string());
    }
    if opts.rounds == 0 {
        return Err("--rounds must be at least 1".to_string());
    }
    Ok(opts)
}

/// `owner/name`, no whitespace, exactly one separator.
fn parse_repo(value: &str) -> Result<String, String> {
    let mut parts = value.split('/');
    let owner = parts.next().unwrap_or_default();
    let name = parts.next().unwrap_or_default();
    if owner.is_empty() || name.is_empty() || parts.next().is_some() {
        return Err(format!("--repo `{value}` must be `owner/name`"));
    }
    if value.chars().any(|c| c.is_whitespace() || c == ':') {
        return Err(format!("--repo `{value}` contains whitespace or `:`"));
    }
    Ok(value.to_string())
}

fn parse_number(value: &str, flag: &str, zero_ok: bool) -> Result<u32, String> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("{flag} `{value}`: expected a non-negative integer"));
    }
    let parsed: u32 = value
        .parse()
        .map_err(|_| format!("{flag} `{value}`: out of range"))?;
    if parsed == 0 && !zero_ok {
        return Err(format!("{flag} `{value}`: must be at least 1"));
    }
    Ok(parsed)
}

fn collect(args: &[String]) -> Result<u8, String> {
    let opts = parse_options(args)?;
    match snapshot(&opts) {
        Ok(snap) => {
            print!("{}", snap.render());
            if let Some(slots) = opts.slots {
                print_preview(&snap, slots);
            }
            Ok(0)
        }
        Err(err) => {
            println!("# error: {err}");
            Ok(1)
        }
    }
}

fn print_preview(snap: &Snapshot, slots: u32) {
    println!("# --- preview (human only; not part of the snapshot) ---");
    match dispatch_preview::preview(&snap.rows_text(), slots) {
        Ok(text) => print!("{text}"),
        Err(err) => println!("# error: preview refused the snapshot: {err}"),
    }
}

/// Poll resume record. Kept next to the caller's own files, never in the repo.
#[derive(Debug, Default)]
struct PollState {
    round: u32,
    fingerprint: String,
}

impl PollState {
    fn load(path: Option<&Path>) -> Result<Self, String> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(format!("read {}: {err}", path.display())),
        };
        let mut state = Self::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("round", value)) => {
                    state.round = value.trim().parse().unwrap_or(0);
                }
                Some(("fingerprint", value)) => state.fingerprint = value.trim().to_string(),
                _ => {}
            }
        }
        Ok(state)
    }

    fn save(&self, path: Option<&Path>) -> Result<(), String> {
        let Some(path) = path else {
            return Ok(());
        };
        let text = format!("round={}\nfingerprint={}\n", self.round, self.fingerprint);
        fs::write(path, text).map_err(|err| format!("write {}: {err}", path.display()))
    }
}

fn poll(args: &[String]) -> Result<u8, String> {
    let opts = parse_options(args)?;
    let mut state = PollState::load(opts.state.as_deref())?;
    if state.round > 0 {
        println!(
            "# resumed: {} round(s) recorded, previous fingerprint {}",
            state.round, state.fingerprint
        );
    }
    let mut completed = 0u32;
    let base = state.round;
    for offset in 1..=opts.rounds {
        if let Some(stop) = &opts.stop_file {
            if stop.exists() {
                println!("# stop: stop file present, polling ended after {completed} round(s)");
                return Ok(0);
            }
        }
        let snap = match snapshot(&opts) {
            Ok(snap) => snap,
            Err(err) => {
                println!("# error: {err}");
                println!("# stop: poll aborted after {completed} completed round(s)");
                return Ok(1);
            }
        };
        let fingerprint = fingerprint(&snap.rows_text());
        let relation = if state.fingerprint.is_empty() {
            "first snapshot"
        } else if state.fingerprint == fingerprint {
            "unchanged"
        } else {
            "changed"
        };
        println!(
            "# round {} @ {} fingerprint {} ({relation})",
            base + offset,
            now_epoch(),
            fingerprint
        );
        print!("{}", snap.render());
        if let Some(slots) = opts.slots {
            print_preview(&snap, slots);
        }
        state.round = base + offset;
        state.fingerprint = fingerprint;
        state.save(opts.state.as_deref())?;
        completed += 1;
        if offset < opts.rounds && opts.interval_secs > 0 {
            thread::sleep(Duration::from_secs(opts.interval_secs));
        }
    }
    println!("# end: {completed} round(s), no GitHub write, no agent started");
    Ok(0)
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// FNV-1a over the snapshot rows: the same remote state always hashes the same.
fn fingerprint(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Read the sources and build the snapshot, or refuse with a reason.
fn snapshot(opts: &Options) -> Result<Snapshot, String> {
    let (raw, source) = load(opts)?;
    build(&raw, &source)
}

fn load(opts: &Options) -> Result<(Raw, String), String> {
    if let Some(dir) = &opts.fixtures {
        let issues = read_fixture(&dir.join("issues.json"), issues_from_json)?;
        let prs = read_fixture(&dir.join("prs.json"), prs_from_json)?;
        return Ok((
            Raw { issues, prs },
            "fixtures: synthetic issues.json + prs.json".to_string(),
        ));
    }
    let repo = opts
        .repo
        .as_deref()
        .ok_or_else(|| "--repo is required for a live read".to_string())?;
    let raw = fetch_gh(opts, repo)?;
    Ok((raw, format!("repo: {repo} (read-only)")))
}

fn read_fixture<T>(path: &Path, decode: fn(&Json) -> Result<T, String>) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    let json = parse_json(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    decode(&json).map_err(|err| format!("{}: {err}", path.display()))
}

/// Live read: paged, read-only, no write verb is ever used.
fn fetch_gh(opts: &Options, repo: &str) -> Result<Raw, String> {
    let gh = opts.gh.as_str();
    let mut raw = Raw::default();
    let issue_items = gh_pages(
        gh,
        &format!("repos/{repo}/issues?state=open"),
        opts.per_page,
        opts.max_pages,
    )?;
    for item in &issue_items {
        // The REST issues endpoint also returns PRs; they are read separately.
        if item.get("pull_request").is_some() {
            continue;
        }
        raw.issues.push(issue_from_rest(item)?);
    }
    for issue in &mut raw.issues {
        if !dispatch_like(&issue.labels, &issue.body) {
            continue;
        }
        let path = format!("repos/{repo}/issues/{}/comments", issue.number);
        let items = gh_pages(gh, &path, opts.per_page, opts.max_pages)?;
        issue.comments = items
            .iter()
            .map(|item| CommentView {
                body: item
                    .get("body")
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_string(),
                created_at: item
                    .get("created_at")
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_string(),
            })
            .collect();
    }
    // Dependencies are usually closed once `VERIFIED`, so they are not in the
    // open list. Read the referenced ones as context: without them a satisfied
    // dependency would look like "no issue record". A dependency that cannot be
    // read stays absent, and the preview then reports it as missing.
    let mut known: Vec<u32> = raw.issues.iter().map(|issue| issue.number).collect();
    for dep in referenced_deps(&raw.issues) {
        if known.contains(&dep) {
            continue;
        }
        known.push(dep);
        if let Ok(json) = gh_api(gh, &format!("repos/{repo}/issues/{dep}")) {
            let mut issue = issue_from_rest(&json)?;
            issue.context_only = true;
            issue.comments.clear();
            raw.issues.push(issue);
        }
    }
    let pr_items = gh_pages(
        gh,
        &format!("repos/{repo}/pulls?state=open"),
        opts.per_page,
        opts.max_pages,
    )?;
    for item in &pr_items {
        let number = item
            .get("number")
            .and_then(Json::as_u32)
            .ok_or_else(|| "pull request without a numeric `number`".to_string())?;
        let head = item.get("head");
        let head_ref = head
            .and_then(|head| head.get("ref"))
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string();
        let head_sha = head
            .and_then(|head| head.get("sha"))
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string();
        let files_path = format!("repos/{repo}/pulls/{number}/files");
        let files = gh_pages(gh, &files_path, opts.per_page, opts.max_pages)?
            .iter()
            .filter_map(|file| file.get("filename").and_then(Json::as_str))
            .map(str::to_string)
            .collect();
        raw.prs.push(PrView {
            number,
            draft: item.get("draft").and_then(Json::as_bool).unwrap_or(false),
            head_ref,
            head_sha,
            files,
        });
    }
    Ok(raw)
}

/// A page cap hit while the page is still full means the queue was cut short.
fn page_cap_guard(page: u32, max_pages: u32, base: &str, per_page: u32) -> Result<(), String> {
    if page > max_pages {
        return Err(format!(
            "paging truncated: {max_pages} page(s) read for `{base}` and the last page was still full ({per_page} items)"
        ));
    }
    Ok(())
}

/// One paged read. A page cap hit while the page is still full means the queue
/// was cut short, so the read is refused instead of previewed.
fn gh_pages(gh: &str, base: &str, per_page: u32, max_pages: u32) -> Result<Vec<Json>, String> {
    let separator = if base.contains('?') { '&' } else { '?' };
    let mut items: Vec<Json> = Vec::new();
    let mut page: u32 = 1;
    loop {
        page_cap_guard(page, max_pages, base, per_page)?;
        let path = format!("{base}{separator}per_page={per_page}&page={page}");
        let json = gh_api(gh, &path)?;
        let array = json
            .as_arr()
            .ok_or_else(|| format!("gh api {path}: expected a JSON array"))?;
        let len = array.len();
        items.extend(array.iter().cloned());
        if len < per_page as usize {
            return Ok(items);
        }
        page += 1;
    }
}

fn gh_api(gh: &str, path: &str) -> Result<Json, String> {
    let output = Command::new(gh)
        .arg("api")
        .arg(path)
        .output()
        .map_err(|err| format!("run {gh} api {path}: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        let detail = if stderr.is_empty() {
            format!("exit status {}", output.status)
        } else {
            stderr.to_string()
        };
        return Err(format!("gh api {path} failed: {detail}"));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_json(&text).map_err(|err| format!("gh api {path}: {err}"))
}

/// Dependency numbers named by the dispatch metadata, sorted and de-duplicated.
fn referenced_deps(issues: &[IssueView]) -> Vec<u32> {
    let mut deps: Vec<u32> = Vec::new();
    for issue in issues {
        let meta = block(&issue.body, "ORCH-DISPATCH-META");
        let Some(field) = pick(&meta, "dependencies") else {
            continue;
        };
        let Ok(parsed) = parse_deps(&field, "dispatch metadata") else {
            continue;
        };
        for dep in parsed {
            if !deps.contains(&dep) {
                deps.push(dep);
            }
        }
    }
    deps.sort_unstable();
    deps
}

/// A task that carries dispatch metadata or the opt-in label.
fn dispatch_like(labels: &[String], body: &str) -> bool {
    labels
        .iter()
        .any(|label| label == OPT_IN_LABEL || label.starts_with("priority:"))
        || find_block(body, "ORCH-DISPATCH-META").is_some()
        || find_block(body, "ORCH-TASK-REGISTRY").is_some()
}

/// Build the snapshot rows and diagnostics. Err means "refuse the whole read".
fn build(raw: &Raw, source: &str) -> Result<Snapshot, String> {
    let mut issues = raw.issues.clone();
    issues.sort_by_key(|issue| issue.number);
    let mut prs = raw.prs.clone();
    prs.sort_by_key(|pr| pr.number);

    let mut notes: Vec<String> = Vec::new();
    let mut manual: Vec<u32> = Vec::new();
    let mut facts: Vec<Facts> = Vec::new();
    for issue in &issues {
        match facts_of(issue, &mut notes)? {
            Some(fact) => facts.push(fact),
            None => manual.push(issue.number),
        }
    }

    // A registered branch or an open PR on that branch means the task is taken
    // even when its status still says READY.
    for fact in &mut facts {
        if fact.context || fact.claimed.is_some() || fact.branch.is_empty() {
            continue;
        }
        match prs.iter().find(|pr| pr.head_ref == fact.branch) {
            Some(pr) => fact.claimed = Some(format!("open PR #{}", pr.number)),
            None => fact.claimed = Some(format!("registry branch `{}`", fact.branch)),
        }
    }

    let mut rows: Vec<String> = Vec::new();
    let mut active: Vec<String> = Vec::new();
    for fact in &facts {
        let what = format!("issue #{}", fact.number);
        if fact.context {
            continue;
        }
        let locked = LOCKED_STATUSES.contains(&fact.status.as_str());
        if locked {
            if fact.paths.is_empty() {
                return Err(format!(
                    "{what} holds status {} but its registry lists no locked paths",
                    fact.status
                ));
            }
            active.push(active_row(fact)?);
        } else if fact.claimed.is_some() && fact.status == "READY" {
            if fact.paths.is_empty() {
                return Err(format!(
                    "{what} is READY and claimed by {} but lists no locked paths",
                    fact.claimed.as_deref().unwrap_or("a claim")
                ));
            }
            active.push(active_row(fact)?);
            notes.push(format!(
                "claim: #{} is READY but already claimed by {}; its paths stay occupied and it is not a candidate",
                fact.number,
                fact.claimed.as_deref().unwrap_or("an unknown runner")
            ));
        }
    }

    for fact in &facts {
        let candidate =
            fact.status == "READY" && fact.opt_in && fact.claimed.is_none() && !fact.context;
        if candidate && fact.paths.is_empty() {
            return Err(format!(
                "issue #{} is an opted-in READY row but lists no locked paths",
                fact.number
            ));
        }
        if candidate && (fact.priority.is_none() || fact.seq.is_none()) {
            notes.push(format!(
                "anomaly: #{} is READY and opted in but has no usable priority/sequence; excluded",
                fact.number
            ));
            continue;
        }
        rows.push(issue_row(fact, candidate));
    }

    let mut pr_rows: Vec<String> = Vec::new();
    for pr in &prs {
        if pr.files.is_empty() {
            notes.push(format!(
                "anomaly: open PR #{} lists no changed files; ignored",
                pr.number
            ));
            continue;
        }
        let what = format!("open PR #{}", pr.number);
        let mut paths = Vec::new();
        for file in &pr.files {
            paths.push(check_repo_path(file, &what)?);
        }
        pr_rows.push(format!("openpr\t{}\t{}", pr.number, paths.join(" ")));
        if pr.draft {
            notes.push(format!(
                "open PR #{} is still a draft; its paths stay occupied",
                pr.number
            ));
        }
    }

    for fact in &facts {
        if fact.context {
            if fact.status != "VERIFIED" {
                notes.push(format!(
                    "anomaly: #{} is read as a closed dependency but its registry status is {}; not counted as VERIFIED",
                    fact.number, fact.status
                ));
            }
            continue;
        }
        if !fact.branch.is_empty() {
            if let Some(pr) = prs.iter().find(|pr| pr.head_ref == fact.branch) {
                if !fact.head_sha.is_empty() && fact.head_sha != pr.head_sha {
                    notes.push(format!(
                        "anomaly: #{} registry head {} differs from open PR #{} head {}; the PR paths stay occupied",
                        fact.number, fact.head_sha, pr.number, pr.head_sha
                    ));
                }
            }
        }
        let newest_feedback = if fact.latest_comment.is_empty() {
            fact.issue_updated.clone()
        } else {
            fact.latest_comment.clone()
        };
        if !fact.registry_updated.is_empty()
            && !newest_feedback.is_empty()
            && fact.registry_updated.as_str() < newest_feedback.as_str()
        {
            notes.push(format!(
                "stale: #{} registry updated_at {} is older than the newest feedback {}",
                fact.number, fact.registry_updated, newest_feedback
            ));
        }
    }

    if !manual.is_empty() {
        let list = manual
            .iter()
            .map(|number| format!("#{number}"))
            .collect::<Vec<_>>()
            .join(" ");
        notes.push(format!(
            "manual: not dispatch tasks, never candidates: {list}"
        ));
    }

    let header = vec![
        "dispatch snapshot (read-only; no GitHub write, no agent started)".to_string(),
        source.to_string(),
        format!(
            "open issues {}, open PRs {}, dispatch tasks {}, candidates {}",
            issues.len(),
            prs.len(),
            facts.len(),
            facts
                .iter()
                .filter(|fact| fact.status == "READY" && fact.opt_in && fact.claimed.is_none())
                .count()
        ),
    ];
    let mut all_rows = rows;
    all_rows.extend(active);
    all_rows.extend(pr_rows);
    Ok(Snapshot {
        header,
        notes,
        rows: all_rows,
    })
}

fn active_row(fact: &Facts) -> Result<String, String> {
    let what = format!("issue #{}", fact.number);
    let mut paths = Vec::new();
    for path in &fact.paths {
        paths.push(check_repo_path(path, &what)?);
    }
    Ok(format!(
        "active\t{}\t{}\t{}",
        fact.number,
        paths.join(" "),
        fact.group
    ))
}

/// One `issue` row. `candidate` decides the opt-in column: the preview only
/// ranks opted-in rows, and a claimed task must never be ranked.
fn issue_row(fact: &Facts, candidate: bool) -> String {
    let priority = fact.priority.map(|index| PRIORITIES[index]).unwrap_or("P3");
    let deps = fact
        .deps
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "issue\t{}\t{}\t{}\t{priority}\t{}\t{}\t{deps}\t{}",
        fact.number,
        fact.status,
        if candidate { "yes" } else { "no" },
        fact.seq.unwrap_or(0),
        fact.paths.join(" "),
        fact.group
    )
}

/// Decode one issue into task facts, or `Ok(None)` for a manual task.
fn facts_of(issue: &IssueView, notes: &mut Vec<String>) -> Result<Option<Facts>, String> {
    if !dispatch_like(&issue.labels, &issue.body) {
        return Ok(None);
    }
    let what = format!("issue #{}", issue.number);
    let meta = block(&issue.body, "ORCH-DISPATCH-META");
    let registry = block(&issue.body, "ORCH-TASK-REGISTRY");

    let status = pick(&registry, "status").or_else(|| pick(&meta, "status"));
    let Some(status) = status else {
        notes.push(format!(
            "anomaly: #{} has dispatch metadata but no status; excluded",
            issue.number
        ));
        return Ok(None);
    };
    if !STATUSES.contains(&status.as_str()) {
        return Err(format!(
            "{what} status `{status}` is not a state-machine value"
        ));
    }
    if let Some(meta_status) = pick(&meta, "status") {
        if meta_status != status {
            notes.push(format!(
                "anomaly: #{} status registry={status} meta={meta_status}; the registry wins",
                issue.number
            ));
        }
    }

    let opt_in = !issue.context_only
        && (issue.labels.iter().any(|label| label == OPT_IN_LABEL)
            || pick(&meta, "opt_in").as_deref() == Some("yes"));
    let priority = label_priority(issue).or_else(|| {
        pick(&meta, "priority")
            .and_then(|value| PRIORITIES.iter().position(|known| *known == value))
    });
    let seq = pick(&meta, "sequence").and_then(|value| {
        if value.bytes().all(|byte| byte.is_ascii_digit()) {
            value.parse::<u32>().ok()
        } else {
            None
        }
    });
    let paths = match pick(&registry, "locked_paths").or_else(|| pick(&meta, "allowed_paths")) {
        Some(field) => parse_paths(&field, &what)?,
        None => Vec::new(),
    };
    let deps = match pick(&meta, "dependencies") {
        Some(field) => parse_deps(&field, &what)?,
        None => Vec::new(),
    };
    let group = pick(&meta, "serial_group").unwrap_or_default();
    let branch = pick(&registry, "branch").unwrap_or_default();
    let claimed = claim_comment(issue);

    Ok(Some(Facts {
        number: issue.number,
        status,
        opt_in,
        priority,
        seq,
        paths,
        deps,
        group,
        branch,
        head_sha: pick(&registry, "head_sha").unwrap_or_default(),
        registry_updated: pick(&registry, "updated_at").unwrap_or_default(),
        issue_updated: issue.updated_at.clone(),
        latest_comment: issue
            .comments
            .iter()
            .map(|comment| comment.created_at.as_str())
            .max()
            .unwrap_or_default()
            .to_string(),
        claimed,
        context: issue.context_only,
    }))
}

/// `priority:P1` on the issue, as a rank index.
fn label_priority(issue: &IssueView) -> Option<usize> {
    issue.labels.iter().find_map(|label| {
        let value = label.strip_prefix("priority:")?;
        PRIORITIES.iter().position(|known| *known == value)
    })
}

/// A `CLAIM:` comment means the task was taken, whatever its status still says.
fn claim_comment(issue: &IssueView) -> Option<String> {
    for comment in &issue.comments {
        let body = comment.body.trim_start();
        if !body.starts_with("CLAIM:") {
            continue;
        }
        let runner = body
            .split_whitespace()
            .find_map(|token| token.strip_prefix("runner="))
            .unwrap_or("unknown runner");
        return Some(format!("CLAIM comment (runner={runner})"));
    }
    None
}

/// Space- or comma-separated repo paths, validated and normalized.
fn parse_paths(field: &str, what: &str) -> Result<Vec<String>, String> {
    let mut paths: Vec<String> = Vec::new();
    for token in field
        .split(|character: char| character == ',' || character.is_whitespace())
        .filter(|token| !token.is_empty())
    {
        let normalized = check_repo_path(token, what)?;
        if paths.contains(&normalized) {
            return Err(format!("{what}: duplicate path `{token}`"));
        }
        paths.push(normalized);
    }
    Ok(paths)
}

fn parse_deps(field: &str, what: &str) -> Result<Vec<u32>, String> {
    let mut deps: Vec<u32> = Vec::new();
    for token in field
        .split(|character: char| character == ',' || character.is_whitespace())
        .filter(|token| !token.is_empty())
    {
        if token.starts_with('(') {
            continue;
        }
        let digits = token.strip_prefix('#').unwrap_or(token);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!(
                "{what}: dependency `{token}` is not an issue number"
            ));
        }
        let dep: u32 = digits
            .parse()
            .map_err(|_| format!("{what}: dependency `{token}` is out of range"))?;
        if dep == 0 {
            return Err(format!("{what}: dependency `{token}` must be at least 1"));
        }
        if deps.contains(&dep) {
            return Err(format!("{what}: duplicate dependency #{dep}"));
        }
        deps.push(dep);
    }
    Ok(deps)
}

/// Same rules as the preview's snapshot contract: repo-relative, `/`-separated,
/// no `.`/`..`/empty components, no control characters and no `:`.
fn check_repo_path(path: &str, what: &str) -> Result<String, String> {
    let bad = |why: &str| format!("{what}: invalid path `{path}` ({why})");
    if path.starts_with('/') {
        return Err(bad("must be repo-relative, not absolute"));
    }
    if path.contains('\\') {
        return Err(bad("backslash is not a path separator; use `/`"));
    }
    if path.bytes().any(|byte| byte.is_ascii_control()) {
        return Err(bad("control characters are not allowed"));
    }
    let body = path.strip_suffix('/').unwrap_or(path);
    if body.is_empty() {
        return Err(bad("no path components"));
    }
    for component in body.split('/') {
        if component.is_empty() {
            return Err(bad("empty component"));
        }
        if component == "." || component == ".." {
            return Err(bad("`.` or `..` components are not allowed"));
        }
        if component.contains(':') {
            return Err(bad("component contains `:`"));
        }
    }
    Ok(body.to_string())
}

/// Body of one `<!-- NAME ... -->` block, `None` when absent.
fn find_block(body: &str, name: &str) -> Option<String> {
    let open = format!("<!-- {name}");
    let start = body.find(&open)?;
    let rest = &body[start + open.len()..];
    let end = rest.find("-->")?;
    Some(rest[..end].to_string())
}

/// Parsed `key: value` pairs of one block, `None` when the block is absent.
fn block(body: &str, name: &str) -> Option<Vec<(String, String)>> {
    find_block(body, name).map(|content| parse_block(&content))
}

/// `key: value` pairs from a block. Multi-line blocks are parsed line by line;
/// a single-line block (some issues inline it) falls back to token scanning.
fn parse_block(content: &str) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    if content.contains('\n') {
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some((key, value)) = line.split_once(':') {
                pairs.push((key.trim().to_string(), value.trim().to_string()));
            }
        }
        return pairs;
    }
    let mut key: Option<String> = None;
    let mut value: Vec<&str> = Vec::new();
    for token in content.split_whitespace() {
        match block_key(token) {
            Some(next) => {
                if let Some(previous) = key.replace(next) {
                    pairs.push((previous, value.join(" ")));
                }
                value.clear();
            }
            None => {
                if key.is_some() {
                    value.push(token);
                }
            }
        }
    }
    if let Some(previous) = key {
        pairs.push((previous, value.join(" ")));
    }
    pairs
}

fn block_key(token: &str) -> Option<String> {
    let stem = token.strip_suffix(':')?;
    if stem.is_empty()
        || !stem
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    {
        return None;
    }
    Some(stem.to_string())
}

/// One field from a block, with the "nothing here" placeholders removed.
fn pick(block: &Option<Vec<(String, String)>>, key: &str) -> Option<String> {
    let pairs = block.as_ref()?;
    let value = pairs.iter().find(|(name, _)| name == key)?.1.trim();
    if EMPTY_VALUES.contains(&value) {
        return None;
    }
    Some(value.to_string())
}

fn issues_from_json(value: &Json) -> Result<Vec<IssueView>, String> {
    let array = value
        .as_arr()
        .ok_or_else(|| "issues fixture must be a JSON array".to_string())?;
    array.iter().map(issue_from_fixture).collect()
}

fn issue_from_fixture(value: &Json) -> Result<IssueView, String> {
    let number = value
        .get("number")
        .and_then(Json::as_u32)
        .ok_or_else(|| "issue needs a numeric `number`".to_string())?;
    let mut labels = Vec::new();
    if let Some(array) = value.get("labels").and_then(Json::as_arr) {
        for label in array {
            if let Some(text) = label.as_str() {
                labels.push(text.to_string());
            } else if let Some(name) = label.get("name").and_then(Json::as_str) {
                labels.push(name.to_string());
            }
        }
    }
    let mut comments = Vec::new();
    if let Some(array) = value.get("comments").and_then(Json::as_arr) {
        for comment in array {
            comments.push(CommentView {
                body: comment
                    .get("body")
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_string(),
                created_at: comment
                    .get("created_at")
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_string(),
            });
        }
    }
    Ok(IssueView {
        number,
        labels,
        context_only: false,
        body: value
            .get("body")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string(),
        updated_at: value
            .get("updated_at")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string(),
        comments,
    })
}

fn prs_from_json(value: &Json) -> Result<Vec<PrView>, String> {
    let array = value
        .as_arr()
        .ok_or_else(|| "PR fixture must be a JSON array".to_string())?;
    array.iter().map(pr_from_fixture).collect()
}

fn pr_from_fixture(value: &Json) -> Result<PrView, String> {
    let number = value
        .get("number")
        .and_then(Json::as_u32)
        .ok_or_else(|| "pull request needs a numeric `number`".to_string())?;
    let files = value
        .get("files")
        .and_then(Json::as_arr)
        .map(|array| {
            array
                .iter()
                .filter_map(Json::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Ok(PrView {
        number,
        draft: value.get("draft").and_then(Json::as_bool).unwrap_or(false),
        head_ref: value
            .get("head_ref")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string(),
        head_sha: value
            .get("head_sha")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string(),
        files,
    })
}

fn issue_from_rest(value: &Json) -> Result<IssueView, String> {
    issue_from_fixture(value)
}

// --- minimal JSON reader -------------------------------------------------
//
// `gh api` prints JSON and the tool has no third-party dependencies, so the
// subset the REST payloads actually use (objects, arrays, strings, numbers,
// booleans, null) is parsed here. Depth is capped, every error names an
// offset and unknown shapes fail instead of silently becoming `null`.

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(pairs) => pairs
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(text) => Some(text),
            _ => None,
        }
    }

    fn as_arr(&self) -> Option<&Vec<Json>> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    fn as_u32(&self) -> Option<u32> {
        match self {
            Json::Num(value)
                if *value >= 0.0 && value.fract() == 0.0 && *value <= f64::from(u32::MAX) =>
            {
                Some(*value as u32)
            }
            _ => None,
        }
    }
}

fn parse_json(text: &str) -> Result<Json, String> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        pos: 0,
        depth: 0,
    };
    let value = parser.value()?;
    parser.skip_whitespace();
    if parser.pos != parser.bytes.len() {
        return Err(format!("trailing data at offset {}", parser.pos));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: u32,
}

impl Parser<'_> {
    fn value(&mut self) -> Result<Json, String> {
        self.skip_whitespace();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => {
                self.literal("true")?;
                Ok(Json::Bool(true))
            }
            Some(b'f') => {
                self.literal("false")?;
                Ok(Json::Bool(false))
            }
            Some(b'n') => {
                self.literal("null")?;
                Ok(Json::Null)
            }
            Some(byte) if byte == b'-' || byte.is_ascii_digit() => self.number(),
            Some(byte) => Err(format!(
                "unexpected byte `{}` at offset {}",
                char::from(byte),
                self.pos
            )),
            None => Err("unexpected end of JSON input".to_string()),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_whitespace(&mut self) {
        while let Some(byte) = self.peek() {
            if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn literal(&mut self, word: &str) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(())
        } else {
            Err(format!("expected `{word}` at offset {}", self.pos))
        }
    }

    fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_JSON_DEPTH {
            return Err(format!(
                "JSON nests deeper than {MAX_JSON_DEPTH} levels at offset {}",
                self.pos
            ));
        }
        Ok(())
    }

    fn object(&mut self) -> Result<Json, String> {
        self.enter()?;
        self.pos += 1;
        let mut pairs: Vec<(String, Json)> = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Obj(pairs));
        }
        loop {
            self.skip_whitespace();
            let key = self.string().map_err(|err| format!("object key: {err}"))?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(format!("expected `:` at offset {}", self.pos));
            }
            self.pos += 1;
            pairs.push((key, self.value()?));
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Obj(pairs));
                }
                _ => return Err(format!("expected `,` or `}}` at offset {}", self.pos)),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.enter()?;
        self.pos += 1;
        let mut items: Vec<Json> = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err(format!("expected `,` or `]` at offset {}", self.pos)),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err(format!("expected a string at offset {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let byte = self
                .peek()
                .ok_or_else(|| "unterminated string".to_string())?;
            self.pos += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let escape = self
                        .peek()
                        .ok_or_else(|| "unterminated escape".to_string())?;
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.hex4()?;
                            if (0xd800..0xdc00).contains(&first) {
                                if self.bytes.get(self.pos) != Some(&b'\\')
                                    || self.bytes.get(self.pos + 1) != Some(&b'u')
                                {
                                    return Err(format!(
                                        "unpaired surrogate at offset {}",
                                        self.pos
                                    ));
                                }
                                self.pos += 2;
                                let second = self.hex4()?;
                                if !(0xdc00..0xe000).contains(&second) {
                                    return Err(format!(
                                        "unpaired surrogate at offset {}",
                                        self.pos
                                    ));
                                }
                                let code = 0x1_0000
                                    + ((u32::from(first) - 0xd800) << 10)
                                    + (u32::from(second) - 0xdc00);
                                out.push(
                                    char::from_u32(code)
                                        .ok_or_else(|| "invalid code point".to_string())?,
                                );
                            } else {
                                out.push(
                                    char::from_u32(u32::from(first))
                                        .ok_or_else(|| "invalid code point".to_string())?,
                                );
                            }
                        }
                        other => {
                            return Err(format!(
                                "invalid escape `\\{}` at offset {}",
                                char::from(other),
                                self.pos
                            ))
                        }
                    }
                }
                other => {
                    // Collect the raw UTF-8 sequence instead of byte-by-byte.
                    let start = self.pos - 1;
                    let mut end = self.pos;
                    if other >= 0x80 {
                        while end < self.bytes.len() && (self.bytes[end] & 0xc0) == 0x80 {
                            end += 1;
                        }
                    }
                    let text = std::str::from_utf8(&self.bytes[start..end])
                        .map_err(|err| format!("invalid UTF-8 in string: {err}"))?;
                    out.push_str(text);
                    self.pos = end;
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u16, String> {
        if self.pos + 4 > self.bytes.len() {
            return Err("truncated \\u escape".to_string());
        }
        let digits = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| "invalid \\u escape".to_string())?;
        let value =
            u16::from_str_radix(digits, 16).map_err(|_| "invalid \\u escape".to_string())?;
        self.pos += 4;
        Ok(value)
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid number".to_string())?;
        text.parse::<f64>()
            .map(Json::Num)
            .map_err(|_| format!("invalid number `{text}` at offset {start}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    const UPDATED: &str = "2026-12-04T00:00:00Z";

    /// Issue body carrying both blocks, one field per line.
    fn body(meta: &[(&str, String)], registry: &[(&str, String)]) -> String {
        let mut out = String::from("## 目标\n\nsome prose\n\n<!-- ORCH-DISPATCH-META\n");
        for (key, value) in meta {
            out.push_str(&format!("{key}: {value}\n"));
        }
        out.push_str("-->\n\n<!-- ORCH-TASK-REGISTRY\n");
        for (key, value) in registry {
            out.push_str(&format!("{key}: {value}\n"));
        }
        out.push_str("-->\n");
        out
    }

    /// One issue with every dispatch field spelled out.
    struct Fixture {
        number: u32,
        status: String,
        opt_in: bool,
        priority: String,
        seq: u32,
        paths: String,
        deps: String,
        group: String,
        branch: String,
        updated: String,
        head_sha: String,
        meta_status: Option<String>,
        comments: Vec<CommentView>,
    }

    impl Default for Fixture {
        fn default() -> Self {
            Self {
                number: 10,
                status: "READY".to_string(),
                opt_in: true,
                priority: "P1".to_string(),
                seq: 1,
                paths: "tools/a".to_string(),
                deps: "(none)".to_string(),
                group: "(none)".to_string(),
                branch: "(unclaimed)".to_string(),
                updated: UPDATED.to_string(),
                head_sha: "(none)".to_string(),
                meta_status: None,
                comments: Vec::new(),
            }
        }
    }

    impl Fixture {
        fn issue(&self) -> IssueView {
            let mut labels = Vec::new();
            if self.opt_in {
                labels.push(OPT_IN_LABEL.to_string());
            }
            labels.push(format!("priority:{}", self.priority));
            let opt_in = if self.opt_in { "yes" } else { "no" }.to_string();
            let meta_status = self
                .meta_status
                .clone()
                .unwrap_or_else(|| self.status.clone());
            let registry = vec![
                ("status", self.status.clone()),
                ("locked_paths", self.paths.clone()),
                ("branch", self.branch.clone()),
                ("updated_at", self.updated.clone()),
                ("head_sha", self.head_sha.clone()),
            ];
            IssueView {
                number: self.number,
                labels,
                context_only: false,
                body: body(
                    &[
                        ("opt_in", opt_in),
                        ("priority", self.priority.clone()),
                        ("status", meta_status),
                        ("sequence", self.seq.to_string()),
                        ("dependencies", self.deps.clone()),
                        ("serial_group", self.group.clone()),
                        ("allowed_paths", self.paths.clone()),
                    ],
                    &registry,
                ),
                updated_at: self.updated.clone(),
                comments: self.comments.clone(),
            }
        }
    }

    fn run_build(issues: Vec<IssueView>, prs: Vec<PrView>) -> Result<Snapshot, String> {
        build(&Raw { issues, prs }, "fixtures: test")
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "talkdnd-dev-source-{}-{tag}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn two_independent_tasks_are_selected_while_a_waiting_one_is_skipped() {
        let issues = vec![
            Fixture {
                number: 10,
                priority: "P0".to_string(),
                paths: "tools/a".to_string(),
                ..Fixture::default()
            }
            .issue(),
            Fixture {
                number: 11,
                seq: 2,
                paths: "docs/b".to_string(),
                ..Fixture::default()
            }
            .issue(),
            Fixture {
                number: 12,
                seq: 3,
                paths: "tools/c".to_string(),
                deps: "13".to_string(),
                ..Fixture::default()
            }
            .issue(),
            Fixture {
                number: 13,
                status: "PLANNED".to_string(),
                opt_in: false,
                paths: "tools/d".to_string(),
                ..Fixture::default()
            }
            .issue(),
        ];
        let snap = run_build(issues, Vec::new()).unwrap();
        let out = dispatch_preview::preview(&snap.rows_text(), 2).unwrap();
        assert!(out.contains("1. #10 P0 seq 1"), "{out}");
        assert!(out.contains("2. #11 P1 seq 2"), "{out}");
        assert!(
            out.contains("skipped #12 P1 seq 3: dependency #13 not VERIFIED (status PLANNED)"),
            "{out}"
        );
    }

    #[test]
    fn manual_tasks_are_listed_and_never_become_candidates() {
        let mut issue = Fixture {
            number: 351,
            status: "PLANNED".to_string(),
            opt_in: false,
            paths: "docs/epic".to_string(),
            ..Fixture::default()
        }
        .issue();
        issue.labels.clear();
        issue.body = "Epic: no dispatch metadata here\n".to_string();

        let snap = run_build(vec![issue], Vec::new()).unwrap();
        let text = snap.render();
        assert!(
            text.contains("manual: not dispatch tasks, never candidates: #351"),
            "{text}"
        );
        assert!(!text.contains("issue\t351"), "{text}");
        assert!(snap.rows.is_empty(), "{text}");
    }

    #[test]
    fn a_claim_comment_keeps_a_ready_task_out_of_the_candidates() {
        let mut issue = Fixture {
            number: 459,
            ..Fixture::default()
        }
        .issue();
        issue.comments = vec![CommentView {
            body: "CLAIM: runner=someone branch=task/459-x started_at=2026-12-04T07:39:51Z"
                .to_string(),
            created_at: UPDATED.to_string(),
        }];

        let snap = run_build(vec![issue], Vec::new()).unwrap();
        let text = snap.render();
        assert!(
            text.contains(
                "claim: #459 is READY but already claimed by CLAIM comment (runner=someone)"
            ),
            "{text}"
        );
        assert!(text.contains("active\t459\ttools/a\t"), "{text}");

        let out = dispatch_preview::preview(&snap.rows_text(), 1).unwrap();
        assert!(out.contains("not opted in: #459"), "{out}");
        assert!(!out.contains("1. #459"), "{out}");
    }

    #[test]
    fn a_registry_head_mismatch_is_reported_and_the_open_pr_stays_occupied() {
        let in_progress = Fixture {
            number: 335,
            status: "IN_PROGRESS".to_string(),
            branch: "task/335-x".to_string(),
            head_sha: "aaaa".to_string(),
            paths: "docs/PROJECT-CHARTER.md".to_string(),
            ..Fixture::default()
        }
        .issue();
        let pr = PrView {
            number: 419,
            draft: true,
            head_ref: "task/335-x".to_string(),
            head_sha: "bbbb".to_string(),
            files: vec!["docs/PROJECT-CHARTER.md".to_string()],
        };
        let snap = run_build(vec![in_progress], vec![pr.clone()]).unwrap();
        let text = snap.render();
        assert!(
            text.contains(
                "anomaly: #335 registry head aaaa differs from open PR #419 head bbbb; the PR paths stay occupied"
            ),
            "{text}"
        );
        assert!(
            text.contains("open PR #419 is still a draft; its paths stay occupied"),
            "{text}"
        );

        // The same open PR blocks a READY task that wants the same file.
        let ready = Fixture {
            number: 461,
            priority: "P0".to_string(),
            paths: "docs/PROJECT-CHARTER.md".to_string(),
            ..Fixture::default()
        }
        .issue();
        let snap = build(
            &Raw {
                issues: vec![ready],
                prs: vec![pr],
            },
            "fixtures: test",
        )
        .unwrap();
        let out = dispatch_preview::preview(&snap.rows_text(), 1).unwrap();
        assert!(
            out.contains(
                "path conflict: `docs/PROJECT-CHARTER.md` overlaps `docs/PROJECT-CHARTER.md` of open PR #419"
            ),
            "{out}"
        );
    }

    #[test]
    fn stale_registry_and_registered_branch_without_a_pr_are_reported() {
        let mut issue = Fixture {
            number: 456,
            updated: "2026-12-04T05:00:00Z".to_string(),
            ..Fixture::default()
        }
        .issue();
        issue.comments = vec![CommentView {
            body: "later feedback".to_string(),
            created_at: "2026-12-04T06:00:00Z".to_string(),
        }];
        let snap = run_build(vec![issue], Vec::new()).unwrap();
        let text = snap.render();
        assert!(
            text.contains(
                "stale: #456 registry updated_at 2026-12-04T05:00:00Z is older than the newest feedback 2026-12-04T06:00:00Z"
            ),
            "{text}"
        );

        let branched = Fixture {
            number: 457,
            branch: "task/457-y".to_string(),
            ..Fixture::default()
        }
        .issue();
        let snap = run_build(vec![branched], Vec::new()).unwrap();
        let text = snap.render();
        assert!(
            text.contains(
                "claim: #457 is READY but already claimed by registry branch `task/457-y`"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_closed_dependency_row_satisfies_the_dependency_without_becoming_a_candidate() {
        let mut closed = Fixture {
            number: 458,
            status: "VERIFIED".to_string(),
            paths: "tools/done".to_string(),
            ..Fixture::default()
        }
        .issue();
        closed.context_only = true;
        let waiting = Fixture {
            number: 459,
            priority: "P0".to_string(),
            paths: "tools/next".to_string(),
            deps: "458".to_string(),
            ..Fixture::default()
        }
        .issue();

        let snap = run_build(vec![waiting, closed], Vec::new()).unwrap();
        let out = dispatch_preview::preview(&snap.rows_text(), 1).unwrap();
        assert!(out.contains("1. #459 P0 seq 1"), "{out}");
        assert!(!out.contains("#458 P0"), "{out}");

        // The context row must never be selectable even if it still says READY.
        let mut stale = Fixture {
            number: 460,
            status: "READY".to_string(),
            paths: "tools/other".to_string(),
            ..Fixture::default()
        }
        .issue();
        stale.context_only = true;
        let ready = Fixture {
            number: 461,
            priority: "P0".to_string(),
            paths: "tools/mine".to_string(),
            deps: "460".to_string(),
            ..Fixture::default()
        }
        .issue();
        let snap = run_build(vec![ready, stale], Vec::new()).unwrap();
        let out = dispatch_preview::preview(&snap.rows_text(), 2).unwrap();
        assert!(out.contains("not opted in: #460"), "{out}");
        assert!(
            out.contains("skipped #461 P0 seq 1: dependency #460 not VERIFIED (status READY)"),
            "{out}"
        );
    }

    #[test]
    fn a_single_line_block_is_parsed_like_a_multi_line_one() {
        let one_line = "<!-- ORCH-TASK-REGISTRY status: READY locked_paths: docs/a branch: task/1-x updated_at: 2026-12-04T00:00:00Z -->";
        let pairs = block(one_line, "ORCH-TASK-REGISTRY").unwrap();
        assert_eq!(
            pick(&Some(pairs), "locked_paths").as_deref(),
            Some("docs/a")
        );
        assert_eq!(
            pick(&block(one_line, "ORCH-TASK-REGISTRY"), "branch").as_deref(),
            Some("task/1-x")
        );

        let multi = "<!-- ORCH-TASK-REGISTRY\nstatus: READY\nlocked_paths: docs/a docs/b\n-->";
        assert_eq!(
            pick(&block(multi, "ORCH-TASK-REGISTRY"), "locked_paths").as_deref(),
            Some("docs/a docs/b")
        );
        assert!(block("no block here", "ORCH-TASK-REGISTRY").is_none());
    }

    #[test]
    fn the_registry_wins_over_a_disagreeing_meta_status() {
        let issue = Fixture {
            status: "DISPATCHED".to_string(),
            meta_status: Some("READY".to_string()),
            branch: "task/10-a".to_string(),
            ..Fixture::default()
        }
        .issue();
        let snap = run_build(vec![issue], Vec::new()).unwrap();
        let text = snap.render();
        assert!(
            text.contains("anomaly: #10 status registry=DISPATCHED meta=READY; the registry wins"),
            "{text}"
        );
        assert!(text.contains("active\t10\ttools/a\t"), "{text}");
    }

    #[test]
    fn unusable_inputs_refuse_the_whole_snapshot() {
        let cases: Vec<(&str, IssueView)> = vec![
            (
                "status `READYY` is not a state-machine value",
                Fixture {
                    status: "READYY".to_string(),
                    ..Fixture::default()
                }
                .issue(),
            ),
            (
                "is an opted-in READY row but lists no locked paths",
                Fixture {
                    paths: String::new(),
                    ..Fixture::default()
                }
                .issue(),
            ),
            (
                "invalid path `../escape`",
                Fixture {
                    paths: "../escape".to_string(),
                    ..Fixture::default()
                }
                .issue(),
            ),
            (
                "invalid path `/etc/passwd`",
                Fixture {
                    paths: "/etc/passwd".to_string(),
                    ..Fixture::default()
                }
                .issue(),
            ),
            (
                "dependency `soon` is not an issue number",
                Fixture {
                    deps: "soon".to_string(),
                    ..Fixture::default()
                }
                .issue(),
            ),
        ];
        for (needle, issue) in cases {
            let Err(err) = run_build(vec![issue], Vec::new()) else {
                panic!("`{needle}` was accepted");
            };
            assert!(err.contains(needle), "case `{needle}` gave: {err}");
        }
    }

    #[test]
    fn an_open_pr_without_changed_files_is_reported_not_counted() {
        let pr = PrView {
            number: 500,
            draft: false,
            head_ref: "task/500-x".to_string(),
            head_sha: "cccc".to_string(),
            files: Vec::new(),
        };
        let snap = run_build(Vec::new(), vec![pr]).unwrap();
        let text = snap.render();
        assert!(
            text.contains("anomaly: open PR #500 lists no changed files; ignored"),
            "{text}"
        );
        assert!(!text.contains("openpr\t500"), "{text}");
    }

    #[test]
    fn the_rendered_snapshot_keeps_rows_separate_from_diagnostics() {
        let ready = Fixture {
            number: 10,
            ..Fixture::default()
        }
        .issue();
        let snap = run_build(vec![ready], Vec::new()).unwrap();
        assert_eq!(
            snap.rows_text(),
            "issue\t10\tREADY\tyes\tP1\t1\ttools/a\t\t\n"
        );
        let text = snap.render();
        let (diagnostics, rows) = text.split_once("# --- snapshot").unwrap();
        for line in diagnostics.lines() {
            assert!(line.starts_with('#'), "unexpected diagnostic line ({line})");
        }
        assert!(
            rows.contains("issue\t10\tREADY\tyes\tP1\t1\ttools/a"),
            "the rows must follow the marker: {text}"
        );
        assert!(text.contains("end: 1 row(s)"), "{text}");
    }

    #[test]
    fn the_json_reader_handles_escapes_and_rejects_bad_input() {
        let value = parse_json(
            "{\"a\":\"b\\\"c\\nd\",\"n\":[1,2],\"b\":true,\"z\":null,\"u\":\"\\u00e9\",\"s\":\"\\ud83c\\udfb2\"}",
        )
        .unwrap();
        assert_eq!(value.get("a").and_then(Json::as_str), Some("b\"c\nd"));
        assert_eq!(value.get("b").and_then(Json::as_bool), Some(true));
        assert_eq!(value.get("z"), Some(&Json::Null));
        assert_eq!(value.get("u").and_then(Json::as_str), Some("é"));
        assert_eq!(value.get("s").and_then(Json::as_str), Some("🎲"));
        assert_eq!(value.get("n").and_then(Json::as_arr).map(Vec::len), Some(2));

        for bad in ["", "{", "[1,]", "{\"a\" 1}", "1 2", "\"unterminated"] {
            assert!(parse_json(bad).is_err(), "`{bad}` was accepted");
        }
        let deep = format!("{}{}", "[".repeat(80), "]".repeat(80));
        let err = parse_json(&deep).unwrap_err();
        assert!(err.contains("nest"), "{err}");
    }

    #[test]
    fn fixture_files_are_read_without_leaking_the_directory_path() {
        let dir = temp_dir("fixtures");
        fs::write(
            dir.join("issues.json"),
            concat!(
                "[{\"number\":10,\"labels\":[\"auto-dispatch\",\"priority:P0\"],",
                "\"body\":\"<!-- ORCH-DISPATCH-META\\nopt_in: yes\\npriority: P0\\nstatus: READY\\n",
                "sequence: 1\\ndependencies: (none)\\nserial_group: (none)\\nallowed_paths: tools/a\\n-->\\n",
                "<!-- ORCH-TASK-REGISTRY\\nstatus: READY\\nlocked_paths: tools/a\\n",
                "branch: (unclaimed)\\nupdated_at: 2026-12-04T00:00:00Z\\n-->\\n\",",
                "\"updated_at\":\"2026-12-04T00:00:00Z\"}]"
            ),
        )
        .unwrap();
        fs::write(dir.join("prs.json"), "[]").unwrap();

        let opts = Options {
            fixtures: Some(dir.clone()),
            ..Options::default()
        };
        let snap = snapshot(&opts).unwrap();
        let text = snap.render();
        assert!(text.contains("fixtures: synthetic"), "{text}");
        assert!(
            !text.contains(&dir.display().to_string()),
            "the fixture path leaked into the output"
        );
        assert!(
            snap.rows_text()
                .contains("issue\t10\tREADY\tyes\tP0\t1\ttools/a"),
            "{text}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn poll_resumes_from_its_state_file_and_keeps_repeat_rounds_idempotent() {
        let dir = temp_dir("poll");
        fs::write(dir.join("issues.json"), "[]").unwrap();
        fs::write(dir.join("prs.json"), "[]").unwrap();
        let state = dir.join("poll-state.txt");
        let args = vec![
            "--fixtures".to_string(),
            dir.display().to_string(),
            "--rounds".to_string(),
            "1".to_string(),
            "--state".to_string(),
            state.display().to_string(),
        ];

        assert_eq!(poll(&args).unwrap(), 0);
        let first = fs::read_to_string(&state).unwrap();
        assert!(first.contains("round=1"), "{first}");

        assert_eq!(poll(&args).unwrap(), 0);
        let second = fs::read_to_string(&state).unwrap();
        assert!(second.contains("round=2"), "{second}");
        let fingerprint_of = |text: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix("fingerprint="))
                .unwrap_or_default()
                .to_string()
        };
        assert_eq!(fingerprint_of(&first), fingerprint_of(&second));

        assert_eq!(poll(&args).unwrap(), 0);
        assert!(fs::read_to_string(&state).unwrap().contains("round=3"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn poll_stops_on_the_stop_file_before_the_first_round() {
        let dir = temp_dir("stop");
        fs::write(dir.join("issues.json"), "[]").unwrap();
        fs::write(dir.join("prs.json"), "[]").unwrap();
        let stop = dir.join("stop-now");
        fs::write(&stop, "stop").unwrap();
        let state = dir.join("poll-state.txt");
        let args = vec![
            "--fixtures".to_string(),
            dir.display().to_string(),
            "--rounds".to_string(),
            "3".to_string(),
            "--state".to_string(),
            state.display().to_string(),
            "--stop-file".to_string(),
            stop.display().to_string(),
        ];
        assert_eq!(poll(&args).unwrap(), 0);
        assert!(!state.exists(), "a stopped poll must not record a round");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_gh_binary_is_reported_as_a_refused_read() {
        let opts = Options {
            repo: Some("owner/repo".to_string()),
            gh: "definitely-not-a-real-gh-binary-xyz".to_string(),
            ..Options::default()
        };
        let err = snapshot(&opts).unwrap_err();
        assert!(err.contains("definitely-not-a-real-gh-binary-xyz"), "{err}");
    }

    #[test]
    fn the_page_cap_refuses_a_truncated_read() {
        assert!(page_cap_guard(1, 1, "repos/o/r/issues?state=open", 100).is_ok());
        let err = page_cap_guard(2, 1, "repos/o/r/issues?state=open", 100).unwrap_err();
        assert!(err.contains("paging truncated"), "{err}");
        assert!(err.contains("page was still full (100 items)"), "{err}");
    }

    #[test]
    fn options_are_parsed_and_bad_input_is_rejected() {
        let opts = parse_options(&[
            "--repo".to_string(),
            "owner/name".to_string(),
            "--slots=2".to_string(),
            "--rounds".to_string(),
            "4".to_string(),
        ])
        .unwrap();
        assert_eq!(opts.repo.as_deref(), Some("owner/name"));
        assert_eq!(opts.slots, Some(2));
        assert_eq!(opts.rounds, 4);
        assert_eq!(opts.per_page, DEFAULT_PER_PAGE);
        assert_eq!(opts.max_pages, DEFAULT_MAX_PAGES);

        for bad in [
            vec!["--repo".to_string()],
            vec!["--repo".to_string(), "owner/name/x".to_string()],
            vec![
                "--repo".to_string(),
                "owner/name".to_string(),
                "--rounds".to_string(),
                "0".to_string(),
            ],
            vec![
                "--repo".to_string(),
                "owner/name".to_string(),
                "--nope".to_string(),
                "1".to_string(),
            ],
            vec!["--slots".to_string(), "1".to_string()],
        ] {
            assert!(parse_options(&bad).is_err(), "{bad:?} was accepted");
        }
        assert_eq!(
            run(&["bogus".to_string()]).unwrap(),
            2,
            "an unknown subcommand is a usage error"
        );
    }
}
