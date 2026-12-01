//! Relations between entities (P04, TASK-0062; LetsPlay/docs/campaign-continuity.md §4.4/§5.3).
//!
//! Covers the acceptance addendum: relation add/end/query, historical --at
//! filtering, ended relations staying out of later sessions, the correction
//! audit trail, dm_only filtering and add/end idempotency.

use std::fs;
use std::path::{Path, PathBuf};
use talkdnd::entity::{self};
use talkdnd::graph::{self};

/// A minimal save with two session logs (current = session-01).
fn fixture(tag: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("talkdnd-rel-{tag}-{}", std::process::id()));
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

/// Two entities: E-001（Mira）and E-002（贤者商会）.
fn two_entities(save: &Path) {
    entity::add(save, "npc", "Mira", &[], None, false).unwrap();
    entity::add(save, "faction", "贤者商会", &[], None, false).unwrap();
}

fn relations(save: &Path) -> Vec<talkdnd::graph::Relation> {
    graph::load(save).unwrap().relations
}

fn log(save: &Path) -> String {
    fs::read_to_string(save.join("Sessions/2030-01-02-session-01.md")).unwrap()
}

fn add(
    save: &Path,
    kind: &str,
    from: &str,
    to: &str,
    since: Option<&str>,
    dm_only: bool,
) -> anyhow::Result<String> {
    graph::add(save, kind, from, to, since, Some("manual"), None, dm_only)
}

