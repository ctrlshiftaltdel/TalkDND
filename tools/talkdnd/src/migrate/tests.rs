use super::*;

const SHEET: &str = "# Hero\n\n- **等级**：战士 2\n\n```combat yaml\nid: hero\nname: Hero\nkind: pc\nside: party\nlevel: 2\nac: 16\nhp: 20\nspeed: {walk: 30}\nprof: 2\nabilities: {str: 16, dex: 10, con: 14, int: 10, wis: 10, cha: 12}\nnotes: \"fighter 2\"\n```\n";

fn root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("talkdnd-migrate-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("Saves")).unwrap();
    dir
}

fn save_with_sheet(root: &Path) -> PathBuf {
    let save = root.join("Saves/2030-01-01-01");
    for dir in ["Characters", "NPCs", "Sessions", "combat"] {
        fs::create_dir_all(save.join(dir)).unwrap();
    }
    fs::write(
        save.join("combat/campaign.yaml"),
        "name: X\nruleset: \"2024\"\nparty: []\n",
    )
    .unwrap();
    fs::write(save.join("Characters/hero.md"), SHEET).unwrap();
    fs::write(save.join("Sessions/2030-01-01-session-00.md"), "# log\n").unwrap();
    fs::write(save.join("progress.yaml"), "xp: {hero: 0}\n").unwrap();
    save
}

fn meta(save: &Path) -> SaveMeta {
    load(save).unwrap().expect("save-meta.yaml")
}

