use super::extract::sha256_hex;
use super::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_save(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "talkdnd-savedb-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("Sessions")).unwrap();
    dir
}

fn seed_sample_save(dir: &Path) {
    fs::write(
        dir.join("entities.yaml"),
        r#"version: 1
entities:
  - id: npc-elara
    type: npc
    name: Elara Moonwhisper
    aliases: [Silver Sage]
    status: active
    dm_only: false
    attitude: friendly
  - id: npc-shadow-broker
    type: npc
    name: Shadow Broker
    status: active
    dm_only: true
  - id: loc-old-mill
    type: location
    name: 幽影磨坊
    visibility: public
  - id: item-obsidian-key
    type: item
    name: 黑曜石钥匙
    hidden: true
"#,
    )
    .unwrap();

    fs::write(
        dir.join("memory.yaml"),
        r#"version: 1
entries:
  - id: M-001
    text: The party swore an oath to protect Willowbrook.
    source: player-confirmed
    added_at: "2030-01-02 10:00"
    tags: [oath]
  - id: M-002
    text: Secret cult infiltration inside the town council.
    source: manual
    added_at: "2030-01-02 10:05"
"#,
    )
    .unwrap();

    fs::write(
        dir.join("sandbox.yaml"),
        r#"version: 1
town:
  name: 橡木镇
  summary: 边境伐木小镇，近期雾气异常浓重。
crisis:
  title: 枯萎之雾
  summary: 森林深处的古树正在枯萎。
pois:
  - id: poi-watchtower
    name: 断壁瞭望塔
    distance: 半日路程
    hook: 夜间常有蓝光闪烁
facts:
  - id: F-001
    text: 铁匠铺的学徒见过一只会说话的渡鸦。
"#,
    )
    .unwrap();

    fs::write(
        dir.join("clocks.yaml"),
        r#"version: 1
clocks:
  - id: clk-ritual
    name: Blood Moon Ritual
    faction: Crimson Order
    segments: 6
    filled: 2
    consequence: The valley falls under eternal twilight.
    dm_only: false
"#,
    )
    .unwrap();

    fs::write(
        dir.join("canon.md"),
        "# World Canon\n\nThe Sunken Spire glows whenever a dragon approaches.\n",
    )
    .unwrap();

    fs::write(
        dir.join("dm-secrets.md"),
        "# DM Secrets\n\nMayor Aldric is actually a disguised doppelganger plotting with the Crimson Order.\n黑曜石祭坛藏在钟楼地下。\n",
    )
    .unwrap();

    fs::write(
        dir.join("Sessions/2030-01-02-session-01.md"),
        "# Session 01: Arrival\n\nThe party arrived at Willowbrook and met Elara Moonwhisper at the tavern.\n他们在橡木镇打听到了枯萎之雾的传闻。\n",
    )
    .unwrap();
}

#[test]
fn sqlite_and_fts5_bundled_are_available() {
    let (version, fts5) = probe_sqlite_runtime().unwrap();
    assert!(!version.is_empty(), "sqlite_version should be non-empty");
    assert!(fts5, "bundled SQLite must have FTS5 enabled");
}

