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

/// PR #606 review item #2:
/// Legacy session logs with multi-line original names must route continuation
/// lines to `dm_only`, keep following public lines searchable, and auto-refresh
/// existing indexes via the bumped projection fingerprint.
#[test]
fn issue_605_legacy_multiline_original_name_hidden_from_public_search() {
    let (r, save) = new_save("orig-multiline", &[]);
    ok(&r, &["db", "rebuild"]);

    let log_path = latest_session_log(&save);
    let mut text = fs::read_to_string(&log_path).unwrap();
    text.push_str("- [12:29] 队伍进入北门酒馆\n");
    text.push_str("- [12:30] 原创登记 O-001：NPC「Masked\n");
    text.push_str("NightWarden」（common，未分章）\n");
    text.push_str("- [12:31] 队伍离开前往广场\n");
    fs::write(&log_path, text).unwrap();

    // Auto-rebuild on `db search` must hide both lines of the legacy entry.
    for query in ["NightWarden", "Masked"] {
        let out = ok(&r, &["db", "search", query, "--json"]);
        let hits: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            hits.as_array().unwrap().len(),
            0,
            "default search for `{query}` leaked multi-line legacy original: {out}"
        );
    }

    // Adjacent public entries remain searchable and their snippets do not leak.
    let pub_out = ok(&r, &["db", "search", "广场", "--json"]);
    assert!(pub_out.contains("队伍离开前往广场"), "{pub_out}");
    assert!(!pub_out.contains("NightWarden"), "{pub_out}");
    assert!(!pub_out.contains("Masked"), "{pub_out}");

    // `--include-dm` still finds the multi-line entry.
    let dm_out = ok(
        &r,
        &["db", "search", "NightWarden", "--include-dm", "--json"],
    );
    let dm_hits: serde_json::Value = serde_json::from_str(&dm_out).unwrap();
    assert!(!dm_hits.as_array().unwrap().is_empty(), "{dm_out}");

    let _ = fs::remove_dir_all(&r);
}

/// PR #606 review item #1:
/// SQLite BUSY/LOCKED errors must preserve the existing `save.db` (same file /
/// inode) and return the original error rather than deleting and replacing it.
#[test]
fn issue_605_locked_sqlite_db_is_not_replaced_on_rebuild() {
    let (r, save) = new_save("db-locked", &[]);
    ok(&r, &["db", "rebuild"]);
    let db_file = save.join("save.db");

    let lock_conn = rusqlite::Connection::open(&db_file).unwrap();
    lock_conn
        .execute_batch("PRAGMA journal_mode = DELETE;\nBEGIN EXCLUSIVE;")
        .unwrap();

    #[cfg(unix)]
    let ino_before = {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(&db_file).unwrap().ino()
    };

    let err = talkdnd::savedb::rebuild_shadow_index(&save)
        .expect_err("rebuild must fail while another connection holds BEGIN EXCLUSIVE");
    let msg = format!("{err:#}");
    assert!(
        msg.to_ascii_lowercase().contains("locked") || msg.to_ascii_lowercase().contains("busy"),
        "expected SQLite lock/busy error, got: {msg}"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let ino_after = fs::metadata(&db_file).unwrap().ino();
        assert_eq!(
            ino_after, ino_before,
            "locked save.db must not be unlinked and recreated"
        );
    }

    lock_conn.execute_batch("ROLLBACK;").unwrap();
    drop(lock_conn);

    // After releasing the lock, the original database is still valid and rebuildable.
    let verify = talkdnd::savedb::verify(&save).unwrap();
    assert!(verify.ok, "{verify:?}");
    let _ = fs::remove_dir_all(&r);
}

