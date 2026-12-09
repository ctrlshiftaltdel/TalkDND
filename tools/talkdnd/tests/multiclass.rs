//! Multiclassing M1 + M2 integration tests:
//! - Edition-specific ECL rounding (2014 floor vs 2024 ceil for half-casters)
//! - RAW ability prerequisites (existing & target class) + DM override audit
//! - Per-card CharFile.version = 2 isolation & storage invariant validation
//! - Mixed Hit Dice pools: short rest `--die dN`, 2014 half-total vs 2024 full long rest
//! - Per-class `set subclass --class <id>`
//! - M2 `spells_by_class`, Warlock `pact-slot` separation, and `optional_rules.spell_points`
//! - Schema-11 advancement preview fail-closed on multiclass sheets

use combat_sim::dice::seeded_rng;
use combat_sim::party::PartyState;
use std::fs;
use std::path::{Path, PathBuf};
use talkdnd::{charsheet, classdata, progress};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn make_save(tag: &str, edition: &str, sheet_id: &str, sheet_md: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("talkdnd-mc-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let dir = base.join("Saves").join("slot1");
    for sub in ["Characters", "Sessions", "combat", "sheets"] {
        fs::create_dir_all(dir.join(sub)).unwrap();
    }
    fs::write(base.join("AGENTS.md"), "synthetic play root\n").unwrap();
    let ruleset_label = if edition == "2024" {
        "5.5e-srd"
    } else {
        "5e-srd"
    };
    fs::write(
        dir.join("save-meta.yaml"),
        format!("schema: 10\nruleset: {ruleset_label}\n"),
    )
    .unwrap();
    fs::write(
        dir.join("combat/campaign.yaml"),
        format!("name: Fixture\nparty: [{sheet_id}]\nruleset: \"{ruleset_label}\"\nstate_dir: .\n"),
    )
    .unwrap();
    fs::write(dir.join("Sessions/s1.md"), "# Session 1\n").unwrap();
    fs::write(dir.join(format!("Characters/{sheet_id}.md")), sheet_md).unwrap();
    dir
}

fn fighter_sheet(id: &str, level: i32, str_score: i32, dex_score: i32, int_score: i32) -> String {
    format!(
        "# Hero\n\n- **等级**：fighter {level}\n\n```combat yaml\nid: {id}\nname: Hero\nkind: pc\nside: party\nlevel: {level}\nac: 16\nhp: 28\nprof: 2\nabilities: {{str: {str_score}, dex: {dex_score}, con: 14, int: {int_score}, wis: 10, cha: 10}}\nsaves: {{str: 5, con: 4}}\nresources:\n  hit-dice: {{max: {level}, recharge: long, die: 10}}\nnotes: \"fighter {level}. synthetic\"\n```\n"
    )
}

#[test]
fn edition_specific_ecl_rounding_2014_vs_2024() {
    let book14 = classdata::Book::srd("2014");
    let book24 = classdata::Book::srd("2024");
    let classes = vec![("paladin".to_string(), 3), ("wizard".to_string(), 2)];

    let (ecl14, slots14) = classdata::multiclass_slots(&classes, &book14, "2014");
    assert_eq!(ecl14, 3, "2014: floor(3/2) + 2 = 3");
    assert_eq!(slots14, vec![4, 2]);

    let (ecl24, slots24) = classdata::multiclass_slots(&classes, &book24, "2024");
    assert_eq!(ecl24, 4, "2024 SRD 5.2.1: ceil(3/2) + 2 = 4");
    assert_eq!(slots24, vec![4, 3]);
}

#[test]
fn raw_prereq_enforced_and_dm_override_audited() {
    let root = repo_root();
    // Fighter with STR 16, INT 10 cannot multiclass into Wizard (needs INT 13) without override.
    let d = make_save(
        "prereq",
        "2014",
        "hero",
        &fighter_sheet("hero", 3, 16, 12, 10),
    );
    let mut rng = seeded_rng(1);

    let err = progress::level_up_with_opts(
        &d,
        &root,
        "hero",
        "avg",
        Some("wizard"),
        Some("arcane training"),
        None,
        &mut rng,
        true,
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("wizard") && err.contains("--ignore-prereq"),
        "{err}"
    );
    // Sheet was not mutated into multiclass.
    assert!(!charsheet::path(&d, "hero").is_file());

    // Existing class prereq also enforced: STR 10, DEX 10, INT 16 cannot leave Fighter!
    let d2 = make_save(
        "prereq-existing",
        "2014",
        "hero",
        &fighter_sheet("hero", 3, 10, 10, 16),
    );
    let err2 = progress::level_up_with_opts(
        &d2,
        &root,
        "hero",
        "avg",
        Some("wizard"),
        Some("arcane training"),
        None,
        &mut rng,
        true,
    )
    .unwrap_err()
    .to_string();
    assert!(err2.contains("现有职业 fighter"), "{err2}");
    let _ = fs::remove_dir_all(&d2);

    // Explicit DM override succeeds and audits output, tail_md, and session log.
    let res = progress::level_up_with_opts(
        &d,
        &root,
        "hero",
        "avg",
        Some("wizard"),
        Some("arcane training"),
        Some("桌规豁免：学徒背景"),
        &mut rng,
        true,
    )
    .unwrap();
    let out = res.lines.join("\n");
    assert!(out.contains("DM 桌规豁免兼职属性前置"), "{out}");
    assert!(out.contains("桌规豁免：学徒背景"), "{out}");

    // Stored CharFile is version = 2 with 2 classes.
    let raw = fs::read_to_string(charsheet::path(&d, "hero")).unwrap();
    let cf: charsheet::CharFile = serde_norway::from_str(&raw).unwrap();
    assert_eq!(cf.version, 2);
    assert_eq!(cf.classes.len(), 2);
    assert_eq!(cf.classes[0].id, "fighter");
    assert_eq!(cf.classes[0].level, 3);
    assert_eq!(cf.classes[1].id, "wizard");
    assert_eq!(cf.classes[1].level, 1);
    assert!(cf.tail_md.contains("桌规豁免：学徒背景"), "{}", cf.tail_md);

    let session_log = fs::read_to_string(d.join("Sessions/s1.md")).unwrap();
    assert!(session_log.contains("桌规豁免：学徒背景"), "{session_log}");

    // Corrupted version=1 multiclass file must fail closed on load.
    let bad_yaml = raw.replacen("version: 2", "version: 1", 1);
    fs::write(charsheet::path(&d, "hero"), bad_yaml).unwrap();
    let book = classdata::Book::srd("2014");
    let load_err = charsheet::load(&d, "hero", &book).unwrap_err().to_string();
    assert!(load_err.contains("version"), "{load_err}");

    let _ = fs::remove_dir_all(&d);
}

#[test]
fn mixed_hit_dice_short_rest_and_edition_long_rest() {
    let root = repo_root();
    for edition in ["2014", "2024"] {
        let d = make_save(
            &format!("hd-{edition}"),
            edition,
            "hero",
            &fighter_sheet("hero", 3, 16, 12, 14),
        );
        let mut rng = seeded_rng(42);

        // Fighter 3 -> Fighter 3 / Wizard 1 -> Fighter 3 / Wizard 2 (3d10 + 2d6).
        progress::level_up_with_opts(
            &d,
            &root,
            "hero",
            "avg",
            Some("wizard"),
            Some("step 1"),
            None,
            &mut rng,
            true,
        )
        .unwrap();
        progress::level_up_with_opts(
            &d,
            &root,
            "hero",
            "avg",
            Some("wizard"),
            Some("step 2"),
            None,
            &mut rng,
            true,
        )
        .unwrap();

        // Take 15 damage so short rest can spend Hit Dice.
        charsheet::run_with_seed(
            &d,
            "hero",
            charsheet::Op::Damage { amount: 15 },
            &mut rng,
            true,
        )
        .unwrap();

        // Ambiguous short rest without --die must fail cleanly.
        let err = charsheet::run_with_seed(
            &d,
            "hero",
            charsheet::Op::Rest {
                kind: "short".into(),
                hd: 1,
                die: None,
                food_and_water: false,
                consume_supplies: false,
            },
            &mut rng,
            true,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("--die"), "{err}");

        // Spend 1 d10 via --die d10.
        let short_out = charsheet::run_with_seed(
            &d,
            "hero",
            charsheet::Op::Rest {
                kind: "short".into(),
                hd: 1,
                die: Some("d10".into()),
                food_and_water: false,
                consume_supplies: false,
            },
            &mut rng,
            true,
        )
        .unwrap()
        .join("\n");
        assert!(short_out.contains("d10"), "{short_out}");

        // Drain both Hit Dice pools completely, then take a long rest.
        let ps_path = d.join("combat/party-state.yaml");
        let mut ps = PartyState::load(&ps_path).unwrap();
        let m = ps.members.get_mut("hero").unwrap();
        assert_eq!(m.resources["hit-dice-d10"].current, 2);
        assert_eq!(m.resources["hit-dice-d10"].max, 3);
        assert_eq!(m.resources["hit-dice-d6"].max, 2);
        m.resources.get_mut("hit-dice-d10").unwrap().current = 0;
        m.resources.get_mut("hit-dice-d6").unwrap().current = 0;
        ps.save(&ps_path).unwrap();

        charsheet::run_with_seed(
            &d,
            "hero",
            charsheet::Op::Rest {
                kind: "long".into(),
                hd: 0,
                die: None,
                food_and_water: true,
                consume_supplies: false,
            },
            &mut rng,
            true,
        )
        .unwrap();

        let ps_after = PartyState::load(&ps_path).unwrap();
        let m_after = &ps_after.members["hero"];
        if edition == "2014" {
            // Total max = 5 -> floor(5/2) = 2 regained, largest die (d10) first.
            assert_eq!(m_after.resources["hit-dice-d10"].current, 2);
            assert_eq!(m_after.resources["hit-dice-d6"].current, 0);
        } else {
            // 2024 regains all Hit Dice.
            assert_eq!(m_after.resources["hit-dice-d10"].current, 3);
            assert_eq!(m_after.resources["hit-dice-d6"].current, 2);
        }

        // Per-class subclass: without --class fails; with --class wizard succeeds.
        let sub_err = charsheet::run_with_seed(
            &d,
            "hero",
            charsheet::Op::Set {
                field: "subclass".into(),
                value: vec!["evocation".into()],
                class: None,
                option: None,
                no_gold: false,
                no_items: false,
            },
            &mut rng,
            true,
        )
        .unwrap_err()
        .to_string();
        assert!(sub_err.contains("--class"), "{sub_err}");

        charsheet::run_with_seed(
            &d,
            "hero",
            charsheet::Op::Set {
                field: "subclass".into(),
                value: vec!["evocation".into()],
                class: Some("wizard".into()),
                option: None,
                no_gold: false,
                no_items: false,
            },
            &mut rng,
            true,
        )
        .unwrap();
        let book = classdata::Book::srd(edition);
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert_eq!(cf.classes[0].subclass, None);
        assert_eq!(cf.classes[1].subclass.as_deref(), Some("evocation"));

        let _ = fs::remove_dir_all(&d);
    }
}

#[test]
fn multiclass_spells_by_class_warlock_pact_slot_and_spell_points() {
    let root = repo_root();
    let wiz_md = "# Aria\n\n- **等级**：wizard 2\n\n```combat yaml\nid: aria\nname: Aria\nkind: pc\nside: party\nlevel: 2\nac: 12\nhp: 14\nprof: 2\nabilities: {str: 8, dex: 14, con: 12, int: 16, wis: 14, cha: 14}\nsaves: {int: 5, wis: 4}\nresources:\n  hit-dice: {max: 2, recharge: long, die: 6}\n  spell-slot-1: {max: 3, recharge: long}\nnotes: \"wizard 2. synthetic\"\n```\n";
    let d = make_save("warlock-pact", "2014", "aria", wiz_md);
    let mut rng = seeded_rng(7);

    // Seed structured spells on single-class wizard first.
    let book = classdata::Book::srd("2014");
    let (mut cf, _) = charsheet::load(&d, "aria", &book).unwrap();
    cf.spells = Some(charsheet::SpellLists {
        version: 1,
        mode: "spellbook".into(),
        ability: "int".into(),
        book: vec!["magic-missile".into()],
        prepared: vec!["magic-missile".into()],
        ..Default::default()
    });
    let ps = charsheet::party(&d, &cf).unwrap();
    charsheet::commit(&d, &cf, &ps).unwrap();
    assert_eq!(
        serde_norway::from_str::<charsheet::CharFile>(
            &fs::read_to_string(charsheet::path(&d, "aria")).unwrap()
        )
        .unwrap()
        .version,
        1
    );

    // Multiclass into Warlock 1 -> Warlock 2.
    progress::level_up_with_opts(
        &d,
        &root,
        "aria",
        "avg",
        Some("warlock"),
        Some("pact 1"),
        None,
        &mut rng,
        true,
    )
    .unwrap();
    progress::level_up_with_opts(
        &d,
        &root,
        "aria",
        "avg",
        Some("warlock"),
        Some("pact 2"),
        None,
        &mut rng,
        true,
    )
    .unwrap();

    let (cf, _) = charsheet::load(&d, "aria", &book).unwrap();
    assert_eq!(cf.version, 2);
    assert!(cf.spells.is_none());
    assert!(cf.spells_by_class.contains_key("wizard"));
    assert!(cf.spells_by_class.contains_key("warlock"));
    // Standard spell slots stay in spell-slot-1 (wizard 2 -> 3 slots),
    // while Warlock Pact Magic is kept separate in pact-slot (max: 2, recharge: short).
    assert_eq!(
        cf.combat["resources"]["spell-slot-1"]["max"].as_i64(),
        Some(3)
    );
    assert_eq!(cf.combat["resources"]["pact-slot"]["max"].as_i64(), Some(2));
    assert_eq!(
        cf.combat["resources"]["pact-slot"]["recharge"].as_str(),
        Some("short")
    );

    // Ambiguous `learn` without --class fails closed on dual-caster.
    let err = charsheet::run_with_seed(
        &d,
        "aria",
        charsheet::Op::Learn {
            spell: "hex".into(),
            class: None,
        },
        &mut rng,
        true,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("--class"), "{err}");

    // `learn --class warlock` works.
    charsheet::run_with_seed(
        &d,
        "aria",
        charsheet::Op::Learn {
            spell: "charm-person".into(),
            class: Some("warlock".into()),
        },
        &mut rng,
        true,
    )
    .unwrap();

    // `spells` view shows both classes.
    let view = charsheet::run_with_seed(
        &d,
        "aria",
        charsheet::Op::Spells {
            json: false,
            class: None,
            cmd: None,
        },
        &mut rng,
        true,
    )
    .unwrap()
    .join("\n");
    assert!(
        view.contains("wizard") && view.contains("warlock") && view.contains("charm-person"),
        "{view}"
    );

    // Enable optional_rules.spell_points in save-meta.yaml and level up wizard -> spell-points + pact-slot coexist.
    fs::write(
        d.join("save-meta.yaml"),
        "schema: 10\nruleset: 5e-srd\nsettings:\n  optional_rules:\n    spell_points: true\n",
    )
    .unwrap();
    progress::level_up_with_opts(
        &d,
        &root,
        "aria",
        "avg",
        Some("wizard"),
        Some("wiz 3"),
        None,
        &mut rng,
        true,
    )
    .unwrap();
    let (cf_sp, _) = charsheet::load(&d, "aria", &book).unwrap();
    // Wizard 3 -> 4×L1 (8 pts) + 2×L2 (6 pts) = 14 spell points; pact-slot stays separate!
    assert_eq!(
        cf_sp.combat["resources"]["spell-points"]["max"].as_i64(),
        Some(14)
    );
    assert_eq!(
        cf_sp.combat["resources"]["pact-slot"]["max"].as_i64(),
        Some(2)
    );

    // Schema-11 D-protocol advancement preview must fail closed on multiclass sheets
    // (rejected by identity discovery / character_facts on version = 2).
    let preview_err = run_advancement_preview_check(&d, &root, "aria");
    assert!(
        preview_err.contains("multiclass")
            || preview_err.contains("兼职")
            || preview_err.contains("身份诊断"),
        "{preview_err}"
    );

    let _ = fs::remove_dir_all(&d);
}

fn run_advancement_preview_check(save_dir: &Path, root: &Path, who: &str) -> String {
    let play_root = save_dir.parent().unwrap().parent().unwrap();
    let slot = save_dir.file_name().unwrap().to_str().unwrap();
    let bin = env!("CARGO_BIN_EXE_talkdnd");
    let out = std::process::Command::new(bin)
        .current_dir(root)
        .args([
            "--root",
            play_root.to_str().unwrap(),
            "--save",
            slot,
            "advancement",
            "identity-preview",
            "--level-up",
            who,
        ])
        .output()
        .unwrap();
    assert!(!out.status.success(), "expected fail-closed refusal");
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}