#[test]
fn rebuild_checkpoints_wal_and_tracks_status_transitions() {
    let dir = temp_save("status-transitions");
    seed_sample_save(&dir);

    // 1. Missing before first build.
    let st0 = status(&dir).unwrap();
    assert!(!st0.exists);
    assert_eq!(st0.freshness, Freshness::Missing);
    assert!(!db_path(&dir).exists(), "status must not create save.db");

    // 2. Rebuild -> Fresh, and WAL is truncated.
    let summary = rebuild_shadow_index(&dir).unwrap();
    assert_eq!(summary.schema_version, "2");
    assert_eq!(summary.ledger_count, 4);
    assert!(summary.total_docs >= 10);
    assert!(db_path(&dir).is_file());
    if let Ok(meta) = fs::metadata(dir.join(DB_WAL_FILE)) {
        assert_eq!(meta.len(), 0, "WAL should be truncated after rebuild");
    }

    let st1 = status(&dir).unwrap();
    assert!(st1.exists);
    assert_eq!(st1.freshness, Freshness::Fresh);
    assert_eq!(st1.schema_version.as_deref(), Some("2"));
    assert_eq!(st1.ledger_count, 4);
    assert!(st1.fts5_enabled);
    assert_eq!(st1.total_docs, summary.total_docs);

    // 3. Modify a source file -> Stale.
    fs::write(
        dir.join("canon.md"),
        "# World Canon\n\nUpdated canon entry with new lore.\n",
    )
    .unwrap();
    let st2 = status(&dir).unwrap();
    assert_eq!(st2.freshness, Freshness::Stale);

    // 4. Rebuild again -> Fresh.
    let summary2 = rebuild_shadow_index(&dir).unwrap();
    assert_ne!(summary.source_fingerprint, summary2.source_fingerprint);
    let st3 = status(&dir).unwrap();
    assert_eq!(st3.freshness, Freshness::Fresh);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn english_fts5_and_chinese_cjk_search_work_accurately() {
    let dir = temp_save("search-en-zh");
    seed_sample_save(&dir);
    rebuild_shadow_index(&dir).unwrap();

    // English FTS5 search
    let en_hits = search_shadow_index(&dir, "Moonwhisper", false, 10).unwrap();
    assert!(
        en_hits.iter().any(|h| h.source_id == "npc-elara"),
        "expected entity hit for Moonwhisper: {en_hits:?}"
    );
    assert!(
        en_hits.iter().any(|h| h.source_kind == "session"),
        "expected session hit for Moonwhisper: {en_hits:?}"
    );

    // Multi-word English FTS5 search
    let spire_hits = search_shadow_index(&dir, "Sunken Spire", false, 10).unwrap();
    assert_eq!(spire_hits.len(), 1);
    assert_eq!(spire_hits[0].source_kind, "canon");

    // Chinese (CJK) search via LIKE fallback
    let zh_hits = search_shadow_index(&dir, "枯萎之雾", false, 10).unwrap();
    assert!(
        zh_hits.iter().any(|h| h.source_kind == "sandbox"),
        "expected sandbox hit for 枯萎之雾: {zh_hits:?}"
    );
    assert!(
        zh_hits.iter().any(|h| h.source_kind == "session"),
        "expected session hit for 枯萎之雾: {zh_hits:?}"
    );

    let mill_hits = search_shadow_index(&dir, "幽影磨坊", false, 10).unwrap();
    assert_eq!(mill_hits.len(), 1);
    assert_eq!(mill_hits[0].source_id, "loc-old-mill");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn visibility_isolation_hides_dm_only_unless_included() {
    let dir = temp_save("visibility");
    seed_sample_save(&dir);
    rebuild_shadow_index(&dir).unwrap();

    // dm-secrets.md English term hidden by default
    let pub_secret = search_shadow_index(&dir, "doppelganger", false, 10).unwrap();
    assert!(
        pub_secret.is_empty(),
        "dm-secrets.md must not leak in public search: {pub_secret:?}"
    );
    let dm_secret = search_shadow_index(&dir, "doppelganger", true, 10).unwrap();
    assert_eq!(dm_secret.len(), 1);
    assert_eq!(dm_secret[0].source_kind, "dm_secret");
    assert_eq!(dm_secret[0].visibility, "dm_only");

    // dm-secrets.md Chinese term hidden by default
    let pub_zh_secret = search_shadow_index(&dir, "黑曜石祭坛", false, 10).unwrap();
    assert!(pub_zh_secret.is_empty());
    let dm_zh_secret = search_shadow_index(&dir, "黑曜石祭坛", true, 10).unwrap();
    assert_eq!(dm_zh_secret.len(), 1);
    assert_eq!(dm_zh_secret[0].source_kind, "dm_secret");

    // dm_only entity & hidden entity & manual memory hidden by default
    assert!(search_shadow_index(&dir, "Shadow Broker", false, 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        search_shadow_index(&dir, "Shadow Broker", true, 10)
            .unwrap()
            .len(),
        1
    );

    assert!(search_shadow_index(&dir, "黑曜石钥匙", false, 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        search_shadow_index(&dir, "黑曜石钥匙", true, 10)
            .unwrap()
            .len(),
        1
    );

    assert!(search_shadow_index(&dir, "infiltration", false, 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        search_shadow_index(&dir, "infiltration", true, 10)
            .unwrap()
            .len(),
        1
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn schema_v1_upgrades_idempotently_to_v2_preserving_existing_docs() {
    let dir = temp_save("v1-to-v2");
    seed_sample_save(&dir);

    // Manually create a Schema v1 save.db with meta, docs, and fts_knowledge only.
    {
        let conn = open_rw(&db_path(&dir)).unwrap();
        conn.execute_batch(
            "BEGIN IMMEDIATE;\n\
             CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);\n\
             CREATE TABLE docs (\n\
                 doc_id INTEGER PRIMARY KEY AUTOINCREMENT,\n\
                 source_kind TEXT NOT NULL,\n\
                 source_id TEXT NOT NULL,\n\
                 visibility TEXT NOT NULL,\n\
                 title TEXT NOT NULL,\n\
                 body TEXT NOT NULL\n\
             );\n\
             CREATE VIRTUAL TABLE fts_knowledge USING fts5(\n\
                 source_kind, source_id, visibility, title, body,\n\
                 content='docs', content_rowid='doc_id', tokenize='unicode61'\n\
             );\n\
             INSERT INTO meta (key, value) VALUES ('schema_version', '1');\n\
             INSERT INTO meta (key, value) VALUES ('built_at', '2030-01-01T00:00:00Z');\n\
             INSERT INTO docs (source_kind, source_id, visibility, title, body)\n\
                 VALUES ('canon', 'canon.md', 'public', 'World Canon', 'The Sunken Spire glows.');\n\
             INSERT INTO fts_knowledge(fts_knowledge) VALUES('rebuild');\n\
             COMMIT;",
        )
        .unwrap();
        checkpoint_wal(&conn).unwrap();
    }

    // v1 status reports schema_version = "1", ledger_count = 0, and Stale.
    let st_v1 = status(&dir).unwrap();
    assert_eq!(st_v1.schema_version.as_deref(), Some("1"));
    assert_eq!(st_v1.ledger_count, 0);
    assert_eq!(st_v1.freshness, Freshness::Stale);

    // First upgrade transitions v1 -> v2 and preserves existing docs & FTS5 search.
    assert!(upgrade_schema_if_needed(&dir).unwrap());
    let st_v2 = status(&dir).unwrap();
    assert_eq!(st_v2.schema_version.as_deref(), Some("2"));
    assert_eq!(st_v2.total_docs, 1);
    let hits = search_shadow_index(&dir, "Sunken Spire", false, 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].source_id, "canon.md");

    // Second upgrade is idempotent (no-op).
    assert!(!upgrade_schema_if_needed(&dir).unwrap());

    // Subsequent import-yaml populates v2 ledgers and marks Fresh.
    let imp = import_yaml_ledgers(&dir).unwrap();
    assert_eq!(imp.schema_version, "2");
    assert_eq!(imp.ledger_count, 4);
    assert_eq!(status(&dir).unwrap().freshness, Freshness::Fresh);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn lossless_yaml_roundtrip_import_and_export_matches_bytes_and_sha256() {
    let dir = temp_save("roundtrip");
    seed_sample_save(&dir);

    let ledgers = [
        "entities.yaml",
        "clocks.yaml",
        "memory.yaml",
        "sandbox.yaml",
    ];
    let mut original_bytes = BTreeMap::new();
    let mut original_hashes = BTreeMap::new();
    for name in ledgers {
        let bytes = fs::read(dir.join(name)).unwrap();
        original_hashes.insert(name.to_string(), sha256_hex(&bytes));
        original_bytes.insert(name.to_string(), bytes);
    }

    let imp = import_yaml_ledgers(&dir).unwrap();
    assert_eq!(imp.schema_version, "2");
    assert_eq!(imp.ledger_count, 4);
    for name in ledgers {
        assert_eq!(imp.ledgers.get(name), original_hashes.get(name));
    }
    assert_eq!(imp.table_counts.get("entities"), Some(&4));
    assert_eq!(imp.table_counts.get("clocks"), Some(&1));
    assert_eq!(imp.table_counts.get("memory_entries"), Some(&2));
    assert_eq!(imp.table_counts.get("sandbox_pois"), Some(&1));

    let export_dir = temp_save("roundtrip-out");
    let exp = export_yaml_ledgers(&dir, Some(&export_dir)).unwrap();
    assert_eq!(exp.ledger_count, 4);

    for name in ledgers {
        let exported_bytes = fs::read(export_dir.join(name)).unwrap();
        assert_eq!(
            exported_bytes, original_bytes[name],
            "byte-for-byte mismatch on {name}"
        );
        assert_eq!(
            sha256_hex(&exported_bytes),
            original_hashes[name],
            "SHA-256 mismatch on {name}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&export_dir);
}

#[test]
fn sql_queries_return_structured_rows_and_filter_dm_only_entities() {
    let dir = temp_save("sql-queries");
    seed_sample_save(&dir);
    import_yaml_ledgers(&dir).unwrap();

    // Entities: public view hides dm_only/hidden entities.
    let pub_entities = query_entities(&dir, false).unwrap();
    let pub_ids: Vec<&str> = pub_entities.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(pub_ids, vec!["loc-old-mill", "npc-elara"]);
    assert!(pub_entities.iter().all(|e| e.visibility == "public"));

    // Entities: --include-dm returns all 4 entities.
    let all_entities = query_entities(&dir, true).unwrap();
    assert_eq!(all_entities.len(), 4);
    assert!(all_entities
        .iter()
        .any(|e| e.id == "npc-shadow-broker" && e.visibility == "dm_only"));
    assert!(all_entities
        .iter()
        .any(|e| e.id == "item-obsidian-key" && e.visibility == "dm_only"));

    // Clocks
    let clocks = query_clocks(&dir, false).unwrap();
    assert_eq!(clocks.len(), 1);
    assert_eq!(clocks[0].id, "clk-ritual");
    assert_eq!(clocks[0].title, "Blood Moon Ritual");
    assert_eq!(clocks[0].kind, "Crimson Order");
    assert_eq!(clocks[0].segments, 6);
    assert_eq!(clocks[0].progress, 2);
    assert_eq!(clocks[0].state, "active");

    // Memory
    let pub_memories = query_memory(&dir, false).unwrap();
    assert_eq!(pub_memories.len(), 1);
    assert_eq!(pub_memories[0].id, "M-001");
    assert_eq!(pub_memories[0].kind, "player-confirmed");
    assert!(pub_memories[0].summary.contains("Willowbrook"));

    let all_memories = query_memory(&dir, true).unwrap();
    assert_eq!(all_memories.len(), 2);

    // Sandbox POIs
    let pois = query_sandbox_pois(&dir).unwrap();
    assert_eq!(pois.len(), 1);
    assert_eq!(pois[0].id, "poi-watchtower");
    assert_eq!(pois[0].name, "断壁瞭望塔");
    assert_eq!(pois[0].distance, "半日路程");
    assert_eq!(pois[0].status, "unvisited");

    // Dispatch via query_table
    assert!(matches!(
        query_table(&dir, QueryTable::Entities, false).unwrap(),
        QueryResult::Entities(rows) if rows.len() == 2
    ));
    assert!(matches!(
        query_table(&dir, QueryTable::Clocks, false).unwrap(),
        QueryResult::Clocks(rows) if rows.len() == 1
    ));
    assert!(matches!(
        query_table(&dir, QueryTable::Memory, false).unwrap(),
        QueryResult::Memory(rows) if rows.len() == 1 && rows[0].id == "M-001"
    ));
    assert!(matches!(
        query_table(&dir, QueryTable::Memory, true).unwrap(),
        QueryResult::Memory(rows) if rows.len() == 2
    ));
    assert!(matches!(
        query_table(&dir, QueryTable::Sandbox, false).unwrap(),
        QueryResult::Sandbox(rows) if rows.len() == 1
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn checkpoint_if_present_handles_absent_and_present_db() {
    let dir = temp_save("checkpoint-wal");
    seed_sample_save(&dir);

    // Absent save.db -> Ok(false) and does not create save.db.
    assert!(!checkpoint_if_present(&dir).unwrap());
    assert!(!db_path(&dir).exists());

    // Create save.db and leave an uncheckpointed WAL write.
    import_yaml_ledgers(&dir).unwrap();
    {
        let conn = open_rw(&db_path(&dir)).unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('wal_test', 'pending')",
            [],
        )
        .unwrap();
    }

    // checkpoint_if_present flushes and truncates the WAL and returns Ok(true).
    assert!(checkpoint_if_present(&dir).unwrap());
    if let Ok(meta) = fs::metadata(dir.join(DB_WAL_FILE)) {
        assert_eq!(
            meta.len(),
            0,
            "WAL should be truncated after checkpoint_if_present"
        );
    }

    // Verify the committed write is readable from save.db.
    let conn = open_ro(&db_path(&dir)).unwrap();
    let val: String = conn
        .query_row("SELECT value FROM meta WHERE key = 'wal_test'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(val, "pending");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn verify_reports_missing_synced_yaml_ahead_db_only_and_corrupt() {
    let dir = temp_save("verify-states");
    seed_sample_save(&dir);

    // 1. Missing save.db -> exists=false, ok=true, status="missing"
    let r0 = verify(&dir).unwrap();
    assert!(!r0.exists);
    assert!(r0.ok);
    assert_eq!(r0.status, "missing");
    assert!(!db_path(&dir).exists(), "verify must not create save.db");

    // 2. Right after import-yaml -> ok=true, present ledgers are synced, absent are missing_both.
    import_yaml_ledgers(&dir).unwrap();
    let r1 = verify(&dir).unwrap();
    assert!(r1.exists);
    assert!(r1.ok);
    assert_eq!(r1.status, "ok");
    assert!(r1.integrity_ok);
    assert!(r1.schema_valid);
    assert_eq!(r1.schema_version.as_deref(), Some("2"));
    assert!(r1.fts5_enabled);
    assert_eq!(r1.ledgers.len(), LEDGER_FILES.len());

    let state_of = |report: &VerifyReport, name: &str| -> LedgerSyncState {
        report
            .ledgers
            .iter()
            .find(|e| e.ledger == name)
            .unwrap_or_else(|| panic!("missing ledger {name} in verify report"))
            .state
    };

    assert_eq!(state_of(&r1, "entities.yaml"), LedgerSyncState::Synced);
    assert_eq!(state_of(&r1, "clocks.yaml"), LedgerSyncState::Synced);
    assert_eq!(state_of(&r1, "memory.yaml"), LedgerSyncState::Synced);
    assert_eq!(state_of(&r1, "sandbox.yaml"), LedgerSyncState::Synced);
    assert_eq!(
        state_of(&r1, "relations.yaml"),
        LedgerSyncState::MissingBoth
    );
    assert_eq!(state_of(&r1, "reveals.yaml"), LedgerSyncState::MissingBoth);
    assert_eq!(state_of(&r1, "original.yaml"), LedgerSyncState::MissingBoth);

    // 3. Modify a disk YAML file -> yaml_ahead.
    fs::write(
        dir.join("entities.yaml"),
        "version: 1\nentities:\n  - id: npc-modified\n    type: npc\n    name: Modified\n",
    )
    .unwrap();
    let r2 = verify(&dir).unwrap();
    assert!(r2.ok);
    assert!(r2.integrity_ok);
    assert_eq!(state_of(&r2, "entities.yaml"), LedgerSyncState::YamlAhead);
    assert_eq!(state_of(&r2, "clocks.yaml"), LedgerSyncState::Synced);

    // 4. Remove a disk YAML file that was imported -> db_only.
    fs::remove_file(dir.join("clocks.yaml")).unwrap();
    let r3 = verify(&dir).unwrap();
    assert!(r3.ok);
    assert!(r3.integrity_ok);
    assert_eq!(state_of(&r3, "clocks.yaml"), LedgerSyncState::DbOnly);
    assert_eq!(state_of(&r3, "entities.yaml"), LedgerSyncState::YamlAhead);
    assert_eq!(state_of(&r3, "memory.yaml"), LedgerSyncState::Synced);

    // 5. Corrupted save.db -> integrity_ok=false, ok=false, status="corrupt".
    fs::write(db_path(&dir), b"not a valid sqlite database file").unwrap();
    let r4 = verify(&dir).unwrap();
    assert!(r4.exists);
    assert!(!r4.ok);
    assert!(!r4.integrity_ok);
    assert_eq!(r4.status, "corrupt");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn public_projection_filters_session_lines_agendas_and_private_rows() {
    let dir = temp_save("projection");
    seed_sample_save(&dir);
    fs::write(
        dir.join("Sessions/extra.md"),
        "# Public\n- daytime\n- ［DM］NightPlot\n",
    )
    .unwrap();
    fs::write(
        dir.join("entities.yaml"),
        "entities: [{id: E-001, name: Mira, type: npc, voice: calm, agenda: SpyPlot}]",
    )
    .unwrap();
    fs::write(
        dir.join("clocks.yaml"),
        "clocks: [{id: CLK-001, name: NightPlot, dm_only: true}]",
    )
    .unwrap();
    import_yaml_ledgers(&dir).unwrap();
    for term in ["NightPlot", "SpyPlot"] {
        assert!(search_shadow_index(&dir, term, false, 10)
            .unwrap()
            .is_empty());
        assert!(!search_shadow_index(&dir, term, true, 10)
            .unwrap()
            .is_empty());
    }
    for term in ["daytime", "calm"] {
        let hits = search_shadow_index(&dir, term, false, 10).unwrap();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|hit| !hit.snippet.contains("Plot")));
    }
    for (table, secret) in [
        (QueryTable::Clocks, "NightPlot"),
        (QueryTable::Memory, "infiltration"),
        (QueryTable::Entities, "SpyPlot"),
    ] {
        for include in [false, true] {
            let rows = query_table(&dir, table, include).unwrap();
            assert_eq!(
                serde_json::to_string(&rows).unwrap().contains(secret),
                include
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_yaml_never_replaces_an_existing_public_index() {
    for name in [
        "relations.yaml",
        "entities.yaml",
        "clocks.yaml",
        "memory.yaml",
        "sandbox.yaml",
    ] {
        let dir = temp_save("broken");
        seed_sample_save(&dir);
        import_yaml_ledgers(&dir).unwrap();
        fs::write(dir.join(name), "secret: PrivateMemo\nbroken: [").unwrap();
        assert!(import_yaml_ledgers(&dir)
            .unwrap_err()
            .to_string()
            .contains(name));
        assert!(search_shadow_index(&dir, "PrivateMemo", false, 10)
            .unwrap()
            .is_empty());
        assert_eq!(status(&dir).unwrap().freshness, Freshness::Stale);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn legacy_index_is_rebuilt_even_when_source_files_have_not_changed() {
    let dir = temp_save("old-projection");
    seed_sample_save(&dir);
    rebuild_shadow_index(&dir).unwrap();
    // Reproduce the v1.26.0 fingerprint, which had no projection version.
    let mut bytes = Vec::new();
    for (path, content) in super::extract::collect_source_files(&dir).unwrap() {
        bytes.extend_from_slice(path.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&(content.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&content);
        bytes.push(b'\n');
    }
    {
        let conn = open_rw(&db_path(&dir)).unwrap();
        conn.execute(
            "UPDATE meta SET value=?1 WHERE key='source_fingerprint'",
            [sha256_hex(&bytes)],
        )
        .unwrap();
        conn.execute("INSERT INTO docs(source_kind,source_id,visibility,title,body) VALUES ('session','legacy','public','Legacy','ObsoleteSecret')",[]).unwrap();
    }
    assert_eq!(status(&dir).unwrap().freshness, Freshness::Stale);
    assert!(refresh_if_present(&dir).unwrap());
    assert_eq!(status(&dir).unwrap().freshness, Freshness::Fresh);
    assert!(search_shadow_index(&dir, "ObsoleteSecret", false, 10)
        .unwrap()
        .is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn old_relation_records_follow_ledger_visibility_and_keep_public_neighbors() {
    let dir = temp_save("legacy-relations");
    let session = dir.join("Sessions/history.md");
    let raw = "# History
- [12:04] 实体 E-001（Alice）PublicUpdate
- [12:05] 实体 E-002 登记：npc「SecretName」
- [12:06] 关系 R-001 登记：旧秘密
- [12:07] 关系 R-001 结束于昨天；PrivateMemo
HiddenContinuation
- [12:08] 关系 R-002 登记：PublicAlly
- [12:09] 关系 R-009 结束于昨天；UnknownMemo
- [12:10] PublicScene
- [12:11] 关系 R-003 登记：PartyLink
- [12:12] 关系 R-004 登记：UnresolvedEndpoint";
    fs::write(&session, raw).unwrap();
    fs::write(
        dir.join("entities.yaml"),
        "entities:
  - {id: E-001, name: Alice}
  - {id: E-002, name: Bob, dm_only: true}
  - {id: E-003, name: Charlie}",
    )
    .unwrap();
    fs::write(
        dir.join("relations.yaml"),
        "relations:
  - {id: R-001, from: E-001, to: E-002}
  - {id: R-002, from: E-001, to: E-003}
  - {id: R-003, from: 'char:rin', to: E-001}
  - {id: R-004, from: E-001, to: E-099}",
    )
    .unwrap();
    rebuild_shadow_index(&dir).unwrap();
    for secret in [
        "SecretName",
        "旧秘密",
        "PrivateMemo",
        "HiddenContinuation",
        "UnknownMemo",
        "UnresolvedEndpoint",
    ] {
        assert!(
            search_shadow_index(&dir, secret, false, 10)
                .unwrap()
                .is_empty(),
            "{secret}"
        );
        assert!(
            !search_shadow_index(&dir, secret, true, 10)
                .unwrap()
                .is_empty(),
            "{secret}"
        );
    }
    for public in ["PublicAlly", "PublicScene", "PublicUpdate", "PartyLink"] {
        let hits = search_shadow_index(&dir, public, false, 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(!hits[0].snippet.contains("Memo") && !hits[0].snippet.contains("旧秘密"));
    }
    // Losing the relation ledger removes proof of visibility, not DM access.
    fs::remove_file(dir.join("relations.yaml")).unwrap();
    assert!(refresh_if_present(&dir).unwrap());
    assert!(search_shadow_index(&dir, "PublicAlly", false, 10)
        .unwrap()
        .is_empty());
    assert!(!search_shadow_index(&dir, "PublicAlly", true, 10)
        .unwrap()
        .is_empty());
    assert_eq!(fs::read_to_string(&session).unwrap(), raw);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn previous_projection_is_stale_and_cannot_serve_unfiltered_sessions() {
    let dir = temp_save("v2-projection");
    fs::write(dir.join("Sessions/old.md"), "PublicScene").unwrap();
    rebuild_shadow_index(&dir).unwrap();
    let mut bytes = b"talkdnd-public-projection-v2\0".to_vec();
    for (path, content) in super::extract::collect_source_files(&dir).unwrap() {
        bytes.extend_from_slice(path.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&(content.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&content);
        bytes.push(b'\n');
    }
    {
        let conn = open_rw(&db_path(&dir)).unwrap();
        conn.execute("DELETE FROM meta WHERE key='projection'", [])
            .unwrap();
        conn.execute(
            "UPDATE meta SET value=?1 WHERE key='source_fingerprint'",
            [sha256_hex(&bytes)],
        )
        .unwrap();
        conn.execute(
            "UPDATE docs SET body='OldMemo 旧秘密' WHERE source_kind='session'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO fts_knowledge(fts_knowledge) VALUES('rebuild')",
            [],
        )
        .unwrap();
    }
    assert_eq!(status(&dir).unwrap().freshness, Freshness::Stale);
    for secret in ["OldMemo", "旧秘密"] {
        assert!(!search_shadow_index(&dir, secret, true, 10)
            .unwrap()
            .is_empty());
        assert!(search_shadow_index(&dir, secret, false, 10)
            .unwrap()
            .is_empty());
    }
    assert!(refresh_if_present(&dir).unwrap());
    assert_eq!(status(&dir).unwrap().freshness, Freshness::Fresh);
    assert!(!search_shadow_index(&dir, "PublicScene", false, 10)
        .unwrap()
        .is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn session_dm_lines_and_private_records_do_not_swallow_following_public_content() {
    let dir = temp_save("session-public-reset");
    fs::write(
        dir.join("entities.yaml"),
        "entities:
  - {id: E-001, name: Alice}
  - {id: E-002, name: Bob, dm_only: true}",
    )
    .unwrap();
    fs::write(
        dir.join("relations.yaml"),
        "relations:
  - {id: R-001, from: E-001, to: E-002}",
    )
    .unwrap();
    fs::write(
        dir.join("Sessions/dm-first.md"),
        "# DM First\n- ［DM］NightPlot\n- daytime\n",
    )
    .unwrap();
    fs::write(
        dir.join("Sessions/checkpoint-after-private.md"),
        "# Session 02
- [12:07] 关系 R-001 结束于昨天；PrivateMemo
HiddenContinuation

## 存档点（2030-01-02）
PublicNarrative paragraph after checkpoint.
- PublicBullet item
## ［DM］SecretHeading
AfterHeadingPublic narrative
",
    )
    .unwrap();
    rebuild_shadow_index(&dir).unwrap();

    for secret in [
        "NightPlot",
        "PrivateMemo",
        "HiddenContinuation",
        "SecretHeading",
    ] {
        assert!(
            search_shadow_index(&dir, secret, false, 10)
                .unwrap()
                .is_empty(),
            "secret `{secret}` must stay hidden from player search"
        );
        assert!(
            !search_shadow_index(&dir, secret, true, 10)
                .unwrap()
                .is_empty(),
            "secret `{secret}` must remain searchable with --include-dm"
        );
    }

    for public in [
        "daytime",
        "存档点",
        "PublicNarrative",
        "PublicBullet",
        "AfterHeadingPublic",
    ] {
        let hits = search_shadow_index(&dir, public, false, 10).unwrap();
        assert!(
            !hits.is_empty(),
            "public text `{public}` must remain visible to players"
        );
        assert!(
            hits.iter().all(|h| {
                !h.snippet.contains("NightPlot")
                    && !h.snippet.contains("PrivateMemo")
                    && !h.snippet.contains("HiddenContinuation")
                    && !h.snippet.contains("SecretHeading")
            }),
            "public snippet for `{public}` leaked private text: {hits:?}"
        );
    }

    fs::remove_dir_all(dir).unwrap();
}