/// PR #606 review item #4:
/// Corrupting an internal data page (`docs` root page) while leaving the SQLite
/// header intact causes transactional failure during `refresh_if_present`, and
/// the advised `talkdnd db rebuild` must recover safely via temp DB + verify.
#[test]
fn issue_605_corrupt_docs_root_page_recovers_via_db_rebuild() {
    let (r, save) = new_save("db-page-corrupt", &[]);
    ok(&r, &["time", "enable"]);
    ok(&r, &["log", "银松哨站发出信号"]);
    ok(&r, &["db", "rebuild"]);
    let db_file = save.join("save.db");

    // Locate `docs` root page and page size, then corrupt only that data page.
    let (page_size, root_page): (usize, usize) = {
        let conn = rusqlite::Connection::open(&db_file).unwrap();
        let ps: i64 = conn
            .query_row("PRAGMA page_size;", [], |row| row.get(0))
            .unwrap();
        let rp: i64 = conn
            .query_row(
                "SELECT rootpage FROM sqlite_master WHERE type = 'table' AND name = 'docs'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        (ps as usize, rp as usize)
    };
    assert!(
        root_page >= 2,
        "docs rootpage should be >= 2, got {root_page}"
    );
    let mut bytes = fs::read(&db_file).unwrap();
    let start = (root_page - 1) * page_size;
    let end = (start + page_size).min(bytes.len());
    for b in &mut bytes[start..end] {
        *b = 0xFF;
    }
    fs::write(&db_file, &bytes).unwrap();

    // Primary command succeeds and audits, while shadow refresh fails and points to `db rebuild`.
    let (good, stdout, stderr) = run_cli(&r, &["time", "advance", "--days", "1"]);
    assert!(!good, "expected refresh failure on corrupt docs page");
    let combined = format!("{stdout}{stderr}");
    assert!(
        combined.contains("已生效") && combined.contains("db rebuild"),
        "{combined}"
    );
    let check_out = ok(&r, &["check"]);
    assert!(check_out.contains("integrity: OK"), "{check_out}");

    // `db rebuild` recovers cleanly from the data-page corruption.
    ok(&r, &["db", "rebuild"]);
    let verify_out = ok(&r, &["db", "verify", "--json"]);
    let verify_json: serde_json::Value = serde_json::from_str(&verify_out).unwrap();
    assert_eq!(verify_json["ok"], true, "{verify_out}");

    let search_out = ok(&r, &["db", "search", "银松哨站", "--json"]);
    assert!(search_out.contains("银松哨站"), "{search_out}");

    // Integrity remains OK and time/log only advanced once.
    let check_after = ok(&r, &["check"]);
    assert!(check_after.contains("integrity: OK"), "{check_after}");
    let show = ok(&r, &["time", "show"]);
    assert!(show.contains("已过天数：1"), "{show}");
    let log = fs::read_to_string(latest_session_log(&save)).unwrap();
    let advance_lines = log.lines().filter(|l| l.contains("已过天数 0 → 1")).count();
    assert_eq!(advance_lines, 1, "{log}");

    let _ = fs::remove_dir_all(&r);
}

/// PR #606 review item #5:
/// Sequenced checkpoints must sort by `seq` even when the local wall clock
/// moves backward (e.g. timezone switch or NTP step-back), and legacy
/// unsequenced checkpoints must sort before sequenced ones.
#[test]
fn issue_605_checkpoint_seq_order_survives_clock_rollback() {
    let (r, save) = new_save("cp-clock-rollback", &[]);

    // Plant 1 legacy unsequenced checkpoint + 10 sequenced checkpoints with
    // far-future timestamps (2035) so a newly created snapshot has an earlier
    // wall-clock timestamp than all 10 existing sequenced checkpoints.
    let legacy_dir = talkdnd::checkpoint::checkpoint_dir(&save, "20250101-000000-legacy");
    fs::create_dir_all(&legacy_dir).unwrap();
    fs::write(
        legacy_dir.join("manifest.yaml"),
        "version: 1\nid: 20250101-000000-legacy\ncreated: \"2025-01-01 00:00\"\nreason: legacy\nschema: 10\nlog_file: x.md\nlog_lines: 1\nfiles: {}\n",
    )
    .unwrap();

    for seq in 1..=10u64 {
        let id = format!("20351220-2300{:02}-future-{seq:02}", seq);
        let dir = talkdnd::checkpoint::checkpoint_dir(&save, &id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("manifest.yaml"),
            format!(
                "version: 1\nid: {id}\ncreated: \"2035-12-20 23:00\"\nreason: future-{seq:02}\nschema: 10\nlog_file: x.md\nlog_lines: 1\nfiles: {{}}\nseq: {seq}\n"
            ),
        )
        .unwrap();
    }

    // Snapshot now (current local clock < 2035): gets seq = 11 and must NOT be pruned.
    let snap_out = ok(
        &r,
        &["checkpoint", "snapshot", "--reason", "newest", "--json"],
    );
    let snap_json: serde_json::Value = serde_json::from_str(&snap_out).unwrap();
    let newest_id = snap_json["id"].as_str().unwrap().to_string();
    assert_eq!(snap_json["seq"], 11, "{snap_out}");

    let entries = talkdnd::checkpoint::entries(&save);
    assert_eq!(entries.len(), 10, "retention must keep newest 10");
    assert_eq!(
        entries.first().unwrap().id,
        "20351220-230002-future-02",
        "legacy and seq=1 must be pruned first"
    );
    assert_eq!(
        entries.last().unwrap().id,
        newest_id,
        "newly created seq=11 snapshot must be last despite earlier wall-clock timestamp"
    );
    assert_eq!(
        talkdnd::checkpoint::latest(&save).unwrap().id,
        newest_id,
        "latest() must return seq=11 snapshot"
    );
    assert_eq!(
        talkdnd::checkpoint::latest_usable(&save).unwrap().id,
        newest_id,
        "latest_usable() must return seq=11 snapshot"
    );

    let _ = fs::remove_dir_all(&r);
}

/// PR #606 round-2 review item #1:
/// Legacy multi-line `原创登记 O-` continuation lines starting with `# ` or
/// `- [` inside `「...」` must still route to `dm_only`, never leak into default
/// `db search` or adjacent public snippets, and remain searchable via
/// `--include-dm`.
#[test]
fn issue_605_legacy_multiline_original_heading_and_bullet_continuations_hidden() {
    let (r, save) = new_save("orig-multiline-prefix", &[]);
    ok(&r, &["db", "rebuild"]);

    let log_path = latest_session_log(&save);
    let mut text = fs::read_to_string(&log_path).unwrap();
    text.push_str("- [12:29] 北门巡逻开始\n");
    text.push_str("- [12:30] 原创登记 O-001：NPC「Masked\n");
    text.push_str("# NightWarden」（common，未分章）\n");
    text.push_str("- [12:31] PublicSquare\n");
    text.push_str("- [12:32] 原创登记 O-002：NPC「Veiled\n");
    text.push_str("- [别名] DuskWatcher」（common，未分章）\n");
    text.push_str("- [12:33] HarborMarket\n");
    fs::write(&log_path, text).unwrap();

    // Default player-safe search must not return any continuation tokens.
    for query in ["NightWarden", "Masked", "DuskWatcher", "Veiled"] {
        let out = ok(&r, &["db", "search", query, "--json"]);
        let hits: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            hits.as_array().unwrap().len(),
            0,
            "default search for `{query}` leaked continuation line: {out}"
        );
    }

    // Adjacent public lines remain searchable and must not quote DM continuations.
    for (pub_term, leaked) in [
        ("PublicSquare", "NightWarden"),
        ("HarborMarket", "DuskWatcher"),
    ] {
        let out = ok(&r, &["db", "search", pub_term, "--json"]);
        assert!(out.contains(pub_term), "{out}");
        assert!(
            !out.contains(leaked),
            "public snippet for `{pub_term}` leaked `{leaked}`: {out}"
        );
    }

    // `--include-dm` still finds both hidden multi-line entries.
    for query in ["NightWarden", "DuskWatcher"] {
        let dm_out = ok(&r, &["db", "search", query, "--include-dm", "--json"]);
        let dm_hits: serde_json::Value = serde_json::from_str(&dm_out).unwrap();
        assert!(
            !dm_hits.as_array().unwrap().is_empty(),
            "--include-dm should find `{query}`: {dm_out}"
        );
    }

    let _ = fs::remove_dir_all(&r);
}