#[test]
fn add_list_show_and_idempotent_readd() {
    let (_root, save) = fixture("add");
    two_entities(&save);
    let out = add(&save, "ally", "mira", "贤者商会", None, false).unwrap();
    assert!(out.starts_with("R-001"), "{out}");
    assert!(out.contains("E-001（Mira） → E-002（贤者商会）"), "{out}");
    assert!(out.contains("自 2030-01-02-session-01.md"), "{out}");
    assert!(out.contains("来源 manual"), "{out}");

    // Loose ids and names resolve; from/to are stored as ids.
    let r = &relations(&save)[0];
    assert_eq!((r.from.as_str(), r.to.as_str()), ("E-001", "E-002"));

    // Same (type, from, to) while open: idempotent, no second row.
    let again = add(&save, "ally", "E-001", "E-002", None, false).unwrap();
    assert!(
        again.contains("已存在") && again.contains("R-001"),
        "{again}"
    );
    assert_eq!(relations(&save).len(), 1);

    // A different type is a new row.
    let out = add(&save, "knows", "E-001", "E-002", None, false).unwrap();
    assert!(out.starts_with("R-002"), "{out}");

    let listed = graph::list(&save, None, None, false).unwrap();
    assert_eq!(listed.len(), 2, "{listed:?}");
    let by_entity = graph::list(&save, Some("Mira"), None, false).unwrap();
    assert_eq!(by_entity.len(), 2, "{by_entity:?}");
    let shown = graph::show(&save, "r1").unwrap().join("\n");
    assert!(shown.contains("- 自：2030-01-02-session-01.md"), "{shown}");
    assert!(shown.contains("- 至：（仍生效）"), "{shown}");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn historical_at_filtering_and_ended_relations() {
    let (_root, save) = fixture("history");
    two_entities(&save);
    // Opened in session-00, still open: visible now (session-01) and at S00.
    add(
        &save,
        "ally",
        "E-001",
        "E-002",
        Some("2030-01-02-session-00"),
        false,
    )
    .unwrap();
    assert_eq!(graph::list(&save, None, None, false).unwrap().len(), 1);
    assert_eq!(
        graph::list(&save, None, Some("2030-01-02-session-00-setup.md"), false)
            .unwrap()
            .len(),
        1
    );
    // Not yet in force before any logged session.
    let before = graph::list(&save, None, Some("2030-01-01-session-00.md"), false).unwrap();
    assert!(before[0].contains("没有符合条件"), "{before:?}");
    // A relation scheduled for a later session is invisible now.
    add(
        &save,
        "enemy",
        "E-002",
        "E-001",
        Some("2030-01-02-session-02"),
        false,
    )
    .unwrap();
    let now = graph::list(&save, None, None, false).unwrap().join("\n");
    assert!(now.contains("ally") && !now.contains("enemy"), "{now}");
    let future = graph::list(&save, None, Some("2030-01-02-session-02.md"), false).unwrap();
    // Both the still-open ally and the scheduled enemy are in force there.
    assert_eq!(future.len(), 2, "{future:?}");
    assert!(future.iter().any(|l| l.contains("enemy")));

    // End the ally relation at session-01: gone from now on, but --at S00
    // still shows it and --all marks it ended. Loose input resolves to the
    // real log name (2030-01-02-session-01.md).
    let out = graph::end(&save, "R-001", Some("2030-01-02-session-01"), None).unwrap();
    assert!(out.contains("已结束 2030-01-02-session-01.md"), "{out}");
    assert!(graph::list(&save, None, None, false).unwrap()[0].contains("没有符合条件"));
    let at00 = graph::list(&save, None, Some("2030-01-02-session-00-setup.md"), false).unwrap();
    assert_eq!(at00.len(), 1, "{at00:?}");
    let all = graph::list(&save, None, None, true).unwrap().join("\n");
    assert!(all.contains("[已结束 2030-01-02-session-01.md]"), "{all}");
    assert!(all.contains("enemy"), "{all}");
    // Ending again is a no-op.
    let again = graph::end(&save, "R-001", None, None).unwrap();
    assert!(again.contains("未改动"), "{again}");
    assert_eq!(
        relations(&save)[0].until_session,
        "2030-01-02-session-01.md"
    );
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn corrections_keep_the_audit_trail() {
    let (_root, save) = fixture("corrections");
    two_entities(&save);
    add(&save, "enemy", "E-001", "E-002", None, false).unwrap();
    let out = graph::end(
        &save,
        "R-001",
        None,
        Some("登记错误：应为 ally，另建新关系"),
    )
    .unwrap();
    assert!(out.contains("已结束"), "{out}");

    // The row survives with its end marker and note; nothing was deleted.
    let r = &relations(&save)[0];
    assert_eq!(r.id, "R-001");
    assert_eq!(r.kind, "enemy");
    assert!(!r.until_session.is_empty());
    assert!(
        r.note.contains("登记错误"),
        "{:?}\n{:?}",
        r.note,
        r.until_session
    );
    let text = log(&save);
    assert!(text.contains("关系 R-001 结束于"), "{text}");

    // The corrected relation is a new row with its own id.
    add(&save, "ally", "E-001", "E-002", None, false).unwrap();
    let all = relations(&save);
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].id, "R-002");
    assert_eq!(all[1].kind, "ally");
    assert!(all[1].until_session.is_empty());
    let shown = graph::show(&save, "R-001").unwrap().join("\n");
    assert!(shown.contains("登记错误"), "{shown}");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn dm_only_relations_stay_out_of_the_player_view() {
    let (_root, save) = fixture("dmonly");
    two_entities(&save);
    add(&save, "ally", "E-001", "E-002", None, false).unwrap();
    add(&save, "knows", "E-001", "E-002", None, true).unwrap();

    let now = graph::list(&save, None, None, false).unwrap().join("\n");
    assert!(now.contains("ally") && !now.contains("knows"), "{now}");
    let all = graph::list(&save, None, None, true).unwrap().join("\n");
    assert!(all.contains("knows") && all.contains("[DM-only]"), "{all}");
    assert!(graph::show(&save, "R-002").is_err());

    // context is the player view: the dm_only relation is hidden.
    let ctx = graph::context(&save, "mira").unwrap().join("\n");
    assert!(ctx.contains("E-001（Mira）"), "{ctx}");
    assert!(ctx.contains("当前生效关系（1 条）"), "{ctx}");
    assert!(ctx.contains("ally") && !ctx.contains("knows"), "{ctx}");

    // An entity that is itself dm_only is refused in list/context/show paths.
    entity::add(&save, "item", "密钥", &[], None, true).unwrap();
    assert!(graph::list(&save, Some("密钥"), None, false).is_err());
    assert!(graph::context(&save, "密钥").is_err());
    assert!(entity::show(&save, "密钥").is_err());
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn context_refuses_retired_entities_but_relations_stay_queryable() {
    let (_root, save) = fixture("retired");
    two_entities(&save);
    add(&save, "ally", "E-001", "E-002", None, false).unwrap();
    entity::retire(&save, "E-002").unwrap();
    let err = graph::context(&save, "E-002").unwrap_err().to_string();
    assert!(err.contains("已退役"), "{err}");
    // relation list on a retired entity still works (explicit query).
    let listed = graph::list(&save, Some("E-002"), None, false).unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
    // show of the retired entity still works.
    let shown = entity::show(&save, "E-002").unwrap().join("\n");
    assert!(shown.contains("retired"), "{shown}");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn invalid_input_is_refused() {
    let (_root, save) = fixture("invalid");
    two_entities(&save);
    assert!(add(&save, "rival", "E-001", "E-002", None, false).is_err());
    assert!(add(&save, "ally", "E-009", "E-002", None, false).is_err());
    assert!(add(&save, "ally", "E-001", "不存在的人", None, false).is_err());
    assert!(graph::end(&save, "R-099", None, None).is_err());
    assert!(graph::show(&save, "R-099").is_err());
    // end before since is refused.
    add(
        &save,
        "ally",
        "E-001",
        "E-002",
        Some("2030-01-02-session-01"),
        false,
    )
    .unwrap();
    let err = graph::end(&save, "R-001", Some("2030-01-02-session-00-setup.md"), None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("早于"), "{err}");
    // A newer schema version is refused.
    fs::write(save.join("relations.yaml"), "version: 2\nrelations: []\n").unwrap();
    let err = graph::load(&save).unwrap_err().to_string();
    assert!(err.contains("relations.yaml") && err.contains("2"), "{err}");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn end_and_add_write_session_log_lines() {
    let (_root, save) = fixture("logging");
    two_entities(&save);
    add(&save, "ally", "E-001", "E-002", None, false).unwrap();
    graph::end(&save, "R-001", None, Some("破裂")).unwrap();
    let text = log(&save);
    assert!(text.contains("关系 R-001 登记：ally"), "{text}");
    assert!(
        text.contains("关系 R-001 结束于 2030-01-02-session-01.md"),
        "{text}"
    );
    assert!(text.contains("破裂"), "{text}");
    let _ = fs::remove_dir_all(&_root);
}

/// The default player view shows a relation only when the row and both
/// endpoint entities are public. Hidden entities (name, alias, note) and the
/// hidden rows themselves never reach `list` / `show` / `context`, and the
/// context count only counts visible rows; `--all` keeps the DM view.
#[test]
fn hidden_endpoints_stay_out_of_the_player_view() {
    let (_root, save) = fixture("hidden-ends");
    two_entities(&save);
    entity::add(&save, "npc", "密探", &["暗影".to_string()], None, true).unwrap();
    entity::add(&save, "faction", "暗潮", &[], None, true).unwrap();

    // R-001 public → public; R-002 public → hidden; R-003 hidden → public;
    // R-004 dm_only row between two public entities.
    add(&save, "ally", "E-001", "E-002", None, false).unwrap();
    graph::add(
        &save,
        "knows",
        "E-001",
        "密探",
        None,
        Some("manual"),
        Some("暗桩"),
        false,
    )
    .unwrap();
    add(&save, "enemy", "E-002", "暗潮", None, false).unwrap();
    add(&save, "seeks", "E-001", "E-002", None, true).unwrap();

    let listed = graph::list(&save, None, None, false).unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
    let now = listed.join("\n");
    assert!(now.contains("R-001"), "{now}");
    for hidden in ["R-002", "R-003", "R-004", "密探", "暗影", "暗桩", "暗潮"] {
        assert!(!now.contains(hidden), "{hidden} leaked into {now}");
    }

    // Explicit entity filter and historical session filter use the same rule.
    assert_eq!(
        graph::list(&save, Some("Mira"), None, false).unwrap().len(),
        1
    );
    assert_eq!(
        graph::list(&save, Some("Mira"), Some("2030-01-02-session-01.md"), false)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        graph::list(&save, Some("贤者商会"), None, false)
            .unwrap()
            .len(),
        1
    );

    // The DM view keeps every row, including hidden endpoints and markers.
    let all = graph::list(&save, None, None, true).unwrap();
    assert_eq!(all.len(), 4, "{all:?}");
    let all = all.join("\n");
    for id in ["R-001", "R-002", "R-003", "R-004"] {
        assert!(all.contains(id), "{id} missing from {all}");
    }
    assert!(all.contains("密探") && all.contains("暗潮"), "{all}");
    assert!(all.contains("[DM-only]"), "{all}");

    // show refuses both the dm_only row and the rows with a hidden endpoint,
    // without naming the hidden entity, its alias or its note.
    assert!(graph::show(&save, "R-001").is_ok());
    for id in ["R-002", "R-003", "R-004"] {
        let err = graph::show(&save, id).unwrap_err().to_string();
        assert!(err.contains("不可见或不存在"), "{err}");
        for hidden in ["密探", "暗影", "暗桩", "暗潮"] {
            assert!(!err.contains(hidden), "{hidden} leaked into {err}");
        }
    }

    // context counts only the visible row, whichever side is hidden.
    let ctx = graph::context(&save, "Mira").unwrap().join("\n");
    assert!(ctx.contains("当前生效关系（1 条）"), "{ctx}");
    assert!(ctx.contains("R-001"), "{ctx}");
    for hidden in ["R-002", "R-004", "密探", "暗影", "暗桩"] {
        assert!(!ctx.contains(hidden), "{hidden} leaked into {ctx}");
    }
    let ctx = graph::context(&save, "贤者商会").unwrap().join("\n");
    assert!(ctx.contains("当前生效关系（1 条）"), "{ctx}");
    assert!(!ctx.contains("R-003") && !ctx.contains("暗潮"), "{ctx}");
    let _ = fs::remove_dir_all(&_root);
}

/// Older saves and hand-edited ledgers can point at an entity that is not in
/// the ledger. That is not a hidden entity: the existing `（?）` fallback and
/// the reference audit keep working, and no migration is performed.
#[test]
fn missing_endpoints_keep_the_existing_fallback() {
    let (_root, save) = fixture("missing-end");
    two_entities(&save);
    fs::write(
        save.join("relations.yaml"),
        "version: 1\nrelations:\n  - id: R-001\n    type: ally\n    from: E-001\n    to: E-099\n    since_session: 2030-01-02-session-01.md\n",
    )
    .unwrap();

    let listed = graph::list(&save, None, None, false).unwrap().join("\n");
    assert!(listed.contains("E-099（?）"), "{listed}");
    assert!(graph::show(&save, "R-001").is_ok());
    let ctx = graph::context(&save, "E-001").unwrap().join("\n");
    assert!(ctx.contains("当前生效关系（1 条）"), "{ctx}");

    let ledger = entity::load(&save).unwrap();
    let audit = graph::audit_references(&graph::load(&save).unwrap(), &ledger);
    assert!(audit.iter().any(|l| l.contains("E-099")), "{audit:?}");
    let _ = fs::remove_dir_all(&_root);
}

/// A hidden relation and an unknown id get the same refusal, and a `dm_only`
/// entity is not a resolution candidate in the default views: it is reported
/// as an unknown key, without echoing its id, name or aliases. The public row
/// and the explicit DM views keep working.
#[test]
fn hidden_rows_and_hidden_entities_share_refusals() {
    let (_root, save) = fixture("refusals");
    two_entities(&save);
    entity::add(&save, "npc", "密探", &["暗影".to_string()], None, true).unwrap();
    add(&save, "knows", "E-001", "密探", None, false).unwrap();
    add(&save, "ally", "E-001", "E-002", None, false).unwrap();

    let hidden = graph::show(&save, "R-001").unwrap_err().to_string();
    let missing = graph::show(&save, "R-999").unwrap_err().to_string();
    assert_eq!(
        hidden.replace("R-001", "R-XXX"),
        missing.replace("R-999", "R-XXX"),
        "hidden and unknown relations must not be distinguishable: {hidden} / {missing}"
    );
    for leak in ["E-003", "密探", "暗影"] {
        assert!(!hidden.contains(leak), "{leak} leaked into {hidden}");
        assert!(!missing.contains(leak), "{leak} leaked into {missing}");
    }

    // The dm_only entity is simply not a candidate: the caller's key is
    // reported as unknown, and no other hidden fact is echoed.
    let list_err = graph::list(&save, Some("暗影"), None, false)
        .unwrap_err()
        .to_string();
    let ctx_err = graph::context(&save, "密探").unwrap_err().to_string();
    assert!(
        list_err.contains("没有实体") && list_err.contains("暗影"),
        "{list_err}"
    );
    assert!(
        ctx_err.contains("没有实体") && ctx_err.contains("密探"),
        "{ctx_err}"
    );
    assert!(
        !list_err.contains("E-003") && !list_err.contains("密探"),
        "{list_err}"
    );
    assert!(
        !ctx_err.contains("E-003") && !ctx_err.contains("暗影"),
        "{ctx_err}"
    );

    // The public row and the explicit DM views are untouched.
    assert!(graph::show(&save, "R-002").is_ok());
    assert_eq!(graph::list(&save, None, None, false).unwrap().len(), 1);
    let all = graph::list(&save, None, None, true).unwrap().join("\n");
    assert!(all.contains("R-001") && all.contains("密探"), "{all}");
    let _ = fs::remove_dir_all(&_root);
}

/// The default `list --entity` and `context` resolve only among public
/// entities: a `dm_only` candidate never appears in a result or in an
/// ambiguity message and cannot block a unique public match, while ambiguity
/// among public candidates is still reported.
#[test]
fn hidden_entities_are_not_resolution_candidates() {
    let (_root, save) = fixture("resolve-public");
    // Hand-edited ledger: E-003/E-004 are dm_only and share a name/alias with
    // public entities, which `entity add` would refuse at write time.
    fs::write(
        save.join("entities.yaml"),
        "version: 1
entities:
  - id: E-001
    type: npc
    name: Mira
    aliases: [顾问]
  - id: E-002
    type: faction
    name: 贤者商会
  - id: E-003
    type: npc
    name: 密探
    aliases: [Mira]
    dm_only: true
  - id: E-004
    type: npc
    name: 影武者
    aliases: [暗影, 顾问]
    dm_only: true
  - id: E-005
    type: npc
    name: 顾问
",
    )
    .unwrap();
    add(&save, "ally", "E-001", "E-002", None, false).unwrap();
    add(&save, "knows", "E-001", "E-003", None, false).unwrap();

    // `Mira` hits the public name and a hidden alias: the public entity wins,
    // and only its visible relation is listed.
    let listed = graph::list(&save, Some("Mira"), None, false).unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
    let listed = listed.join("\n");
    assert!(listed.contains("R-001"), "{listed}");
    for leak in ["R-002", "E-003", "密探", "暗影"] {
        assert!(!listed.contains(leak), "{leak} leaked into {listed}");
    }
    let ctx = graph::context(&save, "Mira").unwrap().join("\n");
    assert!(ctx.contains("当前生效关系（1 条）"), "{ctx}");
    assert!(!ctx.contains("R-002") && !ctx.contains("密探"), "{ctx}");

    // A hidden id or alias is unknown to the default views. Only the key the
    // caller typed is echoed; no hidden id, name or alias is added.
    let err = graph::list(&save, Some("E-003"), None, false)
        .unwrap_err()
        .to_string();
    assert!(err.contains("没有实体") && err.contains("E-003"), "{err}");
    assert!(!err.contains("密探"), "{err}");
    for key in ["暗影", "不存在的名字"] {
        for err in [
            graph::list(&save, Some(key), None, false)
                .unwrap_err()
                .to_string(),
            graph::context(&save, key).unwrap_err().to_string(),
        ] {
            assert!(err.contains("没有实体") && err.contains(key), "{err}");
            for leak in ["E-003", "E-004", "密探", "影武者"] {
                assert!(!err.contains(leak), "{leak} leaked into {err}");
            }
        }
    }

    // Public ambiguity is preserved and lists only public candidates.
    let err = graph::list(&save, Some("顾问"), None, false)
        .unwrap_err()
        .to_string();
    assert!(err.contains("有歧义"), "{err}");
    assert!(
        err.contains("E-001（Mira）") && err.contains("E-005（顾问）"),
        "{err}"
    );
    for leak in ["E-003", "E-004", "密探", "影武者", "暗影"] {
        assert!(!err.contains(leak), "{leak} leaked into {err}");
    }
    let ctx_err = graph::context(&save, "顾问").unwrap_err().to_string();
    assert!(ctx_err.contains("有歧义"), "{ctx_err}");
    assert!(
        ctx_err.contains("E-001（Mira）") && ctx_err.contains("E-005（顾问）"),
        "{ctx_err}"
    );

    // The DM view still reaches the hidden row and its endpoint.
    let all = graph::list(&save, None, None, true).unwrap().join("\n");
    assert!(all.contains("R-002") && all.contains("密探"), "{all}");
    let _ = fs::remove_dir_all(&_root);
}
