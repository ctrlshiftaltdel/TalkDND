//! `talkdnd-dev dispatch-preview <snapshot.tsv> --slots <count>`.
//!
//! Read-only dispatch preview for the `github` base. The snapshot is a
//! small, strict TSV copy of the state the Master gathered from Issues,
//! active registry locks and open PRs; this command only ranks and prints.
//! It never writes, launches a process, talks to the network or manages
//! tokens, and the snapshot is input only: the same snapshot always yields
//! the same text. Every output line is prefixed `preview:` so a pasted line
//! cannot be mistaken for a real dispatch record.
//!
//! Candidates are opted-in `READY` issue rows, ranked `P0`→`P3`, then
//! numeric sequence, then issue number. A candidate is skipped, with the
//! reason printed, when a dependency is not `VERIFIED`, when its paths
//! overlap by path component (parent-child included) an active registry
//! lock, an open PR or an already selected task, when its serial group is
//! already held, or when no slot is free; one skip never hides other
//! runnable work. Malformed records, duplicate IDs, invalid paths or fields
//! and self-dependencies reject the whole snapshot (fail closed).

use std::fs;
use std::path::PathBuf;

/// Task statuses from `kit/orchestration.md` §2. A dependency counts as
/// satisfied only when the referenced issue row has status `VERIFIED`.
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

/// Dispatch priority, best first.
const PRIORITIES: &[&str] = &["P0", "P1", "P2", "P3"];

/// Prefix on every output line, per the read-only preview contract.
const PREVIEW_TAG: &str = "preview";

/// One issue row: a dispatch candidate, or a record another row depends on.
/// Only `READY` + opted-in rows are ranked; every row is validated either way.
struct IssueRow {
    number: u32,
    status: String,
    optin: bool,
    /// Index into `PRIORITIES`; `P0` is 0.
    priority: usize,
    seq: u32,
    /// Repo-relative, `/`-separated, trailing `/` already stripped.
    paths: Vec<String>,
    deps: Vec<u32>,
    group: Option<String>,
}

/// An active `ORCH-TASK-REGISTRY` lock.
struct ActiveRow {
    issue: u32,
    paths: Vec<String>,
    group: Option<String>,
}

/// Changed paths of one open PR.
struct PrRow {
    number: u32,
    paths: Vec<String>,
}

struct Snapshot {
    issues: Vec<IssueRow>,
    active: Vec<ActiveRow>,
    prs: Vec<PrRow>,
}

/// Outcome for one ranked candidate, in rank order.
enum Decision {
    Selected { index: usize, slot: usize },
    Skipped { index: usize, reason: String },
}

/// The full preview text for `snapshot` with `slots` available slots.
pub fn preview(snapshot: &str, slots: u32) -> Result<String, String> {
    let snap = parse_snapshot(snapshot)?;
    let (decisions, selected_count, skipped_count) = select(&snap, slots);
    Ok(render(
        &snap,
        &decisions,
        selected_count,
        skipped_count,
        slots,
    ))
}

/// CLI entry: read the snapshot file and print its preview. Nothing else.
pub fn run(args: &[String]) -> Result<u8, String> {
    let (snapshot, slots) = parse_args(args)?;
    let path = PathBuf::from(&snapshot);
    let text =
        fs::read_to_string(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
    print!("{}", preview(&text, slots)?);
    Ok(0)
}

pub fn usage() -> String {
    "usage: talkdnd-dev dispatch-preview <snapshot.tsv> --slots <count>".to_string()
}

fn parse_args(args: &[String]) -> Result<(String, u32), String> {
    let mut snapshot: Option<String> = None;
    let mut slots: Option<u32> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if let Some(value) = arg.strip_prefix("--slots=") {
            slots = Some(parse_slots(value)?);
            index += 1;
        } else if arg == "--slots" {
            let Some(value) = args.get(index + 1) else {
                return Err(usage());
            };
            slots = Some(parse_slots(value)?);
            index += 2;
        } else if arg.starts_with('-') {
            return Err(usage());
        } else if snapshot.is_none() {
            snapshot = Some(arg.clone());
            index += 1;
        } else {
            return Err(usage());
        }
    }
    let Some(snapshot) = snapshot else {
        return Err(usage());
    };
    let Some(slots) = slots else {
        return Err(usage());
    };
    Ok((snapshot, slots))
}

/// Slots are the caller's capacity dial; `0` is a legal, meaningful value.
fn parse_slots(value: &str) -> Result<u32, String> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!(
            "invalid --slots `{value}`: expected a non-negative integer"
        ));
    }
    value
        .parse::<u32>()
        .map_err(|_| format!("invalid --slots `{value}`: out of range"))
}