/// PR #606 round-3 review item #1:
/// Legacy original entries whose name itself contains a closing quote `」` and
/// a newline (e.g. `守望者」\nShadowKeeper`) must not end private routing early,
/// both when present in `original.yaml` and when the ledger entry is missing,
/// and stale v6 indexes must auto-refresh to v7 without source edits.
#[test]
fn issue_605_legacy_original_name_with_closing_quote_hidden_and_v6_refreshes() {
    let (r, save) = new_save("orig-quote-newline", &["--scope", "2", "--ratio", "25"]);
    ok(&r, &["db", "rebuild"]);

    // Seed original.yaml matching legacy 1.26.1 output for `守望者」\nShadowKeeper`.
    fs::write(
        save.join("original.yaml"),
        "version: 2\nentries:\n  - id: O-002\n    type: npc\n    name: |-\n      守望者」\n      ShadowKeeper\n    rarity: common\n    chapter: 未分章\n    hidden: Secret\n    logged: \"2030-06-01 16:18\"\n",
    )
    .unwrap();

    let log_path = latest_session_log(&save);
    let mut text = fs::read_to_string(&log_path).unwrap();
    text.push_str("- [16:18] 原创登记 O-002：NPC「守望者」\n");
    text.push_str("ShadowKeeper」（common，未分章）\n");
    text.push_str("- [16:18] PublicSquare\n");
    // Also test a legacy entry missing from original.yaml using the tail fallback.
    text.push_str("- [16:19] 原创登记 O-099：NPC「幽影」\n");
    text.push_str("GhostLedgerMissing」（rare，未分章）\n");
    text.push_str("- [16:19] LanternPlaza\n");
    fs::write(&log_path, text).unwrap();

    // Build index, then simulate a stale v6 save.db where ShadowKeeper was
    // previously misindexed as `public` under an older fingerprint without
    // modifying any source files.
    ok(&r, &["db", "rebuild"]);
    {
        let conn = rusqlite::Connection::open(save.join("save.db")).unwrap();
        conn.execute(
            "UPDATE meta SET value = 'stale-v6-fingerprint' WHERE key = 'source_fingerprint'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO docs(source_kind, source_id, visibility, title, body) VALUES ('session', 'Sessions/stale.md', 'public', 'stale', 'ShadowKeeper')",
            [],
        )
        .unwrap();
    }

    // Without touching any source files, default `db search` must auto-refresh
    // from the stale v6 fingerprint to v7 and return 0 public hits.
    for query in ["ShadowKeeper", "GhostLedgerMissing"] {
        let out = ok(&r, &["db", "search", query, "--json"]);
        let hits: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            hits.as_array().unwrap().len(),
            0,
            "default search for `{query}` leaked multi-line original with `」`: {out}"
        );
    }

    // Adjacent public lines remain searchable and must not leak hidden names.
    for (pub_term, leaked) in [
        ("PublicSquare", "ShadowKeeper"),
        ("LanternPlaza", "GhostLedgerMissing"),
    ] {
        let out = ok(&r, &["db", "search", pub_term, "--json"]);
        assert!(out.contains(pub_term), "{out}");
        assert!(
            !out.contains(leaked),
            "public snippet for `{pub_term}` leaked `{leaked}`: {out}"
        );
    }

    // `--include-dm` finds both entries and marks them `dm_only`.
    for query in ["ShadowKeeper", "GhostLedgerMissing"] {
        let dm_out = ok(&r, &["db", "search", query, "--include-dm", "--json"]);
        let dm_hits: serde_json::Value = serde_json::from_str(&dm_out).unwrap();
        let arr = dm_hits.as_array().unwrap();
        assert!(
            !arr.is_empty(),
            "--include-dm should find `{query}`: {dm_out}"
        );
        assert!(
            arr.iter().all(|h| h["visibility"] == "dm_only"),
            "all hits for `{query}` must be dm_only: {dm_out}"
        );
    }

    let _ = fs::remove_dir_all(&r);
}
