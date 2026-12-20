//! End-to-end CLI regression tests for GitHub Issue #605 (items #2, #3, #6, #7, #8).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch_root(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("talkdnd-issue605-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(p.join("Saves")).unwrap();
    fs::write(p.join("AGENTS.md"), "x").unwrap();
    p
}

fn run_cli(root: &Path, args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_talkdnd"))
        .arg("--root")
        .arg(root)
        .args(args)
        .env("TALKDND_NO_PDF2MD", "1")
        .env("TALKDND_COMBAT_SIM", root.join("no-such-combat-sim"))
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn ok(root: &Path, args: &[&str]) -> String {
    let (good, stdout, stderr) = run_cli(root, args);
    assert!(good, "{args:?} failed:\nstdout: {stdout}\nstderr: {stderr}");
    stdout
}

fn new_save(tag: &str, extra_new_args: &[&str]) -> (PathBuf, PathBuf) {
    let r = scratch_root(tag);
    let mut args = vec!["new", "--date", "2030-06-01"];
    args.extend_from_slice(extra_new_args);
    ok(&r, &args);
    let save = r.join("Saves/2030-06-01-01");
    (r, save)
}

fn latest_session_log(save: &Path) -> PathBuf {
    let mut logs: Vec<PathBuf> = fs::read_dir(save.join("Sessions"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("md"))
        .collect();
    logs.sort();
    logs.pop().expect("session log exists")
}

/// Issue #605 item #2:
/// Default `db search` must not expose unregistered/unrevealed original NPCs
/// via session log lines (neither directly nor in adjacent snippets), including
/// legacy logs written without `[DM]`. `--include-dm` must still find them.
#[test]
fn issue_605_original_npc_hidden_from_default_db_search() {
    let (r, save) = new_save("orig-leak", &["--scope", "2", "--ratio", "25"]);
    // Seed enough canon progress so two original NPCs fit inside the 25% budget.
    for i in 1..=8 {
        ok(&r, &["reveal", "add", &format!("公知线索{i}")]);
    }
    ok(&r, &["log", "队伍抵达石桥镇酒馆"]);
    ok(
        &r,
        &[
            "original",
            "add",
            "--type",
            "npc",
            "--name",
            "NightWarden",
            "--hidden",
            "ShadowTreaty",
        ],
    );
    ok(
        &r,
        &[
            "original",
            "add",
            "--type",
            "npc",
            "--name",
            "暗夜守望",
            "--hidden",
            "暗影密约",
        ],
    );
    ok(&r, &["log", "酒馆老板端来热麦酒"]);

    // Inject a legacy session log line without a `[DM]` marker to verify
    // historical saves are protected once rebuilt.
    let log_path = latest_session_log(&save);
    let mut log_text = fs::read_to_string(&log_path).unwrap();
    log_text.push_str("- [12:00] 原创登记 O-003：NPC「LegacySpy」（common，未分章）\n");
    fs::write(&log_path, log_text).unwrap();

    // `known` must not list hidden originals.
    let known = ok(&r, &["known"]);
    assert!(!known.contains("NightWarden"), "{known}");
    assert!(!known.contains("暗夜守望"), "{known}");

    // Build SQLite shadow index and test default (player-safe) searches.
    ok(&r, &["db", "rebuild"]);
    for query in ["NightWarden", "暗夜守望", "LegacySpy", "原创登记"] {
        let out = ok(&r, &["db", "search", query, "--json"]);
        let hits: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            hits.as_array().unwrap().len(),
            0,
            "default db search for `{query}` must not leak original registration: {out}"
        );
    }

    // Adjacent public hit snippet must not quote the DM registration line either.
    let adj = ok(&r, &["db", "search", "石桥镇酒馆", "--json"]);
    assert!(adj.contains("石桥镇酒馆"), "{adj}");
    assert!(!adj.contains("NightWarden"), "{adj}");
    assert!(!adj.contains("暗夜守望"), "{adj}");
    assert!(!adj.contains("LegacySpy"), "{adj}");
    assert!(!adj.contains("原创登记"), "{adj}");

    // DM search with `--include-dm` still finds both new and legacy entries.
    for query in ["NightWarden", "暗夜守望", "LegacySpy"] {
        let dm = ok(&r, &["db", "search", query, "--include-dm", "--json"]);
        let hits: serde_json::Value = serde_json::from_str(&dm).unwrap();
        assert!(
            !hits.as_array().unwrap().is_empty(),
            "--include-dm should find `{query}`: {dm}"
        );
    }

    let _ = fs::remove_dir_all(&r);
}

/// Issue #605 item #3:
/// When optional `save.db` refresh fails after a primary write succeeded,
/// `audit::after_command` must already have completed so `talkdnd check` stays
/// clean, and the error must direct the user to `talkdnd db rebuild` without
/// retrying the primary command.
#[test]
fn issue_605_savedb_refresh_failure_still_audits_primary_write() {
    let (r, save) = new_save("db-audit", &[]);
    ok(&r, &["time", "enable"]);
    ok(&r, &["db", "rebuild"]);
    let clean = ok(&r, &["check"]);
    assert!(clean.contains("integrity: OK"), "{clean}");

    // Corrupt save.db before running a write command.
    fs::write(save.join("save.db"), b"corrupt-sqlite-header-bytes").unwrap();
    let (good, stdout, stderr) = run_cli(&r, &["time", "advance", "--days", "1"]);
    assert!(
        !good,
        "corrupt save.db refresh should return non-zero:\nstdout={stdout}\nstderr={stderr}"
    );
    let combined = format!("{stdout}{stderr}");
    assert!(
        combined.contains("已生效") && combined.contains("db rebuild"),
        "error should explain primary write succeeded and how to rebuild index: {combined}"
    );

    // Primary write took effect and integrity audit was updated: `check` is clean.
    let wt = fs::read_to_string(save.join("world-time.yaml")).unwrap();
    assert!(wt.contains("elapsed_days: 1"), "{wt}");
    let check_out = ok(&r, &["check"]);
    assert!(
        check_out.contains("integrity: OK"),
        "check must not misreport out-of-band edit: {check_out}"
    );
    assert!(
        !check_out.contains("changed outside the tools"),
        "{check_out}"
    );

    // Rebuilding the index repairs save.db without double-advancing world time.
    ok(&r, &["db", "rebuild"]);
    let show = ok(&r, &["time", "show"]);
    assert!(show.contains("已过天数：1"), "{show}");
    let log = fs::read_to_string(latest_session_log(&save)).unwrap();
    let advance_lines = log.lines().filter(|l| l.contains("已过天数 0 → 1")).count();
    assert_eq!(
        advance_lines, 1,
        "world time should only advance once:\n{log}"
    );

    let _ = fs::remove_dir_all(&r);
}

/// Issue #605 item #6:
/// Same-second checkpoints must retain the newest 10 in true creation order
/// regardless of reason slug lexicographic order, repeated reasons (>9), or
/// missing reasons.
#[test]
fn issue_605_same_second_checkpoints_preserve_creation_order() {
    let (r, _save) = new_save("cp-order", &[]);
    let reasons = [
        "z9", "z8", "z7", "z6", "z5", "z4", "z3", "z2", "z1", "z0", "a",
    ];
    for reason in reasons {
        ok(&r, &["checkpoint", "snapshot", "--reason", reason]);
    }
    let list_json = ok(&r, &["checkpoint", "list", "--json"]);
    let entries: Vec<serde_json::Value> = serde_json::from_str(&list_json).unwrap();
    assert_eq!(entries.len(), 10, "{list_json}");
    let got_reasons: Vec<&str> = entries
        .iter()
        .map(|e| e["reason"].as_str().unwrap())
        .collect();
    assert_eq!(
        got_reasons,
        vec!["z8", "z7", "z6", "z5", "z4", "z3", "z2", "z1", "z0", "a"],
        "oldest z9 must be pruned and newest `a` kept last"
    );

    // >9 same-reason checkpoints in rapid succession.
    let (r2, _save2) = new_save("cp-same-reason", &[]);
    let mut created_ids = Vec::new();
    for _ in 0..12 {
        let out = ok(
            &r2,
            &["checkpoint", "snapshot", "--reason", "loop", "--json"],
        );
        let m: serde_json::Value = serde_json::from_str(&out).unwrap();
        created_ids.push(m["id"].as_str().unwrap().to_string());
    }
    let list_json = ok(&r2, &["checkpoint", "list", "--json"]);
    let entries: Vec<serde_json::Value> = serde_json::from_str(&list_json).unwrap();
    let kept_ids: Vec<String> = entries
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(kept_ids, created_ids[2..], "same-reason >9 order mismatch");

    // >9 no-reason checkpoints in rapid succession.
    let (r3, _save3) = new_save("cp-no-reason", &[]);
    let mut created_ids = Vec::new();
    for _ in 0..12 {
        let out = ok(&r3, &["checkpoint", "snapshot", "--json"]);
        let m: serde_json::Value = serde_json::from_str(&out).unwrap();
        created_ids.push(m["id"].as_str().unwrap().to_string());
    }
    let list_json = ok(&r3, &["checkpoint", "list", "--json"]);
    let entries: Vec<serde_json::Value> = serde_json::from_str(&list_json).unwrap();
    let kept_ids: Vec<String> = entries
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(kept_ids, created_ids[2..], "no-reason >9 order mismatch");

    let _ = fs::remove_dir_all(&r);
    let _ = fs::remove_dir_all(&r2);
    let _ = fs::remove_dir_all(&r3);
}

/// Issue #605 item #7:
/// When `clocks.yaml` has an incompatible version or unparseable YAML,
/// `time advance` must fail before modifying `world-time.yaml`, `clocks.yaml`,
/// or the session log.
#[test]
fn issue_605_bad_clocks_yaml_leaves_world_time_and_log_untouched() {
    let (r, save) = new_save("clock-ver", &[]);
    ok(&r, &["time", "enable"]);
    ok(&r, &["clock", "add", "phase", "--cadence-days", "1"]);

    let wt_path = save.join("world-time.yaml");
    let clocks_path = save.join("clocks.yaml");
    let log_path = latest_session_log(&save);

    // Case 1: incompatible clocks.yaml version (v2).
    let clocks_v1 = fs::read_to_string(&clocks_path).unwrap();
    let clocks_v2 = clocks_v1.replacen("version: 1", "version: 2", 1);
    fs::write(&clocks_path, &clocks_v2).unwrap();

    let wt_before = fs::read(&wt_path).unwrap();
    let clocks_before = fs::read(&clocks_path).unwrap();
    let log_before = fs::read(&log_path).unwrap();

    let (good, _out, err) = run_cli(&r, &["time", "advance", "--days", "1"]);
    assert!(!good, "incompatible clocks.yaml version must fail: {err}");
    assert_eq!(
        fs::read(&wt_path).unwrap(),
        wt_before,
        "world-time.yaml mutated"
    );
    assert_eq!(
        fs::read(&clocks_path).unwrap(),
        clocks_before,
        "clocks.yaml mutated"
    );
    assert_eq!(
        fs::read(&log_path).unwrap(),
        log_before,
        "session log mutated"
    );

    // Case 2: unparseable clocks.yaml.
    fs::write(&clocks_path, "version: [unclosed\n").unwrap();
    let clocks_bad = fs::read(&clocks_path).unwrap();

    let (good, _out, err) = run_cli(&r, &["time", "advance", "--days", "1"]);
    assert!(!good, "unparseable clocks.yaml must fail: {err}");
    assert_eq!(
        fs::read(&wt_path).unwrap(),
        wt_before,
        "world-time.yaml mutated"
    );
    assert_eq!(
        fs::read(&clocks_path).unwrap(),
        clocks_bad,
        "clocks.yaml mutated"
    );
    assert_eq!(
        fs::read(&log_path).unwrap(),
        log_before,
        "session log mutated"
    );

    let _ = fs::remove_dir_all(&r);
}

/// Issue #605 item #8:
/// Deleting the highest memory ID (or deleting all entries) must never cause
/// subsequent `memory add` commands to reuse an old ID across reloads.
#[test]
fn issue_605_memory_remove_highest_id_never_reuses_ids() {
    let (r, _save) = new_save("mem-id", &[]);
    let out1 = ok(&r, &["memory", "add", "First"]);
    assert!(out1.contains("M-001"), "{out1}");
    let out2 = ok(&r, &["memory", "add", "Second"]);
    assert!(out2.contains("M-002"), "{out2}");

    // Delete highest ID (M-002); next must be M-003, not M-002.
    ok(&r, &["memory", "remove", "M-002"]);
    let out3 = ok(&r, &["memory", "add", "Third"]);
    assert!(
        out3.contains("M-003"),
        "expected M-003 after deleting M-002: {out3}"
    );

    // Delete all remaining entries; next must be M-004, not M-001.
    ok(&r, &["memory", "remove", "M-001"]);
    ok(&r, &["memory", "remove", "M-003"]);
    let out4 = ok(&r, &["memory", "add", "Fourth"]);
    assert!(
        out4.contains("M-004"),
        "expected M-004 after clearing all: {out4}"
    );

    let _ = fs::remove_dir_all(&r);
}