#[test]
fn migrates_a_v1_save_and_is_idempotent() {
    let root = root("v1");
    let save = save_with_sheet(&root);
    let report = ensure(&save, &root, false).unwrap();
    assert_eq!((report.from, report.to), (1, CHAIN_SCHEMA));
    assert!(report.deviation_default);
    assert_eq!(report.sheets, vec!["hero".to_string()]);
    assert!(charsheet::path(&save, "hero").is_file());
    assert_eq!(meta(&save).schema, CHAIN_SCHEMA);
    assert_eq!(meta(&save).deviation.scope, 0);
    assert_eq!(meta(&save).deviation.ratio, None);
    assert!(meta(&save)
        .migrations
        .iter()
        .any(|m| m.from == 1 && m.to == 2));
    assert!(meta(&save)
        .migrations
        .iter()
        .any(|m| m.from == 3 && m.to == 4));
    assert!(meta(&save)
        .migrations
        .iter()
        .any(|m| m.from == 4 && m.to == 5));

    let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    assert!(backups[0].join("Characters/hero.md").is_file());
    assert!(backups[0].join("progress.yaml").is_file());
    assert!(!backups[0].join("_backups").exists());

    let log = fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
    assert!(
        log.contains(&format!("存档结构迁移 schema 1→{CHAIN_SCHEMA}")),
        "{log}"
    );
    assert!(log.contains("Saves/_backups/"), "{log}");
    assert!(combat_sim::integrity::changes(&save).unwrap().is_empty());

    // A second start does nothing.
    let log_lines = log.lines().count();
    let again = ensure(&save, &root, false).unwrap();
    assert!(again.already_current());
    assert!(again.backup.is_none());
    let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    let log = fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
    assert_eq!(log.lines().count(), log_lines);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn dry_run_writes_nothing() {
    let root = root("dry");
    let save = save_with_sheet(&root);
    let report = ensure(&save, &root, true).unwrap();
    assert_eq!((report.from, report.to), (1, CHAIN_SCHEMA));
    assert!(report.dry_run && report.sheets == vec!["hero".to_string()]);
    assert!(!path(&save).is_file());
    assert!(!charsheet::path(&save, "hero").is_file());
    assert!(!root.join("Saves").join(BACKUP_DIR).exists());
    let log = fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
    assert!(!log.contains("迁移"), "{log}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_pre_edited_file_stays_flagged_after_migration() {
    let root = root("edited");
    let save = root.join("Saves/2030-02-02-01");
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(save.join("Sessions/2030-02-02-session-00.md"), "# log\n").unwrap();
    fs::write(
        save.join("progress.yaml"),
        "xp: {hero: 0}\npurses:\n  hero: {cp: 500}\n",
    )
    .unwrap();
    combat_sim::integrity::ensure(&save).unwrap();
    let edited = fs::read_to_string(save.join("progress.yaml"))
        .unwrap()
        .replace("cp: 500", "cp: 900000");
    fs::write(save.join("progress.yaml"), edited).unwrap();

    let report = ensure(&save, &root, false).unwrap();
    assert_eq!((report.from, report.to), (2, CHAIN_SCHEMA));
    assert!(meta(&save).schema == CHAIN_SCHEMA);
    let changes = combat_sim::integrity::changes(&save).unwrap();
    assert!(
        changes
            .iter()
            .any(|c| c.path() == "progress.yaml" && c.describe().contains("changed")),
        "{changes:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn migration_skips_dirty_ledgers_and_versions_clean_ones() {
    let root = root("dirty-ledger");

    // Clean ledger: the migration rewrites it through the store.
    let clean = root.join("Saves/2030-03-03-01");
    fs::create_dir_all(clean.join("Sessions")).unwrap();
    fs::write(clean.join("Sessions/log.md"), "# log\n").unwrap();
    fs::write(clean.join("progress.yaml"), "xp: {hero: 0}\n").unwrap();
    combat_sim::integrity::ensure(&clean).unwrap();
    ensure(&clean, &root, false).unwrap();
    let text = fs::read_to_string(clean.join("progress.yaml")).unwrap();
    assert!(text.contains("version: 1"), "{text}");

    // Hand-edited ledger: byte-identical, still flagged, version 0 is fine.
    let dirty = root.join("Saves/2030-03-03-02");
    fs::create_dir_all(dirty.join("Sessions")).unwrap();
    fs::write(dirty.join("Sessions/log.md"), "# log\n").unwrap();
    fs::write(dirty.join("progress.yaml"), "xp: {hero: 0}\n").unwrap();
    combat_sim::integrity::ensure(&dirty).unwrap();
    let edited = "# DM comment: keep this line\nxp: {hero: 0}\nhouse-rule: keep me\n";
    fs::write(dirty.join("progress.yaml"), edited).unwrap();
    ensure(&dirty, &root, false).unwrap();
    assert_eq!(
        fs::read_to_string(dirty.join("progress.yaml")).unwrap(),
        edited
    );
    let changes = combat_sim::integrity::changes(&dirty).unwrap();
    assert!(
        changes
            .iter()
            .any(|c| c.path() == "progress.yaml" && c.describe().contains("changed")),
        "{changes:?}"
    );
    // The hand-edited ledger still parses with the old (0) version.
    crate::progress::Progress::load(&dirty).unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn deviation_validation() {
    assert_eq!(Deviation::new(Some(0), None).unwrap().ratio, None);
    assert_eq!(Deviation::new(Some(1), Some(5)).unwrap().ratio, Some(5));
    assert_eq!(Deviation::new(Some(2), Some(25)).unwrap().scope, 2);
    assert_eq!(Deviation::new(None, None).unwrap().scope, 0);

    let e = Deviation::new(Some(3), Some(10)).unwrap_err().to_string();
    assert!(e.contains("3") && e.contains("未开放"), "{e}");
    let e = Deviation::new(Some(0), Some(10)).unwrap_err().to_string();
    assert!(e.contains("scope 0") && e.contains("--ratio"), "{e}");
    for ratio in [4, 26, 0, 100] {
        let e = Deviation::new(Some(1), Some(ratio))
            .unwrap_err()
            .to_string();
        assert!(e.contains("5") && e.contains("25"), "{ratio}: {e}");
    }
    assert!(Deviation::new(Some(1), None)
        .unwrap_err()
        .to_string()
        .contains("--ratio"));
    assert!(Deviation::new(Some(2), Some(15)).unwrap().check().is_ok());
    assert!(Deviation {
        scope: 3,
        ratio: Some(10),
        mode: None,
        rewritten_premises: Vec::new(),
    }
    .check()
    .is_err());
    let mut branched = Deviation::new(Some(2), Some(15)).unwrap();
    assert_eq!(branched.effective_mode(), DeviationMode::Anchored);
    branched.mode = Some(DeviationMode::Branching);
    assert!(branched.describe().contains("branching"));
    branched.mode = Some(DeviationMode::Detached);
    assert!(branched.describe().contains("detached"));
}

#[test]
fn migrates_a_v3_save_to_scope_zero_and_logs_it() {
    let root = root("v3");
    let save = root.join("Saves/2030-04-05-01");
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(save.join("Sessions/2030-04-05-session-00.md"), "# log\n").unwrap();
    fs::write(
        save.join("save-meta.yaml"),
        "schema: 3\ntool: 0.6.1\nmigrations: []\n",
    )
    .unwrap();
    let report = ensure(&save, &root, false).unwrap();
    assert_eq!((report.from, report.to), (3, CHAIN_SCHEMA));
    assert!(report.deviation_default);
    assert!(report
        .lines()
        .iter()
        .any(|l| l.contains("scope 0") && l.contains("偏离度")));
    let m = meta(&save);
    assert_eq!(m.schema, CHAIN_SCHEMA);
    assert_eq!(m.deviation.scope, 0);
    assert_eq!(m.deviation.ratio, None);
    assert!(m.migrations.iter().any(|x| x.from == 3 && x.to == 4));
    assert!(m.migrations.iter().any(|x| x.from == 4 && x.to == 5));
    let log = fs::read_to_string(save.join("Sessions/2030-04-05-session-00.md")).unwrap();
    assert!(log.contains(&format!("schema 3→{CHAIN_SCHEMA}")), "{log}");
    assert!(log.contains("scope 0"), "{log}");
    let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    assert!(backups[0].join("save-meta.yaml").is_file());
    assert!(combat_sim::integrity::changes(&save).unwrap().is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn original_ledger_is_bumped_to_version_two_additively() {
    let root = root("origv2");
    let save = root.join("Saves/2030-04-07-01");
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(save.join("Sessions/s1.md"), "# log\n").unwrap();
    fs::write(
        save.join("save-meta.yaml"),
        "schema: 4\ntool: 0.7.0\ndeviation: {scope: 0, ratio: null}\nmigrations: []\n",
    )
    .unwrap();
    fs::write(
        save.join("original.yaml"),
        "version: 1\nentries:\n  - {id: O-001, type: npc, name: Guide, rarity: common, chapter: 未分章}\n",
    )
    .unwrap();
    ensure(&save, &root, false).unwrap();
    let text = fs::read_to_string(save.join("original.yaml")).unwrap();
    assert!(text.contains("version: 2"), "{text}");
    let ledger = crate::original::load(&save).unwrap();
    assert_eq!(ledger.entries.len(), 1);
    assert_eq!(ledger.entries[0].name, "Guide");
    assert!(ledger.entries[0].hidden.is_none());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn migrates_a_v4_save_and_turns_dice_display_on() {
    let root = root("v4");
    let save = root.join("Saves/2030-04-06-01");
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(save.join("Sessions/2030-04-06-session-00.md"), "# log\n").unwrap();
    fs::write(
        save.join("save-meta.yaml"),
        "schema: 4\ntool: 0.7.0\ndeviation: {scope: 2, ratio: 15}\nmigrations: []\n",
    )
    .unwrap();
    let report = ensure(&save, &root, false).unwrap();
    assert_eq!((report.from, report.to), (4, CHAIN_SCHEMA));
    assert!(!report.deviation_default);
    assert!(report.settings_default);
    assert!(report.style_default);
    let m = meta(&save);
    assert_eq!(m.schema, CHAIN_SCHEMA);
    assert_eq!(m.deviation.scope, 2);
    assert_eq!(m.deviation.ratio, Some(15));
    assert!(m.settings.dice_display);
    assert_eq!(m.settings.style, Style::default());
    assert!(m.migrations.iter().any(|x| x.from == 4 && x.to == 5));
    assert!(m.migrations.iter().any(|x| x.from == 5 && x.to == 6));
    assert!(m.migrations.iter().any(|x| x.from == 6 && x.to == 7));
    assert!(m.migrations.iter().any(|x| x.from == 7 && x.to == 8));
    assert!(m.migrations.iter().any(|x| x.from == 8 && x.to == 9));
    assert!(m.migrations.iter().any(|x| x.from == 9 && x.to == 10));
    assert_eq!(m.migrations.len(), 6);
    assert_eq!(m.settings.automation, Automation::default());
    let log = fs::read_to_string(save.join("Sessions/2030-04-06-session-00.md")).unwrap();
    assert!(
        log.contains(&format!("schema 4→{CHAIN_SCHEMA}")) && log.contains("骰子显示默认开"),
        "{log}"
    );
    let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    assert!(combat_sim::integrity::changes(&save).unwrap().is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_newer_schema_is_refused() {
    let root = root("newer");
    let save = save_with_sheet(&root);
    fs::write(path(&save), "schema: 99\ntool: future\n").unwrap();
    let err = ensure(&save, &root, false).unwrap_err().to_string();
    assert!(err.contains("99") && err.contains("talkdnd"), "{err}");
    assert!(!root.join("Saves").join(BACKUP_DIR).exists());
    let _ = fs::remove_dir_all(&root);
}

fn v5_save(root: &Path, slot: &str) -> PathBuf {
    let save = root.join("Saves").join(slot);
    for d in ["Characters", "NPCs", "Sessions", "combat", "sheets"] {
        fs::create_dir_all(save.join(d)).unwrap();
    }
    fs::write(save.join("Sessions/2030-05-01-session-00.md"), "# log\n").unwrap();
    fs::write(
        save.join("save-meta.yaml"),
        "schema: 5\ntool: 0.8.0\ndeviation: {scope: 0, ratio: null}\nsettings: {dice_display: true}\nmigrations: []\n",
    )
    .unwrap();
    fs::write(
        save.join("combat/campaign.yaml"),
        "characters: [../Characters, ../NPCs]\nparty: [hero, kel, mo]\n",
    )
    .unwrap();
    fs::write(save.join("Characters/Hero.md"), SHEET).unwrap();
    fs::write(
        save.join("sheets/hero.yaml"),
        "# TalkDND character data\nversion: 1\nid: hero\nname: Hero\nfile: Characters/Hero.md\nruleset: '2024'\ncombat:\n  id: hero\n  kind: pc\n  side: party\n",
    )
    .unwrap();
    let kel_md = format!(
        "# Kel——NPC 队友\n\nvoice notes\n\n{}\n\n## 角色选项\n\n- **背景**：—\n\n{}\n\n```combat yaml\nid: kel\nname: Kel\nkind: pc\nside: party\nhp: 9\nac: 13\n```\n",
        charsheet::BEGIN,
        charsheet::END
    );
    fs::write(save.join("NPCs/Kel-Stone.md"), &kel_md).unwrap();
    fs::write(
        save.join("sheets/kel.yaml"),
        "# TalkDND character data\nversion: 1\nid: kel\nname: Kel\nfile: NPCs/Kel-Stone.md\nruleset: '2024'\ninfo:\n  class: cleric\ncombat:\n  id: kel\n  kind: pc\n  side: party\n",
    )
    .unwrap();
    // A companion without structured data yet (party list + party side).
    fs::write(
        save.join("NPCs/mo.md"),
        "# Mo\n\n```combat yaml\nid: mo\nname: Mo\nkind: npc\nside: party\nhp: 8\nac: 12\n```\n",
    )
    .unwrap();
    // Story NPCs stay.
    fs::write(save.join("NPCs/Barkeep.md"), "# Barkeep\n\nGruff.\n").unwrap();
    fs::write(
        save.join("NPCs/guard.md"),
        "# Guard\n\n```combat yaml\nid: guard\nname: Guard\nkind: npc\nside: enemy\nhp: 11\nac: 16\n```\n",
    )
    .unwrap();
    fs::write(
        save.join("NPCs/_party.md"),
        "# 小队\n\n| Hero | `../Characters/Hero.md` |\n| Kel | `Kel-Stone.md` |\n",
    )
    .unwrap();
    combat_sim::integrity::ensure(&save).unwrap();
    save
}

#[test]
fn v5_companions_move_to_characters_and_story_npcs_stay() {
    let root = root("v5");
    let save = v5_save(&root, "2030-05-01-01");
    let kel_before = fs::read_to_string(save.join("NPCs/Kel-Stone.md")).unwrap();

    let dry = ensure(&save, &root, true).unwrap();
    assert_eq!((dry.from, dry.to), (5, CHAIN_SCHEMA));
    assert_eq!(dry.companions.len(), 3, "{:?}", dry.companions);
    assert!(save.join("NPCs/Kel-Stone.md").is_file());
    assert!(!root.join("Saves").join(BACKUP_DIR).exists());

    let report = ensure(&save, &root, false).unwrap();
    assert_eq!((report.from, report.to), (5, CHAIN_SCHEMA));
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    for f in ["Kel-Stone.md", "mo.md", "_party.md"] {
        assert!(save.join("Characters").join(f).is_file(), "{f}");
        assert!(!save.join("NPCs").join(f).exists(), "{f}");
    }
    assert!(save.join("NPCs/Barkeep.md").is_file());
    assert!(save.join("NPCs/guard.md").is_file());
    // Content kept; only the controller line was added to the generated part.
    let kel = fs::read_to_string(save.join("Characters/Kel-Stone.md")).unwrap();
    assert_eq!(
        kel.replace(&charsheet::controller_line(charsheet::DM), ""),
        kel_before
    );
    assert!(kel.contains("- **操控**：DM 操控的同伴"));
    let sheet = fs::read_to_string(save.join("sheets/kel.yaml")).unwrap();
    // Schema 10 stores the sheet through the canonical writer.
    assert!(sheet.starts_with("# TalkDND character data"), "{sheet}");
    assert!(sheet.contains("spells:"), "{sheet}");
    assert!(
        sheet.contains("file: Characters/Kel-Stone.md\ncontroller: dm\n"),
        "{sheet}"
    );
    let hero = fs::read_to_string(save.join("sheets/hero.yaml")).unwrap();
    assert!(
        hero.contains("file: Characters/Hero.md\ncontroller: player\n"),
        "{hero}"
    );
    let overview = fs::read_to_string(save.join("Characters/_party.md")).unwrap();
    assert!(overview.contains("`Hero.md`") && overview.contains("`Kel-Stone.md`"));
    // The structured file still loads and resolves.
    let cf: charsheet::CharFile = serde_norway::from_str(&sheet).unwrap();
    assert_eq!(cf.controller(), charsheet::DM);
    assert_eq!(meta(&save).schema, CHAIN_SCHEMA);
    assert!(meta(&save)
        .migrations
        .iter()
        .any(|m| m.from == 5 && m.to == 6));
    assert!(combat_sim::integrity::changes(&save).unwrap().is_empty());
    let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    assert!(backups[0].join("NPCs/Kel-Stone.md").is_file());
    let log = fs::read_to_string(save.join("Sessions/2030-05-01-session-00.md")).unwrap();
    assert!(
        log.contains(&format!("schema 5→{CHAIN_SCHEMA}"))
            && log.contains("Characters/Kel-Stone.md"),
        "{log}"
    );

    // Idempotent: a second run changes nothing.
    let snap = combat_sim::integrity::snapshot(&save);
    let again = ensure(&save, &root, false).unwrap();
    assert!(again.already_current());
    assert_eq!(snap, combat_sim::integrity::snapshot(&save));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn v5_name_collision_keeps_both_and_hand_edits_stay_flagged() {
    let root = root("v5collide");
    let save = v5_save(&root, "2030-05-02-01");
    // A hand edit to the companion sheet before the migration.
    let p = save.join("NPCs/Kel-Stone.md");
    let edited = fs::read_to_string(&p).unwrap().replace("hp: 9", "hp: 99");
    fs::write(&p, edited).unwrap();
    // Something already sits at the target path.
    fs::write(save.join("Characters/Kel-Stone.md"), "# other Kel\n").unwrap();
    fs::write(save.join("Characters/_party.md"), "# old overview\n").unwrap();

    let report = ensure(&save, &root, false).unwrap();
    assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
    assert_eq!(
        fs::read_to_string(save.join("Characters/Kel-Stone.md")).unwrap(),
        "# other Kel\n"
    );
    assert!(
        fs::read_to_string(save.join("Characters/Kel-Stone-companion.md"))
            .unwrap()
            .contains("hp: 99")
    );
    assert!(save.join("Characters/_party-companion.md").is_file());
    assert!(fs::read_to_string(save.join("sheets/kel.yaml"))
        .unwrap()
        .contains("file: Characters/Kel-Stone-companion.md"));
    let changes = combat_sim::integrity::changes(&save).unwrap();
    assert!(
        changes
            .iter()
            .any(|c| c.path() == "Characters/Kel-Stone-companion.md"),
        "{changes:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn v6_book_paths_follow_the_library_and_later_moves() {
    let root = root("v6books");
    let save = root.join("Saves/slot");
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(save.join("Sessions/2030-05-01-session-00.md"), "# log\n").unwrap();
    fs::write(
        save.join("save-meta.yaml"),
        "schema: 6\ntool: 0.9.0\ndeviation: {scope: 0, ratio: null}\nsettings: {dice_display: true}\nmigrations: []\n",
    )
    .unwrap();
    fs::write(
        save.join("combat/campaign.yaml"),
        "adventures: [../../../Adventures/keys-from-the-golden-vault/combat]\n",
    )
    .unwrap();
    fs::write(
        save.join("dm-plan.md"),
        "See `Adventures/keys-from-the-golden-vault/.md/Keys from the Golden Vault/index.md`.\n",
    )
    .unwrap();
    let dry = ensure(&save, &root, true).unwrap();
    assert_eq!((dry.from, dry.to), (6, CHAIN_SCHEMA));
    assert_eq!(dry.books, vec!["dm-plan.md".to_string()]);
    let report = ensure(&save, &root, false).unwrap();
    assert_eq!(report.books, vec!["dm-plan.md".to_string()]);
    assert!(report.backup.is_some());
    assert!(report.style_default);
    let plan = fs::read_to_string(save.join("dm-plan.md")).unwrap();
    assert!(
        plan.contains("Adventures/keys-from-the-golden-vault/index/index.md"),
        "{plan}"
    );
    // campaign.yaml already pointed at the right folder: untouched.
    assert!(fs::read_to_string(save.join("combat/campaign.yaml"))
        .unwrap()
        .contains("Adventures/keys-from-the-golden-vault/combat"));
    assert_eq!(meta(&save).schema, CHAIN_SCHEMA);
    assert!(meta(&save)
        .migrations
        .iter()
        .any(|m| m.from == 6 && m.to == 7));
    // Nothing moved since: repoint is a no-op.
    assert!(repoint_books(&save, &root, false).unwrap().is_empty());
    // A later tidy renames the folder: the save follows on the next start.
    fs::create_dir_all(root.join(".talkdnd")).unwrap();
    fs::write(
        root.join(crate::library::MOVES_FILE),
        "moves:\n- from: Adventures/keys-from-the-golden-vault/\n  to: Adventures/golden-vault/\n",
    )
    .unwrap();
    assert_eq!(crate::library::load_moves(&root).len(), 1);
    let lines = repoint_books(&save, &root, true).unwrap();
    assert!(lines[0].contains("combat/campaign.yaml"), "{lines:?}");
    let lines = repoint_books(&save, &root, false).unwrap();
    assert!(lines.iter().any(|l| l.contains("备份")), "{lines:?}");
    assert!(fs::read_to_string(save.join("combat/campaign.yaml"))
        .unwrap()
        .contains("Adventures/golden-vault/combat"));
    assert!(repoint_books(&save, &root, false).unwrap().is_empty());
    let _ = fs::remove_dir_all(&root);
}

fn v7_save(root: &Path, slot: &str) -> PathBuf {
    let save = root.join("Saves").join(slot);
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::write(save.join("Sessions/2030-06-01-session-00.md"), "# log\n").unwrap();
    fs::write(
        save.join("save-meta.yaml"),
        "schema: 7\ntool: 0.11.0\ndeviation: {scope: 0, ratio: null}\nsettings: {dice_display: false}\nmigrations: []\n",
    )
    .unwrap();
    save
}

#[test]
fn migrates_a_v7_save_with_default_style_backup_and_log() {
    let root = root("v7");
    let save = v7_save(&root, "2030-06-01-01");

    let dry = ensure(&save, &root, true).unwrap();
    assert_eq!((dry.from, dry.to), (7, CHAIN_SCHEMA));
    assert!(dry.style_default);
    assert!(!path(&save).is_file() || meta(&save).schema == 7);
    assert!(!root.join("Saves").join(BACKUP_DIR).exists());

    let report = ensure(&save, &root, false).unwrap();
    assert_eq!((report.from, report.to), (7, CHAIN_SCHEMA));
    assert!(report.style_default);
    assert!(report
        .backup
        .as_deref()
        .is_some_and(|b| b.starts_with("Saves/_backups/")));
    let m = meta(&save);
    assert_eq!(m.schema, CHAIN_SCHEMA);
    // The rest of settings is untouched by the schema bump.
    assert!(!m.settings.dice_display);
    // The style fields arrive with the contract defaults.
    assert_eq!(m.settings.style, Style::default());
    // The automation categories arrive with the charter defaults.
    assert_eq!(m.settings.automation, Automation::default());
    assert!(m.migrations.iter().any(|x| x.from == 7 && x.to == 8));
    assert!(m.migrations.iter().any(|x| x.from == 8 && x.to == 9));
    assert!(
        report
            .lines()
            .iter()
            .any(|l| l.contains("narration=standard")),
        "{:?}",
        report.lines()
    );

    // Whole-save backup taken before the write: the copy still says 7,
    // which is the documented restore path.
    let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    let backup_meta = fs::read_to_string(backups[0].join("save-meta.yaml")).unwrap();
    assert!(backup_meta.contains("schema: 7"), "{backup_meta}");

    // The backup path and the style default are written to the log.
    let log = fs::read_to_string(save.join("Sessions/2030-06-01-session-00.md")).unwrap();
    assert!(log.contains(&format!("schema 7→{CHAIN_SCHEMA}")), "{log}");
    assert!(log.contains("Saves/_backups/"), "{log}");
    assert!(log.contains("桌面风格默认"), "{log}");
    assert!(log.contains("自动化设置默认"), "{log}");
    assert!(combat_sim::integrity::changes(&save).unwrap().is_empty());

    // Idempotent: a second run changes nothing.
    let snap = combat_sim::integrity::snapshot(&save);
    let again = ensure(&save, &root, false).unwrap();
    assert!(again.already_current());
    assert_eq!(snap, combat_sim::integrity::snapshot(&save));
    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn a_failed_meta_write_leaves_the_old_save_intact() {
    use std::os::unix::fs::PermissionsExt;
    let root = root("failwrite");
    let save = v7_save(&root, "2030-06-02-01");
    // A read-only save folder makes the atomic write of save-meta.yaml
    // fail; nothing else in a 7→9 migration writes inside the save.
    fs::set_permissions(&save, fs::Permissions::from_mode(0o555)).unwrap();
    let err = ensure(&save, &root, false).unwrap_err();
    fs::set_permissions(&save, fs::Permissions::from_mode(0o755)).unwrap();
    let msg = err.to_string();
    assert!(msg.contains("save-meta.yaml"), "{msg}");
    // No half-migrated save-meta.yaml: the old schema still loads.
    assert_eq!(meta(&save).schema, 7);
    assert_eq!(meta(&save).settings.style, Style::default());
    // And the old save is still usable: the retry migrates normally.
    let report = ensure(&save, &root, false).unwrap();
    assert_eq!((report.from, report.to), (7, CHAIN_SCHEMA));
    assert_eq!(meta(&save).schema, CHAIN_SCHEMA);
    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn a_failed_v8_to_v9_write_leaves_old_meta_and_the_backup() {
    use std::os::unix::fs::PermissionsExt;
    let root = root("failwrite8");
    let save = root.join("Saves/2030-06-03-01");
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::write(save.join("Sessions/s.md"), "# log\n").unwrap();
    fs::write(
        save.join("save-meta.yaml"),
        "schema: 8\ntool: 1.2.0\ndeviation: {scope: 0, ratio: null}\nsettings:\n  dice_display: false\n  style:\n    narration: short\n    detail: standard\n    pace: standard\n    npc_voice: distinct\n    options: 2-4\nmigrations: []\n",
    )
    .unwrap();
    fs::set_permissions(&save, fs::Permissions::from_mode(0o555)).unwrap();
    let err = ensure(&save, &root, false).unwrap_err();
    fs::set_permissions(&save, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(err.to_string().contains("save-meta.yaml"), "{err}");
    // The save-meta write never landed, so the schema-8 file and its
    // dice/style settings still load; the pre-migration backup exists.
    let m = meta(&save);
    assert_eq!(m.schema, 8);
    assert!(!m.settings.dice_display);
    assert_eq!(m.settings.style.narration, "short");
    assert_eq!(m.settings.automation, Automation::default());
    let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
    let backup_meta = fs::read_to_string(backups[0].join("save-meta.yaml")).unwrap();
    assert!(backup_meta.contains("schema: 8"), "{backup_meta}");
    // Retry on the repaired save completes the migration.
    let report = ensure(&save, &root, false).unwrap();
    assert_eq!((report.from, report.to), (8, CHAIN_SCHEMA));
    assert_eq!(meta(&save).schema, CHAIN_SCHEMA);
    let _ = fs::remove_dir_all(&root);
}

fn backups(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(root.join("Saves").join(BACKUP_DIR)) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd.map(|e| e.unwrap().path()).collect();
    v.sort();
    v
}

/// Runtime control files are not user data: the pre-migration backup must
/// not carry them, while ordinary files and nested directories still are
/// copied. Only the save root is excluded; a nested file that merely
/// shares a control file's name is user data.
#[test]
fn the_migration_backup_excludes_runtime_control_files() {
    let root = root("backup-control");
    let save = v7_save(&root, "2030-06-04-01");
    fs::create_dir_all(save.join("combat/nested")).unwrap();
    fs::write(save.join("combat/nested/state.txt"), "keep\n").unwrap();
    let nested = [
        ("combat/nested/.talkdnd.lock", "nested checkpoint lock\n"),
        (
            "combat/nested/.talkdnd.integrity.lock",
            "nested integrity lock\n",
        ),
        (
            "combat/nested/.talkdnd.advancement.lock",
            "nested advancement lock\n",
        ),
        (
            "combat/nested/.talkdnd.advancement.state",
            "nested advancement state\n",
        ),
    ];
    for (rel, bytes) in nested {
        fs::write(save.join(rel), bytes).unwrap();
    }
    // Checkpoint and integrity locks can stay planted bytes. Advancement
    // lock/state must be a real protocol: the migration log goes through
    // `save::append`, which refuses a protocol save unless SAVE is held.
    // Dummy advancement bytes cannot be opened.
    let planted = [
        (".talkdnd.lock", "checkpoint\n"),
        (".talkdnd.integrity.lock", "integrity\n"),
    ];
    for (name, bytes) in planted {
        fs::write(save.join(name), bytes).unwrap();
    }
    fs::create_dir_all(save.join(".cache")).unwrap();
    fs::write(save.join(".cache/digest.md"), "cache\n").unwrap();
    fs::write(save.join("digest.md"), "root digest\n").unwrap();
    fs::write(save.join("secret-terms.cache.json"), "{\"terms\":[]}\n").unwrap();
    fs::write(save.join("combat/nested/digest.md"), "nested digest\n").unwrap();
    fs::write(
        save.join("combat/nested/secret-terms.cache.json"),
        "nested cache\n",
    )
    .unwrap();
    fs::create_dir_all(save.join("checkpoints/user-cp")).unwrap();
    fs::write(
        save.join("checkpoints/user-cp/manifest.yaml"),
        "id: user-cp\n",
    )
    .unwrap();
    match crate::advancement_lock::init(&root, &save, &crate::advancement_lock::InitOptions::new())
    {
        Ok(_) => {}
        Err(err) if err.kind() == crate::advancement_lock::ErrorKind::StatePublishedNotDurable => {}
        Err(err) => panic!("init protocol: {err}"),
    }
    // Snapshot before `open`. Do not `fs::read` the advancement lock file
    // while SAVE is held: Windows mandatory locks return ERROR_LOCK_VIOLATION.
    let control = [
        (
            ".talkdnd.lock",
            fs::read(save.join(".talkdnd.lock")).unwrap(),
        ),
        (
            ".talkdnd.integrity.lock",
            fs::read(save.join(".talkdnd.integrity.lock")).unwrap(),
        ),
        (
            crate::advancement_lock::LOCK_FILE,
            fs::read(save.join(crate::advancement_lock::LOCK_FILE)).unwrap(),
        ),
        (
            crate::advancement_lock::STATE_FILE,
            fs::read(save.join(crate::advancement_lock::STATE_FILE)).unwrap(),
        ),
    ];
    let held =
        crate::advancement_lock::open(&root, &save, &crate::advancement_lock::OpenOptions::new())
            .unwrap();
    held.check_ordinary_write().unwrap();
    for (name, _) in &control {
        let meta = fs::symlink_metadata(save.join(name))
            .unwrap_or_else(|err| panic!("{name} disappeared while SAVE was held: {err}"));
        assert!(meta.is_file(), "{name} is no longer a regular file");
    }

    ensure(&save, &root, false).unwrap();

    let dirs = backups(&root);
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    let backup = &dirs[0];
    for (name, _) in &control {
        assert!(
            !backup.join(name).exists(),
            "{name} leaked into the migration backup"
        );
    }
    assert!(!backup.join(".cache").exists());
    assert!(
        !backup.join("digest.md").exists(),
        "root digest.md leaked into the migration backup"
    );
    assert!(
        !backup.join("secret-terms.cache.json").exists(),
        "root secret-terms.cache.json leaked into the migration backup"
    );
    for (rel, bytes) in nested {
        assert_eq!(
            fs::read(backup.join(rel)).unwrap(),
            bytes.as_bytes(),
            "{rel} is missing from the migration backup"
        );
    }
    assert_eq!(
        fs::read(backup.join("combat/nested/digest.md")).unwrap(),
        b"nested digest\n"
    );
    assert_eq!(
        fs::read(backup.join("combat/nested/secret-terms.cache.json")).unwrap(),
        b"nested cache\n"
    );
    assert_eq!(
        fs::read(backup.join("checkpoints/user-cp/manifest.yaml")).unwrap(),
        b"id: user-cp\n",
        "existing user backups (checkpoints/) must stay in the migration backup"
    );
    assert!(backup.join("combat/nested/state.txt").is_file());
    assert!(backup.join("Sessions/2030-06-01-session-00.md").is_file());
    drop(held);
    // The live control files are untouched by the backup.
    for (name, bytes) in &control {
        assert_eq!(fs::read(save.join(name)).unwrap(), *bytes, "{name} changed");
    }
    let _ = fs::remove_dir_all(&root);
}

/// `copy_tree` used to skip symlinks silently, so a backup could be
/// missing an entry and still be reported as complete. It must refuse
/// before the migration writes anything, naming the entry.
#[cfg(unix)]
#[test]
fn the_migration_backup_refuses_a_symlink_before_writing() {
    let root = root("backup-symlink");
    let save = v7_save(&root, "2030-06-04-02");
    let meta_before = fs::read(save.join("save-meta.yaml")).unwrap();
    let log = save.join("Sessions/2030-06-01-session-00.md");
    let log_before = fs::read(&log).unwrap();
    std::os::unix::fs::symlink("save-meta.yaml", save.join("handout-link.md")).unwrap();

    let err = ensure(&save, &root, false).unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("handout-link.md"), "{msg}");
    assert!(
        msg.contains("符号链接") || msg.contains("特殊文件"),
        "the refusal must name the entry type: {msg}"
    );
    // Nothing was written: the save is still at schema 7, byte for byte.
    assert_eq!(meta(&save).schema, 7);
    assert_eq!(fs::read(save.join("save-meta.yaml")).unwrap(), meta_before);
    assert_eq!(fs::read(&log).unwrap(), log_before);
    let _ = fs::remove_dir_all(&root);
}

/// Same contract for a FIFO: a non-regular, non-directory entry aborts
/// the backup instead of being dropped from it.
#[cfg(unix)]
#[test]
fn the_migration_backup_refuses_a_fifo_before_writing() {
    let root = root("backup-fifo");
    let save = v7_save(&root, "2030-06-04-03");
    let meta_before = fs::read(save.join("save-meta.yaml")).unwrap();
    let status = std::process::Command::new("mkfifo")
        .arg(save.join("pipe"))
        .status()
        .expect("mkfifo must be available on Unix test runners");
    assert!(status.success(), "mkfifo failed: {status}");

    let err = ensure(&save, &root, false).unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("pipe"), "{msg}");
    assert!(
        msg.contains("符号链接") || msg.contains("特殊文件"),
        "the refusal must name the entry type: {msg}"
    );
    assert_eq!(meta(&save).schema, 7);
    assert_eq!(fs::read(save.join("save-meta.yaml")).unwrap(), meta_before);
    let _ = fs::remove_dir_all(&root);
}

/// ADV-P1-1e: `write_meta` itself requires SAVE on a protocol save. Without
/// the lock it fails closed, leaves existing `save-meta.yaml` bytes
/// unchanged, and does not create lock/state or write probes. The same
/// write succeeds while SAVE is already held. A save without the protocol
/// keeps writing and does not auto-init.
#[test]
fn write_meta_on_a_protocol_save_requires_save_and_does_not_rewrite() {
    let root = root("write-meta-save");
    let save = root.join("Saves/slot");
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::write(save.join("Sessions/log.md"), "# log\n").unwrap();
    init(&save).unwrap();
    let meta_path = path(&save);
    match ::advancement_lock::init(&root, &save, &::advancement_lock::InitOptions::new()) {
        Ok(_) => {}
        Err(err) if err.kind() == ::advancement_lock::ErrorKind::StatePublishedNotDurable => {}
        Err(err) => panic!("init protocol: {err}"),
    }
    let lock_path = ::advancement_lock::lock_path(&save);
    let state_path = ::advancement_lock::state_path(&save);
    let before_meta = fs::read(&meta_path).unwrap();
    let before_lock = fs::read(&lock_path).unwrap();
    let before_state = fs::read(&state_path).unwrap();
    let names_before: BTreeSet<_> = fs::read_dir(&save)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();

    let mut changed = load(&save).unwrap().unwrap();
    changed.settings.dice_display = !changed.settings.dice_display;
    let err = write_meta(&save, &changed).unwrap_err();
    let text = format!("{err:#}");
    assert!(
        text.contains("协议违规") && text.contains("未写入任何目标文件"),
        "{text}"
    );
    assert_eq!(fs::read(&meta_path).unwrap(), before_meta);
    assert_eq!(fs::read(&lock_path).unwrap(), before_lock);
    assert_eq!(fs::read(&state_path).unwrap(), before_state);
    let names_after: BTreeSet<_> = fs::read_dir(&save)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names_after, names_before, "write_meta wrote a probe");

    let held =
        ::advancement_lock::open(&root, &save, &::advancement_lock::OpenOptions::new()).unwrap();
    held.check_ordinary_write().unwrap();
    let lock_meta = fs::symlink_metadata(&lock_path).unwrap();
    assert!(lock_meta.is_file());
    write_meta(&save, &changed).unwrap();
    drop(held);

    assert_ne!(fs::read(&meta_path).unwrap(), before_meta);
    assert_eq!(
        load(&save).unwrap().unwrap().settings.dice_display,
        changed.settings.dice_display
    );
    assert_eq!(fs::read(&lock_path).unwrap(), before_lock);
    assert_eq!(fs::read(&state_path).unwrap(), before_state);

    let plain = root.join("plain");
    fs::create_dir_all(&plain).unwrap();
    init(&plain).unwrap();
    assert!(path(&plain).is_file());
    assert!(!plain.join(::advancement_lock::LOCK_FILE).exists());
    assert!(!plain.join(::advancement_lock::STATE_FILE).exists());
    let mut plain_meta = load(&plain).unwrap().unwrap();
    plain_meta.settings.dice_display = false;
    write_meta(&plain, &plain_meta).unwrap();
    assert!(!load(&plain).unwrap().unwrap().settings.dice_display);
    assert!(!plain.join(::advancement_lock::LOCK_FILE).exists());
    assert!(!plain.join(::advancement_lock::STATE_FILE).exists());
    let _ = fs::remove_dir_all(&root);
}

/// Regression test for issue #154: `carry_dirty_flags`' manifest
/// read-modify-write runs under the integrity manifest lock and reads
/// the manifest inside it, so a concurrent tool process that commits
/// between `after_write`'s release and this lock keeps its fingerprint.
/// Writer B is injected (test-only fault hook) at exactly that point —
/// after the lock is taken, before the manifest is read. The hook first
/// proves the lock is held by opening a second handle on
/// `.talkdnd.integrity.lock` and asserting `try_lock()` returns
/// `WouldBlock`: without the lock this assertion fails instead of the
/// whole test silently passing on pre-lock code. B stands in for a real
/// writer that committed there — a real one reaches the same state
/// through the lock, but the hook must not re-acquire the lock the test
/// already holds, so its committed update is written with a raw manifest
/// read-modify-write. Before the lock existed, carry's store dropped B's
/// fingerprint (the first assertion below caught `progress.yaml`
/// regressing to its pre-B value).
#[test]
fn carry_dirty_flags_keeps_a_concurrent_writers_fingerprints() {
    let save = std::env::temp_dir().join(format!("talkdnd-carry-race-{}", std::process::id()));
    let _ = fs::remove_dir_all(&save);
    for d in ["Characters", "NPCs"] {
        fs::create_dir_all(save.join(d)).unwrap();
    }
    fs::write(save.join("progress.yaml"), "xp: {hero: 0}\n").unwrap();
    fs::write(save.join("NPCs/Gil.md"), "# Gil\n").unwrap();
    // Baseline manifest: both files at their current fingerprints.
    combat_sim::integrity::ensure(&save).unwrap();
    // The DM hand-edited Gil before the migration: the manifest keeps
    // the stale pre-edit fingerprint and Gil is flagged dirty.
    fs::write(save.join("NPCs/Gil.md"), "# Gil (hand-edited)\n").unwrap();
    let dirty: BTreeSet<String> = ["NPCs/Gil.md".to_string()].into_iter().collect();
    // The migration moves the file; carry_dirty_flags then moves the
    // stale fingerprint to the new path so the flag follows the file.
    fs::rename(save.join("NPCs/Gil.md"), save.join("Characters/Gil.md")).unwrap();
    let moved = vec![Move {
        from: "Gil.md".to_string(),
        to: "Gil.md".to_string(),
        sheet: None,
    }];

    const B_PROGRESS: &str = "xp: {hero: 50}\n";
    let b_save = save.clone();
    let writer_b = move || {
        // The hook runs with the integrity manifest lock held: a second
        // opener must be locked out. This is the assertion that fails on
        // pre-lock code (issue #154).
        let probe = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(b_save.join(combat_sim::integrity::LOCK))
            .unwrap();
        match probe.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => {}
            other => panic!(
                "the integrity manifest lock must be held at the hook point; try_lock returned {other:?}"
            ),
        }
        fs::write(b_save.join("progress.yaml"), B_PROGRESS).unwrap();
        let mut m = combat_sim::integrity::load(&b_save).unwrap().unwrap();
        m.files.insert(
            "progress.yaml".to_string(),
            combat_sim::integrity::fingerprint(B_PROGRESS.as_bytes()),
        );
        combat_sim::integrity::store(&b_save, &m).unwrap();
    };
    carry_dirty_flags_guarded(&save, &moved, &dirty, Some(&writer_b)).unwrap();

    // B's committed fingerprint survived the carry's store.
    let m = combat_sim::integrity::load(&save).unwrap().unwrap();
    assert_eq!(
        m.files.get("progress.yaml").map(String::as_str),
        Some(combat_sim::integrity::fingerprint(B_PROGRESS.as_bytes()).as_str()),
        "a concurrent writer's fingerprint was lost to carry_dirty_flags"
    );
    // The dirty flag followed the moved file under its new path, with
    // the stale pre-edit fingerprint (never laundered), and the old
    // entry is gone.
    assert!(!m.files.contains_key("NPCs/Gil.md"));
    assert!(m.files.contains_key("Characters/Gil.md"));
    assert_eq!(
        combat_sim::integrity::changes(&save).unwrap(),
        vec![combat_sim::integrity::Change::Modified(
            "Characters/Gil.md".into()
        )]
    );
    let _ = fs::remove_dir_all(&save);
}