/// Parse the whole snapshot. Any bad record rejects it (fail closed): a
/// half-understood state would preview the wrong dispatch set, which is
/// worse than no preview.
fn parse_snapshot(text: &str) -> Result<Snapshot, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut snap = Snapshot {
        issues: Vec::new(),
        active: Vec::new(),
        prs: Vec::new(),
    };
    for (offset, raw) in text.lines().enumerate() {
        let line_no = offset + 1;
        let fields: Vec<&str> = raw.split('\t').collect();
        if fields[0].is_empty() || fields[0].starts_with('#') {
            continue;
        }
        match fields[0] {
            "issue" => snap.issues.push(parse_issue(&fields, line_no)?),
            "active" => snap.active.push(parse_active(&fields, line_no)?),
            "openpr" => snap.prs.push(parse_pr(&fields, line_no)?),
            other => {
                return Err(format!(
                "line {line_no}: unknown record type `{other}` (expected issue, active or openpr)"
            ))
            }
        }
    }
    check_duplicates(&snap)?;
    check_candidates(&snap)?;
    Ok(snap)
}

/// One row per issue, one lock per issue, one row per open PR.
fn check_duplicates(snap: &Snapshot) -> Result<(), String> {
    for (index, row) in snap.issues.iter().enumerate() {
        if snap.issues[..index]
            .iter()
            .any(|other| other.number == row.number)
        {
            return Err(format!("duplicate issue row #{}", row.number));
        }
    }
    for (index, row) in snap.active.iter().enumerate() {
        if snap.active[..index]
            .iter()
            .any(|other| other.issue == row.issue)
        {
            return Err(format!("duplicate active lock #{}", row.issue));
        }
    }
    for (index, row) in snap.prs.iter().enumerate() {
        if snap.prs[..index]
            .iter()
            .any(|other| other.number == row.number)
        {
            return Err(format!("duplicate open PR #{}", row.number));
        }
    }
    Ok(())
}

/// Opted-in READY rows must be previewable: they need paths, and a task
/// that already holds an active lock is not READY to dispatch — that
/// contradiction means the snapshot is stale, so stop instead of guessing.
fn check_candidates(snap: &Snapshot) -> Result<(), String> {
    for row in snap
        .issues
        .iter()
        .filter(|row| row.status == "READY" && row.optin)
    {
        if row.paths.is_empty() {
            return Err(format!(
                "issue #{} is an opted-in READY row but lists no paths",
                row.number
            ));
        }
        if snap.active.iter().any(|lock| lock.issue == row.number) {
            return Err(format!(
                "issue #{} is READY and opted in but already holds an active lock",
                row.number
            ));
        }
    }
    Ok(())
}

fn field_count(line_no: usize, kind: &str, want: usize, got: usize) -> String {
    format!("line {line_no}: {kind} record needs {want} tab-separated fields, got {got}")
}

/// `issue<TAB><number><TAB><status><TAB><opt-in><TAB><priority><TAB><seq><TAB><paths><TAB><deps><TAB><group>`
fn parse_issue(fields: &[&str], line_no: usize) -> Result<IssueRow, String> {
    if fields.len() != 9 {
        return Err(field_count(line_no, "issue", 9, fields.len()));
    }
    let number = parse_u32(fields[1], line_no, "issue number", 1)?;
    let status = parse_status(fields[2], line_no)?;
    let optin = match fields[3] {
        "yes" => true,
        "no" => false,
        _ => {
            return Err(format!(
                "line {line_no}: opt-in must be `yes` or `no`, got `{}`",
                fields[3]
            ))
        }
    };
    let priority = match PRIORITIES.iter().position(|p| *p == fields[4]) {
        Some(index) => index,
        None => {
            return Err(format!(
                "line {line_no}: priority must be one of P0..P3, got `{}`",
                fields[4]
            ))
        }
    };
    let seq = parse_u32(fields[5], line_no, "sequence", 0)?;
    let paths = parse_paths(fields[6], line_no)?;
    let deps = parse_deps(fields[7], line_no)?;
    if deps.contains(&number) {
        return Err(format!("line {line_no}: issue #{number} depends on itself"));
    }
    let group = parse_group(fields[8], line_no)?;
    Ok(IssueRow {
        number,
        status,
        optin,
        priority,
        seq,
        paths,
        deps,
        group,
    })
}

/// `active<TAB><issue><TAB><paths><TAB><group>` — a lock currently held.
fn parse_active(fields: &[&str], line_no: usize) -> Result<ActiveRow, String> {
    if fields.len() != 4 {
        return Err(field_count(line_no, "active", 4, fields.len()));
    }
    let issue = parse_u32(fields[1], line_no, "locked issue number", 1)?;
    let paths = parse_paths(fields[2], line_no)?;
    if paths.is_empty() {
        return Err(format!(
            "line {line_no}: active lock #{issue} lists no paths"
        ));
    }
    let group = parse_group(fields[3], line_no)?;
    Ok(ActiveRow {
        issue,
        paths,
        group,
    })
}

