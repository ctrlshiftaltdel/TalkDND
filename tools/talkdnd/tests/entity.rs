//! Entity ledger (P04, TASK-0062; LetsPlay/docs/campaign-continuity.md §4.3/§5.3).
//!
//! Covers the acceptance addendum: name/alias conflicts, case/ambiguity,
//! rename/retire semantics, dm_only player filtering, idempotency, and
//! `talkdnd check` reporting hand edits to entities.yaml (P00b integrity).

use std::fs;
use std::path::{Path, PathBuf};
use talkdnd::audit;
use talkdnd::entity::{self};
use talkdnd::graph;

/// A minimal save with two session logs (current = session-01).
fn fixture(tag: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("talkdnd-ent-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let save = root.join("Saves/2030-01-02-01");
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::write(root.join("AGENTS.md"), "x\n").unwrap();
    fs::write(
        save.join("Sessions/2030-01-02-session-00-setup.md"),
        "# 会话\n",
    )
    .unwrap();
    fs::write(save.join("Sessions/2030-01-02-session-01.md"), "# 会话\n").unwrap();
    (root, save)
}

fn add(save: &Path, kind: &str, name: &str, aliases: &[&str]) -> String {
    let alias: Vec<String> = aliases.iter().map(|s| s.to_string()).collect();
    let line = entity::add(save, kind, name, &alias, None, false).unwrap();
    line.split_whitespace().next().unwrap().to_string()
}

fn ledger(save: &Path) -> talkdnd::entity::Ledger {
    entity::load(save).unwrap()
}

fn log(save: &Path) -> String {
    fs::read_to_string(save.join("Sessions/2030-01-02-session-01.md")).unwrap()
}

#[test]
fn add_list_show_and_resolution_round_trip() {
    let (_root, save) = fixture("roundtrip");
    let id = add(&save, "npc", "Mira", &["Bentwood"]);
    assert_eq!(id, "E-001");
    assert_eq!(
        ledger(&save).entities[0].first_seen,
        "2030-01-02-session-01.md"
    );

    let listed = entity::list(&save, None, false).unwrap().join("\n");
    assert!(
        listed.contains("E-001  npc  Mira（别名：Bentwood）"),
        "{listed}"
    );
    let by_type = entity::list(&save, Some("npc"), false).unwrap();
    assert_eq!(by_type.len(), 1);
    assert!(entity::list(&save, Some("quest"), false).unwrap()[0].contains("没有符合条件的实体"));

    // show by id, loose id, name, alias and case-insensitive all resolve.
    for key in ["E-001", "e1", "Mira", "BENTWOOD", "mira"] {
        let shown = entity::show(&save, key).unwrap().join("\n");
        assert!(shown.contains("E-001  npc  Mira"), "{key}: {shown}");
        assert!(
            shown.contains("- 首见：2030-01-02-session-01.md"),
            "{key}: {shown}"
        );
        assert!(shown.contains("- 状态：active"), "{key}: {shown}");
        assert!(shown.contains("- 生效关系：0 条"), "{key}: {shown}");
    }
    assert!(entity::show(&save, "nobody").is_err());
    // A newer schema version is refused.
    fs::write(save.join("entities.yaml"), "version: 2\nentities: []\n").unwrap();
    let err = entity::load(&save).unwrap_err().to_string();
    assert!(err.contains("entities.yaml") && err.contains("2"), "{err}");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn name_and_alias_conflicts_are_refused_and_never_merged() {
    let (_root, save) = fixture("conflicts");
    add(&save, "npc", "Mira", &["Bentwood"]);
    add(&save, "faction", "贤者商会", &[]);

    // Same primary name, different type: refused with the conflicting entity.
    let err = entity::add(&save, "location", "Mira", &[], None, false)
        .unwrap_err()
        .to_string();
    assert!(err.contains("冲突") && err.contains("E-001"), "{err}");

    // New entity whose alias collides with another entity's name or alias.
    for name in ["贤者商会", "Bentwood"] {
        let err = entity::add(&save, "item", name, &[], None, false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("冲突"), "{name}: {err}");
    }
    let mira = vec!["Mira".to_string()];
    let err = entity::add(&save, "npc", "Tess", &mira, None, false)
        .unwrap_err()
        .to_string();
    assert!(err.contains("冲突") && err.contains("E-001"), "{err}");
    let mira_ci = vec!["mira ".to_string()];
    assert!(entity::add(&save, "npc", "Tess", &mira_ci, None, false).is_err());

    // Re-adding the same kind+name is refused too: no silent idempotency,
    // and the ledger is unchanged.
    let again = entity::add(&save, "npc", "MIRA", &[], None, false)
        .unwrap_err()
        .to_string();
    assert!(again.contains("冲突") && again.contains("E-001"), "{again}");
    assert_eq!(ledger(&save).entities.len(), 2);
    // Nothing was auto-merged: the alias set is unchanged.
    assert_eq!(ledger(&save).entities[0].aliases, ["Bentwood"]);
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn ambiguous_keys_are_refused_with_candidates() {
    let (_root, save) = fixture("ambiguous");
    add(&save, "npc", "Mira", &[]);
    // Hand-edited duplicate names are refused on resolution (check 兜底).
    let mut l = ledger(&save);
    let mut twin = l.entities[0].clone();
    twin.id = "E-002".into();
    l.entities.push(twin);
    fs::write(
        save.join("entities.yaml"),
        serde_norway::to_string(&l).unwrap(),
    )
    .unwrap();
    let err = entity::show(&save, "Mira").unwrap_err().to_string();
    assert!(
        err.contains("歧义") && err.contains("E-001") && err.contains("E-002"),
        "{err}"
    );
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn rename_keeps_alias_history_and_is_idempotent() {
    let (_root, save) = fixture("rename");
    let id = add(&save, "npc", "Mira", &[]);
    add(&save, "faction", "商会", &[]);

    let out = entity::rename(&save, "mira", "Mira Bentwood").unwrap();
    assert!(out.contains("Mira → Mira Bentwood"), "{out}");
    let e = &ledger(&save).entities[0];
    assert_eq!(e.name, "Mira Bentwood");
    assert_eq!(e.aliases, ["Mira"]);
    assert!(log(&save).contains("实体 E-001 改名：Mira → Mira Bentwood"));

    // Repeating the same rename is a no-op: no duplicate alias, no log line.
    entity::rename(&save, &id, "Mira Bentwood").unwrap();
    let e = &ledger(&save).entities[0];
    assert_eq!(e.aliases, ["Mira"]);
    let log_text = log(&save);
    assert_eq!(log_text.matches("改名").count(), 1, "{log_text}");

    // Renaming to one of its own aliases promotes it back (round trip).
    entity::rename(&save, &id, "Mira").unwrap();
    let e = &ledger(&save).entities[0];
    assert_eq!(e.name, "Mira");
    assert_eq!(e.aliases, ["Mira Bentwood"]);

    // Clashes with other entities are refused, nothing auto-merged.
    let err = entity::rename(&save, &id, "商会").unwrap_err().to_string();
    assert!(err.contains("冲突") && err.contains("E-002"), "{err}");
    assert_eq!(ledger(&save).entities[0].name, "Mira");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn retire_keeps_the_record_and_filters_the_default_list() {
    let (_root, save) = fixture("retire");
    let id = add(&save, "npc", "Mira", &[]);
    add(&save, "npc", "Tess", &[]);

    let out = entity::retire(&save, &id).unwrap();
    assert!(out.contains("已退役"), "{out}");
    let e = &ledger(&save).entities[0];
    assert_eq!(e.status, "retired");
    assert!(log(&save).contains("退役"));

    // Default list hides retired entities; --all marks them; show still works.
    let listed = entity::list(&save, None, false).unwrap().join("\n");
    assert!(
        listed.contains("Tess") && !listed.contains("E-001"),
        "{listed}"
    );
    let all = entity::list(&save, None, true).unwrap().join("\n");
    assert!(all.contains("E-001") && all.contains("[retired]"), "{all}");
    let shown = entity::show(&save, "Mira").unwrap().join("\n");
    assert!(shown.contains("- 状态：retired"), "{shown}");

    // Retiring again is a no-op.
    let again = entity::retire(&save, "E-001").unwrap();
    assert!(again.contains("未改动"), "{again}");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn dm_only_entities_stay_out_of_the_player_view() {
    let (_root, save) = fixture("dmonly");
    add(&save, "npc", "Mira", &[]);
    let alias: Vec<String> = vec![];
    entity::add(&save, "quest", "寻找盟友", &alias, None, true).unwrap();

    let listed = entity::list(&save, None, false).unwrap().join("\n");
    assert!(
        listed.contains("Mira") && !listed.contains("寻找盟友"),
        "{listed}"
    );
    assert!(!listed.contains("E-002"), "{listed}");
    let all = entity::list(&save, None, true).unwrap().join("\n");
    assert!(
        all.contains("寻找盟友") && all.contains("[DM-only]"),
        "{all}"
    );
    let quests = entity::list(&save, Some("quest"), false)
        .unwrap()
        .join("\n");
    assert!(quests.contains("没有符合条件的实体"), "{quests}");

    // show and rename by key still resolve, but show refuses (player view).
    assert!(entity::show(&save, "寻找盟友").is_err());
    assert!(entity::rename(&save, "E-002", "新的任务名").is_ok());
    let _ = fs::remove_dir_all(&_root);
}

/// Hand-written ledger with public and hidden rows for the visibility tests
/// below: E-003/E-004 are `dm_only`, E-003 also hides an alias that collides
/// with the public name `Mira`, and E-001/E-005 share the public alias `顾问`.
fn fixture_with_hidden(tag: &str) -> (PathBuf, PathBuf) {
    let (root, save) = fixture(tag);
    fs::write(
        save.join("entities.yaml"),
        "version: 1
entities:
  - id: E-001
    type: npc
    name: Mira
    aliases: [顾问]
    first_seen: 2030-01-02-session-01.md
  - id: E-002
    type: faction
    name: 贤者商会
  - id: E-003
    type: npc
    name: 密探
    aliases: [暗影, Mira]
    dm_only: true
  - id: E-004
    type: faction
    name: 暗潮
    dm_only: true
  - id: E-005
    type: npc
    name: 学徒
    aliases: [顾问]
",
    )
    .unwrap();
    // Current session is session-01. R-001/R-005/R-007 are public and in
    // force; R-002/R-003 hide an endpoint, R-004 is a dm_only row, and R-006
    // ended in the current session. R-005 points at E-099, which is not in
    // the ledger (older save / hand edit), so the `（?）` fallback applies.
    fs::write(
        save.join("relations.yaml"),
        "version: 1
relations:
  - id: R-001
    type: ally
    from: E-001
    to: E-002
    since_session: 2030-01-02-session-00-setup.md
  - id: R-002
    type: knows
    from: E-001
    to: E-003
    since_session: 2030-01-02-session-00-setup.md
  - id: R-003
    type: enemy
    from: E-002
    to: E-004
    since_session: 2030-01-02-session-00-setup.md
  - id: R-004
    type: seeks
    from: E-001
    to: E-002
    since_session: 2030-01-02-session-00-setup.md
    dm_only: true
  - id: R-005
    type: holds
    from: E-001
    to: E-099
    since_session: 2030-01-02-session-00-setup.md
  - id: R-006
    type: ally
    from: E-002
    to: E-001
    since_session: 2030-01-02-session-00-setup.md
    until_session: 2030-01-02-session-01.md
  - id: R-007
    type: member
    from: E-005
    to: E-002
    since_session: 2030-01-02-session-01.md
",
    )
    .unwrap();
    (root, save)
}

/// Read the number that follows `marker` on its line (`- 生效关系：2 条`,
/// `当前生效关系（2 条）：`).
fn count_after(text: &str, marker: &str) -> usize {
    let line = text
        .lines()
        .find(|l| l.contains(marker))
        .unwrap_or_else(|| panic!("`{marker}` missing from {text}"));
    line.chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap()
}

/// `entity show` counts exactly what the default `relation context` counts for
/// the same entity: public rows in force at the current session, with both
/// endpoints public, plus the existing fallback for endpoints missing from the
/// ledger. Hidden rows, ended rows and rows with a hidden endpoint add nothing.
#[test]
fn show_relation_count_matches_the_default_relation_context() {
    let (_root, save) = fixture_with_hidden("show-count");
    // Mira: R-001 and R-005 (missing endpoint keeps the fallback); R-002 has a
    // hidden endpoint, R-004 is dm_only, R-006 already ended (a third row).
    // 贤者商会: R-001 and R-007; R-003 hides its other endpoint and R-006 ended.
    // 学徒: only R-007.
    for (key, expected) in [("Mira", 2), ("贤者商会", 2), ("学徒", 1)] {
        let shown = entity::show(&save, key).unwrap().join("\n");
        let ctx = graph::context(&save, key).unwrap().join("\n");
        assert_eq!(
            count_after(&shown, "- 生效关系："),
            expected,
            "{key}: {shown}"
        );
        assert_eq!(
            count_after(&shown, "- 生效关系："),
            count_after(&ctx, "当前生效关系（"),
            "{key} detail and context disagree: {shown} / {ctx}"
        );
        for leaked in [
            "R-002", "R-003", "R-004", "R-006", "E-003", "E-004", "E-099",
        ] {
            assert!(!shown.contains(leaked), "{leaked} leaked into {shown}");
        }
        for hidden in ["密探", "暗影", "暗潮"] {
            assert!(!shown.contains(hidden), "{hidden} leaked into {shown}");
        }
    }

    // The ordinary detail fields are unchanged.
    let mira = entity::show(&save, "Mira").unwrap().join("\n");
    assert!(mira.contains("E-001  npc  Mira"), "{mira}");
    assert!(mira.contains("- 首见：2030-01-02-session-01.md"), "{mira}");
    assert!(mira.contains("- 状态：active"), "{mira}");
    let _ = fs::remove_dir_all(&_root);
}

/// The detail view resolves only among public candidates: a `dm_only` row is
/// reported exactly like an unknown key (only the caller's key is echoed), it
/// never appears in an ambiguity list and it cannot block a unique public
/// match. Public ambiguity keeps working, and the explicit DM / write paths
/// are untouched.
#[test]
fn show_resolves_only_public_candidates_and_keeps_dm_views() {
    let (_root, save) = fixture_with_hidden("show-resolve");

    // The hidden alias `Mira` cannot block the public entity of that name.
    let mira = entity::show(&save, "Mira").unwrap().join("\n");
    assert!(mira.contains("E-001  npc  Mira"), "{mira}");

    // Ambiguity between public candidates is still refused with both listed,
    // and the hidden rows sharing that alias stay unmentioned.
    let err = entity::show(&save, "顾问").unwrap_err().to_string();
    assert!(err.contains("有歧义"), "{err}");
    assert!(
        err.contains("E-001（Mira）") && err.contains("E-005（学徒）"),
        "{err}"
    );
    for leak in ["E-003", "E-004", "密探", "暗影", "暗潮"] {
        assert!(!err.contains(leak), "{leak} leaked into {err}");
    }

    // A hidden key is unknown, not "DM-only": no hidden id, name or alias is
    // added beyond the key the caller typed.
    for (key, leaks) in [
        ("密探", ["E-003", "暗影"]),
        ("暗影", ["E-003", "密探"]),
        ("E-003", ["密探", "暗影"]),
        ("E-004", ["暗潮", "E-003"]),
        ("暗潮", ["E-004", "密探"]),
    ] {
        let err = entity::show(&save, key).unwrap_err().to_string();
        assert!(
            err.contains("没有实体") && err.contains(key),
            "{key}: {err}"
        );
        for leak in leaks {
            assert!(!err.contains(leak), "{leak} leaked into {err}");
        }
    }

    // The explicit DM view and the write paths keep their behavior.
    let all = entity::list(&save, None, true).unwrap().join("\n");
    assert!(all.contains("密探") && all.contains("[DM-only]"), "{all}");
    let dm_rows = graph::list(&save, None, None, true).unwrap().join("\n");
    for id in ["R-002", "R-003", "R-004", "R-006"] {
        assert!(dm_rows.contains(id), "{id} missing from {dm_rows}");
    }
    assert_eq!(graph::list(&save, None, None, false).unwrap().len(), 3);
    assert!(entity::rename(&save, "E-003", "新的密探").is_ok());
    assert_eq!(
        ledger(&save)
            .entities
            .iter()
            .find(|e| e.id == "E-003")
            .unwrap()
            .name,
        "新的密探"
    );
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn check_reports_hand_edits_to_entities_yaml() {
    let (_root, save) = fixture("check");
    add(&save, "npc", "Mira", &[]);
    let report = audit::audit(&save).unwrap();
    assert!(
        report.clean(),
        "{:?}\n{:?}",
        report.changes,
        report.unexplained
    );

    // Hand edit behind the tool's back.
    let p = save.join("entities.yaml");
    let text = fs::read_to_string(&p).unwrap();
    fs::write(&p, text.replace("Mira", "Mirabel")).unwrap();
    let report = audit::audit(&save).unwrap();
    assert!(
        report.changes.iter().any(|c| c.path() == "entities.yaml"),
        "{:?}",
        report.changes
    );
    let _ = fs::remove_dir_all(&_root);
}