/// `openpr<TAB><pr><TAB><paths>` — changed paths of one open PR.
fn parse_pr(fields: &[&str], line_no: usize) -> Result<PrRow, String> {
    if fields.len() != 3 {
        return Err(field_count(line_no, "openpr", 3, fields.len()));
    }
    let number = parse_u32(fields[1], line_no, "PR number", 1)?;
    let paths = parse_paths(fields[2], line_no)?;
    if paths.is_empty() {
        return Err(format!(
            "line {line_no}: open PR #{number} lists no changed paths"
        ));
    }
    Ok(PrRow { number, paths })
}

fn parse_status(field: &str, line_no: usize) -> Result<String, String> {
    if STATUSES.contains(&field) {
        Ok(field.to_string())
    } else {
        Err(format!(
            "line {line_no}: unknown status `{field}` (expected one of {})",
            STATUSES.join(", ")
        ))
    }
}

/// ASCII digits only, so `+3`, `-1`, `3.0` and ` 3` are all rejected.
fn parse_u32(field: &str, line_no: usize, name: &str, min: u32) -> Result<u32, String> {
    if field.is_empty() {
        return Err(format!("line {line_no}: {name} is empty"));
    }
    if !field.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("line {line_no}: {name} `{field}` is not a number"));
    }
    match field.parse::<u32>() {
        Ok(value) if value >= min => Ok(value),
        Ok(_) => Err(format!(
            "line {line_no}: {name} `{field}` must be at least {min}"
        )),
        Err(_) => Err(format!("line {line_no}: {name} `{field}` is out of range")),
    }
}

/// Space-separated path list; the field may be empty unless the caller
/// requires paths. Trailing `/` is normalized away, so `src/core/` and
/// `src/core` lock the same thing.
fn parse_paths(field: &str, line_no: usize) -> Result<Vec<String>, String> {
    let mut paths: Vec<String> = Vec::new();
    for token in field.split(' ').filter(|token| !token.is_empty()) {
        validate_path(token, line_no)?;
        let normalized = token.strip_suffix('/').unwrap_or(token).to_string();
        if paths.contains(&normalized) {
            return Err(format!("line {line_no}: duplicate path `{token}`"));
        }
        paths.push(normalized);
    }
    Ok(paths)
}

/// Space-separated dependency issue numbers; the field may be empty.
fn parse_deps(field: &str, line_no: usize) -> Result<Vec<u32>, String> {
    let mut deps: Vec<u32> = Vec::new();
    for token in field.split(' ').filter(|token| !token.is_empty()) {
        let dep = parse_u32(token, line_no, "dependency", 1)?;
        if deps.contains(&dep) {
            return Err(format!("line {line_no}: duplicate dependency #{dep}"));
        }
        deps.push(dep);
    }
    Ok(deps)
}

/// Serial group names stay lowercase-and-hyphen so a typo cannot silently
/// split one group into two.
fn parse_group(field: &str, line_no: usize) -> Result<Option<String>, String> {
    if field.is_empty() {
        return Ok(None);
    }
    let starts_alnum = field
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    let all_valid = field
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if starts_alnum && all_valid {
        Ok(Some(field.to_string()))
    } else {
        Err(format!(
            "line {line_no}: invalid serial group `{field}` (lowercase letters, digits, hyphens; start with a letter or digit)"
        ))
    }
}

/// Repo-relative, `/`-separated paths only: no absolute paths, no
/// backslashes, no `.`/`..`/empty components, no control characters and no
/// `:` (a Windows drive prefix is always a mistake here).
fn validate_path(path: &str, line_no: usize) -> Result<(), String> {
    let bad = |why: &str| format!("line {line_no}: invalid path `{path}` ({why})");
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
    Ok(())
}

/// Component-wise overlap: equal paths, or one is a parent of the other.
/// `tools/a` and `tools/ab` share a prefix but not a component boundary,
/// so they do not overlap.
fn overlaps(a: &str, b: &str) -> bool {
    let a: Vec<&str> = a.split('/').collect();
    let b: Vec<&str> = b.split('/').collect();
    let shared = a.len().min(b.len());
    a[..shared] == b[..shared]
}

/// Rank candidates and fill `slots`. Returns decisions in rank order, plus
/// counts of selected and skipped candidates. Skips never abort the run:
/// independent runnable work stays visible.
fn select(snap: &Snapshot, slots: u32) -> (Vec<Decision>, usize, usize) {
    let mut candidates: Vec<usize> = snap
        .issues
        .iter()
        .enumerate()
        .filter(|(_, row)| row.status == "READY" && row.optin)
        .map(|(index, _)| index)
        .collect();
    candidates.sort_by_key(|&index| {
        let row = &snap.issues[index];
        (row.priority, row.seq, row.number)
    });

    let mut selected: Vec<usize> = Vec::new();
    let mut decisions: Vec<Decision> = Vec::with_capacity(candidates.len());
    let mut skipped_count = 0usize;
    for index in candidates {
        let row = &snap.issues[index];
        if let Some(reason) = blocked_reason(snap, row, &selected) {
            decisions.push(Decision::Skipped { index, reason });
            skipped_count += 1;
            continue;
        }
        if selected.len() as u32 >= slots {
            decisions.push(Decision::Skipped {
                index,
                reason: format!("no free slot ({}/{} slots filled)", selected.len(), slots),
            });
            skipped_count += 1;
            continue;
        }
        selected.push(index);
        decisions.push(Decision::Selected {
            index,
            slot: selected.len(),
        });
    }
    (decisions, selected.len(), skipped_count)
}

/// First blocker for `row`, in a fixed check order so the same snapshot
/// always reports the same reason: dependencies, path overlap (active
/// locks, then open PRs, then already selected tasks), serial group.
fn blocked_reason(snap: &Snapshot, row: &IssueRow, selected: &[usize]) -> Option<String> {
    for dep in &row.deps {
        let status = snap
            .issues
            .iter()
            .find(|other| other.number == *dep)
            .map(|other| other.status.as_str());
        if status != Some("VERIFIED") {
            let why = match status {
                Some(status) => format!("status {status}"),
                None => "no issue record".to_string(),
            };
            return Some(format!("dependency #{dep} not VERIFIED ({why})"));
        }
    }
    for path in &row.paths {
        for lock in &snap.active {
            for locked in &lock.paths {
                if overlaps(path, locked) {
                    return Some(format!(
                        "path conflict: `{path}` overlaps `{locked}` of active lock #{}",
                        lock.issue
                    ));
                }
            }
        }
        for pr in &snap.prs {
            for changed in &pr.paths {
                if overlaps(path, changed) {
                    return Some(format!(
                        "path conflict: `{path}` overlaps `{changed}` of open PR #{}",
                        pr.number
                    ));
                }
            }
        }
        for &index in selected {
            let picked = &snap.issues[index];
            for chosen in &picked.paths {
                if overlaps(path, chosen) {
                    return Some(format!(
                        "path conflict: `{path}` overlaps `{chosen}` of selected #{}",
                        picked.number
                    ));
                }
            }
        }
    }
    if let Some(group) = &row.group {
        for lock in &snap.active {
            if lock.group.as_deref() == Some(group.as_str()) {
                return Some(format!(
                    "serial group `{group}` busy (active lock #{})",
                    lock.issue
                ));
            }
        }
        for &index in selected {
            let picked = &snap.issues[index];
            if picked.group.as_deref() == Some(group.as_str()) {
                return Some(format!(
                    "serial group `{group}` busy (selected #{})",
                    picked.number
                ));
            }
        }
    }
    None
}

/// Deterministic preview text: banner, decisions in rank order (selected
/// items numbered by slot, skipped items with reasons), then the
/// not-opted-in READY rows and a summary.
fn render(
    snap: &Snapshot,
    decisions: &[Decision],
    selected_count: usize,
    skipped_count: usize,
    slots: u32,
) -> String {
    let mut out = String::new();
    push_line(
        &mut out,
        "dispatch preview (read-only; nothing is dispatched or changed)",
    );
    push_line(&mut out, &format!("slots: {slots}"));
    for decision in decisions {
        match decision {
            Decision::Selected { index, slot } => {
                let row = &snap.issues[*index];
                push_line(
                    &mut out,
                    &format!(
                        "{slot}. #{} {} seq {} paths=[{}] group=[{}]",
                        row.number,
                        PRIORITIES[row.priority],
                        row.seq,
                        row.paths.join(" "),
                        row.group.as_deref().unwrap_or("")
                    ),
                );
            }
            Decision::Skipped { index, reason } => {
                let row = &snap.issues[*index];
                push_line(
                    &mut out,
                    &format!(
                        "skipped #{} {} seq {}: {reason}",
                        row.number, PRIORITIES[row.priority], row.seq
                    ),
                );
            }
        }
    }
    let mut ignored: Vec<u32> = snap
        .issues
        .iter()
        .filter(|row| row.status == "READY" && !row.optin)
        .map(|row| row.number)
        .collect();
    ignored.sort_unstable();
    if !ignored.is_empty() {
        let refs = ignored
            .iter()
            .map(|number| format!("#{number}"))
            .collect::<Vec<_>>();
        push_line(&mut out, &format!("not opted in: {}", refs.join(" ")));
    }
    push_line(
        &mut out,
        &format!(
            "end: {selected_count} selected, {skipped_count} skipped, {} not opted in, {selected_count}/{slots} slots filled",
            ignored.len(),
        ),
    );
    out
}

fn push_line(out: &mut String, text: &str) {
    out.push_str(PREVIEW_TAG);
    out.push_str(": ");
    out.push_str(text);
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// `issue` row builder with every field spelled out.
    #[allow(clippy::too_many_arguments)]
    fn issue_row(
        number: u32,
        status: &str,
        optin: &str,
        priority: &str,
        seq: u32,
        paths: &str,
        deps: &str,
        group: &str,
    ) -> String {
        format!("issue\t{number}\t{status}\t{optin}\t{priority}\t{seq}\t{paths}\t{deps}\t{group}")
    }

    /// An opted-in READY candidate with no dependencies and no group.
    fn cand(number: u32, priority: &str, seq: u32, paths: &str) -> String {
        issue_row(number, "READY", "yes", priority, seq, paths, "", "")
    }

    /// An opted-in READY candidate inside a serial group.
    fn cand_grouped(number: u32, priority: &str, seq: u32, paths: &str, group: &str) -> String {
        issue_row(number, "READY", "yes", priority, seq, paths, "", group)
    }

    /// A status-only record another row may depend on.
    fn dep_row(number: u32, status: &str) -> String {
        issue_row(number, status, "no", "P0", 0, "docs/archive", "", "")
    }

    fn active(issue: u32, paths: &str, group: &str) -> String {
        format!("active\t{issue}\t{paths}\t{group}")
    }

    fn openpr(number: u32, paths: &str) -> String {
        format!("openpr\t{number}\t{paths}")
    }

    fn snap(rows: &[String]) -> String {
        rows.join("\n") + "\n"
    }

    /// Each `want` line must appear, in the given order.
    fn assert_in_order(out: &str, want: &[&str]) {
        let mut last = 0;
        for line in want {
            let at = out
                .find(line)
                .unwrap_or_else(|| panic!("missing `{line}`:\n{out}"));
            assert!(at > last, "wrong order, `{line}` came too early:\n{out}");
            last = at;
        }
    }

    #[test]
    fn ranks_priority_then_sequence_then_issue_number() {
        let rows = [
            cand(300, "P2", 1, "docs/a"),
            cand(200, "P1", 9, "docs/b"),
            cand(100, "P1", 9, "docs/c"),
            cand(5, "P0", 50, "docs/d"),
        ];
        let out = preview(&snap(&rows), 4).unwrap();
        assert_in_order(
            &out,
            &[
                "preview: 1. #5 P0 seq 50 paths=[docs/d] group=[]",
                "preview: 2. #100 P1 seq 9 paths=[docs/c] group=[]",
                "preview: 3. #200 P1 seq 9 paths=[docs/b] group=[]",
                "preview: 4. #300 P2 seq 1 paths=[docs/a] group=[]",
            ],
        );
    }

    #[test]
    fn slots_cap_the_selection_and_zero_is_a_valid_quota() {
        let rows = [
            cand(10, "P0", 1, "tools/x"),
            cand(11, "P1", 1, "tools/y"),
            cand(12, "P2", 1, "tools/z"),
        ];
        let out = preview(&snap(&rows), 2).unwrap();
        assert_in_order(
            &out,
            &[
                "preview: 1. #10 P0 seq 1",
                "preview: 2. #11 P1 seq 1",
                "skipped #12 P2 seq 1: no free slot (2/2 slots filled)",
            ],
        );

        let out = preview(&snap(&rows), 0).unwrap();
        assert_eq!(out.matches("no free slot (0/0 slots filled)").count(), 3);
        assert!(out.contains("0/0 slots filled"), "{out}");

        let out = preview(&snap(&rows), 5).unwrap();
        assert!(!out.contains("no free slot"), "{out}");
        assert!(out.contains("3/5 slots filled"), "{out}");
    }

    #[test]
    fn a_blocked_front_runner_promotes_the_next_candidate() {
        let rows = [
            cand(10, "P0", 1, "tools/x"),
            cand(11, "P1", 1, "docs/y"),
            active(1, "tools/x", ""),
        ];
        let out = preview(&snap(&rows), 1).unwrap();
        assert_in_order(
            &out,
            &[
                "skipped #10 P0 seq 1: path conflict: `tools/x` overlaps `tools/x` of active lock #1",
                "preview: 1. #11 P1 seq 1",
                "end: 1 selected, 1 skipped, 0 not opted in, 1/1 slots filled",
            ],
        );
    }

    #[test]
    fn a_verified_dependency_is_selectable() {
        let rows = [
            issue_row(10, "READY", "yes", "P1", 1, "tools/new", "90", ""),
            dep_row(90, "VERIFIED"),
        ];
        let out = preview(&snap(&rows), 1).unwrap();
        assert!(out.contains("preview: 1. #10 P1 seq 1"), "{out}");
        assert!(out.contains("1/1 slots filled"), "{out}");
    }

    #[test]
    fn unverified_dependencies_are_skipped_with_their_actual_status() {
        let rows = [
            issue_row(10, "READY", "yes", "P0", 1, "tools/a", "90 91", ""),
            issue_row(11, "READY", "yes", "P0", 2, "docs/b", "92", ""),
            issue_row(12, "READY", "yes", "P0", 3, "docs/c", "93", ""),
            dep_row(90, "VERIFIED"),
            dep_row(91, "READY"),
            dep_row(92, "MERGED"),
        ];
        let out = preview(&snap(&rows), 3).unwrap();
        assert_in_order(
            &out,
            &[
                "skipped #10 P0 seq 1: dependency #91 not VERIFIED (status READY)",
                "skipped #11 P0 seq 2: dependency #92 not VERIFIED (status MERGED)",
                "skipped #12 P0 seq 3: dependency #93 not VERIFIED (no issue record)",
            ],
        );
        assert!(out.contains("end: 0 selected, 3 skipped"), "{out}");
    }

    #[test]
    fn a_skipped_dependency_does_not_hide_independent_work() {
        let rows = [
            issue_row(10, "READY", "yes", "P0", 1, "tools/a", "91", ""),
            cand(11, "P1", 1, "docs/b"),
            dep_row(91, "BLOCKED"),
        ];
        let out = preview(&snap(&rows), 2).unwrap();
        assert_in_order(
            &out,
            &[
                "skipped #10 P0 seq 1: dependency #91 not VERIFIED (status BLOCKED)",
                "preview: 1. #11 P1 seq 1",
            ],
        );
    }

    #[test]
    fn dependencies_are_reported_before_the_slot_shortage() {
        let rows = [
            cand(10, "P0", 1, "tools/a"),
            issue_row(11, "READY", "yes", "P1", 1, "tools/b", "99", ""),
        ];
        let out = preview(&snap(&rows), 1).unwrap();
        // The fixed check order reports the dependency, not the used slot.
        assert!(
            out.contains("skipped #11 P1 seq 1: dependency #99 not VERIFIED"),
            "{out}"
        );
    }

    #[test]
    fn parent_and_child_paths_overlap_in_both_directions() {
        // The active lock holds the parent directory (trailing `/` is
        // normalized away before the comparison).
        let rows = [
            cand(10, "P0", 1, "docs/deep/file.md"),
            active(1, "docs/", ""),
        ];
        let out = preview(&snap(&rows), 1).unwrap();
        assert!(
            out.contains("path conflict: `docs/deep/file.md` overlaps `docs` of active lock #1"),
            "{out}"
        );

        // The active lock holds a child file; the candidate is the parent.
        let rows = [
            cand(10, "P0", 1, "tools/"),
            active(2, "tools/talkdnd-dev/src/lib.rs", ""),
        ];
        let out = preview(&snap(&rows), 1).unwrap();
        assert!(
            out.contains(
                "path conflict: `tools` overlaps `tools/talkdnd-dev/src/lib.rs` of active lock #2"
            ),
            "{out}"
        );

        // Sibling names sharing a prefix do not overlap.
        let rows = [cand(10, "P0", 1, "tools/a"), active(3, "tools/ab", "")];
        let out = preview(&snap(&rows), 1).unwrap();
        assert!(out.contains("preview: 1. #10 P0 seq 1"), "{out}");
    }

    #[test]
    fn open_pr_changed_paths_conflict() {
        let rows = [
            cand(10, "P0", 1, "docs/PLAN.md"),
            openpr(44, "docs/PLAN.md"),
        ];
        let out = preview(&snap(&rows), 1).unwrap();
        assert!(
            out.contains("path conflict: `docs/PLAN.md` overlaps `docs/PLAN.md` of open PR #44"),
            "{out}"
        );
        assert!(out.contains("end: 0 selected, 1 skipped"), "{out}");
    }

    #[test]
    fn already_selected_tasks_conflict() {
        let rows = [
            cand(10, "P0", 1, "tools/x"),
            cand(11, "P1", 1, "tools/x/sub.rs"),
        ];
        let out = preview(&snap(&rows), 2).unwrap();
        assert_in_order(
            &out,
            &[
                "preview: 1. #10 P0 seq 1",
                "skipped #11 P1 seq 1: path conflict: `tools/x/sub.rs` overlaps `tools/x` of selected #10",
            ],
        );
    }

    #[test]
    fn an_active_lock_holds_its_serial_group() {
        let rows = [
            cand_grouped(10, "P0", 1, "tools/a", "rust-ci"),
            active(1, "docs/held", "rust-ci"),
        ];
        let out = preview(&snap(&rows), 1).unwrap();
        assert!(
            out.contains("skipped #10 P0 seq 1: serial group `rust-ci` busy (active lock #1)"),
            "{out}"
        );
        assert!(out.contains("end: 0 selected, 1 skipped"), "{out}");
    }

    #[test]
    fn serial_groups_hold_one_slot_at_a_time() {
        let rows = [
            cand_grouped(10, "P0", 1, "tools/a", "rust-ci"),
            cand_grouped(11, "P1", 1, "tools/b", "rust-ci"),
            cand(12, "P2", 1, "tools/c"),
        ];
        let out = preview(&snap(&rows), 3).unwrap();
        assert_in_order(
            &out,
            &[
                "preview: 1. #10 P0 seq 1",
                "skipped #11 P1 seq 1: serial group `rust-ci` busy (selected #10)",
                "preview: 2. #12 P2 seq 1",
                "end: 2 selected, 1 skipped",
            ],
        );
    }

    #[test]
    fn rows_that_are_not_opted_in_ready_are_listed_not_ranked() {
        let rows = [
            issue_row(10, "READY", "no", "P2", 1, "tools/a", "", ""),
            issue_row(11, "PLANNED", "yes", "P0", 1, "tools/b", "", ""),
            cand(12, "P1", 1, "docs/c"),
        ];
        let out = preview(&snap(&rows), 5).unwrap();
        assert!(out.contains("not opted in: #10"), "{out}");
        assert!(out.contains("preview: 1. #12 P1 seq 1"), "{out}");
        // A PLANNED row is dependency context only: never ranked, skipped
        // or listed.
        assert!(!out.contains("#11"), "{out}");
    }

    #[test]
    fn comments_blank_lines_crlf_and_a_bom_are_tolerated() {
        let text = format!(
            "\u{feff}# a comment\r\n\r\n{}\r\n",
            cand(10, "P1", 1, "tools/a")
        );
        let out = preview(&text, 1).unwrap();
        assert!(out.contains("preview: 1. #10 P1 seq 1"), "{out}");

        let out = preview("", 1).unwrap();
        assert!(
            out.contains("end: 0 selected, 0 skipped, 0 not opted in, 0/1 slots filled"),
            "{out}"
        );
    }

    #[test]
    fn malformed_records_reject_the_whole_snapshot() {
        let cases: Vec<(&str, String)> = vec![
            (
                "unknown record type `bogus`",
                snap(&["bogus\t1\tx".to_string()]),
            ),
            (
                "issue record needs 9 tab-separated fields, got 8",
                snap(&["issue\t7\tREADY\tyes\tP1\t1\ttools/a\t".to_string()]),
            ),
            (
                "active record needs 4 tab-separated fields, got 3",
                snap(&["active\t5\ttools/a".to_string()]),
            ),
            (
                "openpr record needs 3 tab-separated fields, got 2",
                snap(&["openpr\t9".to_string()]),
            ),
            (
                "unknown status `READYY`",
                snap(&[issue_row(7, "READYY", "yes", "P1", 1, "tools/a", "", "")]),
            ),
            (
                "opt-in must be `yes` or `no`",
                snap(&[issue_row(7, "READY", "maybe", "P1", 1, "tools/a", "", "")]),
            ),
            (
                "priority must be one of P0..P3",
                snap(&[issue_row(7, "READY", "yes", "P4", 1, "tools/a", "", "")]),
            ),
            (
                "sequence `x` is not a number",
                // `issue_row` takes a numeric sequence, so build this one row
                // literally to keep `x` in the sequence field.
                snap(&["issue\t7\tREADY\tyes\tP1\tx\ttools/a\t\t".to_string()]),
            ),
            (
                "issue number `0` must be at least 1",
                snap(&[issue_row(0, "READY", "yes", "P1", 1, "tools/a", "", "")]),
            ),
            (
                "invalid path `/etc/passwd` (must be repo-relative, not absolute)",
                snap(&[issue_row(7, "READY", "yes", "P1", 1, "/etc/passwd", "", "")]),
            ),
            (
                "backslash is not a path separator",
                snap(&[issue_row(7, "READY", "yes", "P1", 1, "tools\\a", "", "")]),
            ),
            (
                "`.` or `..` components are not allowed",
                snap(&[issue_row(7, "READY", "yes", "P1", 1, "tools/../a", "", "")]),
            ),
            (
                "invalid path `tools//a` (empty component)",
                snap(&[issue_row(7, "READY", "yes", "P1", 1, "tools//a", "", "")]),
            ),
            (
                "component contains `:`",
                snap(&[issue_row(7, "READY", "yes", "P1", 1, "C:/repo", "", "")]),
            ),
            (
                "invalid path `bad\u{7}path` (control characters are not allowed)",
                snap(&[issue_row(
                    7,
                    "READY",
                    "yes",
                    "P1",
                    1,
                    "bad\u{7}path",
                    "",
                    "",
                )]),
            ),
            (
                "duplicate path `tools/a`",
                snap(&[issue_row(
                    7,
                    "READY",
                    "yes",
                    "P1",
                    1,
                    "tools/a tools/a",
                    "",
                    "",
                )]),
            ),
            (
                "duplicate dependency #90",
                snap(&[issue_row(
                    7, "READY", "yes", "P1", 1, "tools/a", "90 90", "",
                )]),
            ),
            (
                "dependency `x` is not a number",
                snap(&[issue_row(7, "READY", "yes", "P1", 1, "tools/a", "x", "")]),
            ),
            (
                "issue #7 depends on itself",
                snap(&[issue_row(7, "READY", "yes", "P1", 1, "tools/a", "7", "")]),
            ),
            (
                "invalid serial group `Rust-CI`",
                snap(&[issue_row(
                    7, "READY", "yes", "P1", 1, "tools/a", "", "Rust-CI",
                )]),
            ),
            (
                "active lock #5 lists no paths",
                snap(&["active\t5\t\t".to_string()]),
            ),
            (
                "open PR #9 lists no changed paths",
                snap(&["openpr\t9\t".to_string()]),
            ),
            (
                "duplicate issue row #7",
                snap(&[cand(7, "P1", 1, "tools/a"), cand(7, "P2", 1, "tools/b")]),
            ),
            (
                "duplicate active lock #5",
                snap(&[active(5, "tools/a", ""), active(5, "docs/b", "")]),
            ),
            (
                "duplicate open PR #9",
                snap(&[openpr(9, "tools/a"), openpr(9, "docs/b")]),
            ),
            (
                "is an opted-in READY row but lists no paths",
                snap(&[issue_row(7, "READY", "yes", "P1", 1, "", "", "")]),
            ),
            (
                "issue #7 is READY and opted in but already holds an active lock",
                snap(&[cand(7, "P1", 1, "tools/a"), active(7, "tools/other", "")]),
            ),
        ];
        for (needle, text) in cases {
            let Err(err) = preview(&text, 1) else {
                panic!("`{needle}` was accepted");
            };
            assert!(err.contains(needle), "case `{needle}` failed: {err}");
        }
    }

    #[test]
    fn repeated_previews_of_one_snapshot_are_identical() {
        let rows = [
            cand(10, "P0", 1, "tools/a"),
            cand(11, "P1", 2, "tools/b"),
            active(1, "docs/x", "docs-group"),
            openpr(9, "docs/y"),
            issue_row(12, "READY", "no", "P2", 1, "docs/z", "", ""),
        ];
        let text = snap(&rows);
        let first = preview(&text, 2).unwrap();
        let second = preview(&text, 2).unwrap();
        assert_eq!(first, second);
        assert!(first.starts_with("preview: dispatch preview"), "{first}");
        assert!(
            first.lines().all(|line| line.starts_with("preview: ")),
            "{first}"
        );
    }

    #[test]
    fn parse_args_takes_the_snapshot_and_the_required_slots() {
        let (snapshot, slots) =
            parse_args(&["snap.tsv".into(), "--slots".into(), "3".into()]).unwrap();
        assert_eq!((snapshot.as_str(), slots), ("snap.tsv", 3));
        let (snapshot, slots) = parse_args(&["--slots=2".into(), "snap.tsv".into()]).unwrap();
        assert_eq!((snapshot.as_str(), slots), ("snap.tsv", 2));

        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&["snap.tsv".to_string()]).is_err());
        assert!(parse_args(&["snap.tsv".into(), "--slots".into()]).is_err());
        assert!(parse_args(&["snap.tsv".into(), "--slots".into(), "x".into()]).is_err());
        assert!(parse_args(&["snap.tsv".into(), "--slots".into(), "-1".into()]).is_err());
        let extra = ["snap.tsv", "--slots", "3", "extra"].map(String::from);
        assert!(parse_args(&extra).is_err());
        assert!(parse_args(&["--slots".into(), "3".into()]).is_err());
        let err = parse_args(&["snap.tsv".to_string(), "--nope".to_string()]).unwrap_err();
        assert_eq!(err, usage());
    }

    #[test]
    fn run_reads_a_snapshot_file_and_reports_a_missing_one() {
        let dir = std::env::temp_dir().join(format!("talkdnd-dev-preview-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("snapshot.tsv");
        fs::write(&path, cand(10, "P1", 1, "tools/a")).unwrap();
        let args = vec![path.display().to_string(), "--slots".into(), "1".into()];
        assert_eq!(run(&args).unwrap(), 0);

        let missing = dir.join("missing.tsv");
        let args = vec![missing.display().to_string(), "--slots".into(), "1".into()];
        let err = run(&args).unwrap_err();
        assert!(err.contains("missing.tsv"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }
}
