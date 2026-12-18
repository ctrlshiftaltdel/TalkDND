use super::*;
use crate::charsheet;
use serde_norway::Value;

fn save_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("talkdnd-prog-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("Characters")).unwrap();
    fs::create_dir_all(d.join("combat")).unwrap();
    fs::write(
        d.join("combat/campaign.yaml"),
        "party: [tess, quill]\nruleset: \"2014\"\n",
    )
    .unwrap();
    let sheet = |id: &str, name: &str, lvl: i32, extra: &str| {
        format!("# {name}\n\n- **等级**：fighter {lvl}\n\n```combat yaml\nid: {id}\nname: {name}\nkind: pc\nlevel: {lvl}\nhp: 30\nprof: 2\nabilities: {{str: 16, dex: 14, con: 14, int: 10, wis: 12, cha: 8}}\nsaves: {{str: 5, con: 4}}\nskills: {{athletics: 5, stealth: 6, insight: 1}}\nresources:\n  hit-dice: {{max: {lvl}, recharge: long, die: 10}}\nattacks:\n  - {{id: blade, name: Blade, kind: melee, ability: str, to_hit: 5, damage: [{{dice: \"1d8+3\", type: slashing}}], reach: 5}}\nnotes: \"fighter {lvl}. synthetic\"\n{extra}```\n")
    };
    fs::write(d.join("Characters/Tess.md"), sheet("tess", "Tess", 4, "")).unwrap();
    fs::write(
        d.join("Characters/Quill.md"),
        sheet("quill", "Quill", 1, ""),
    )
    .unwrap();
    d
}

#[test]
fn xp_table_and_coins() {
    assert_eq!(level_for_xp(0), 1);
    assert_eq!(level_for_xp(299), 1);
    assert_eq!(level_for_xp(300), 2);
    assert_eq!(level_for_xp(400000), 20);
    assert_eq!(prof_for_level(4), 2);
    assert_eq!(prof_for_level(5), 3);
    assert_eq!(prof_for_level(17), 6);
    assert_eq!(coins(12345), "123 gp 4 sp 5 cp");
    assert_eq!(coins(0), "0 cp");
    assert_eq!(to_cp(1, 2, 1, 3, 4), 1000 + 200 + 50 + 30 + 4);
}

#[test]
fn xp_split_and_level_up_with_proficiency_bump() {
    let d = save_dir("lv");
    let aw = |amount, reason| Award {
        amount: Some(amount),
        difficulty: None,
        category: "quest",
        to: "all",
        reason,
        again: false,
    };
    let lines = xp_add(&d, &aw(13001, "test")).unwrap();
    assert!(lines[0].starts_with("tess: +6500 → 6500 XP"), "{lines:?}");
    assert!(lines[0].contains("crossed the level 5 threshold"));
    // Quill (level 1) is capped one level ahead: level 2 at most (899).
    assert!(lines[1].starts_with("quill: +899 → 899"), "{lines:?}");
    assert!(lines[1].contains("5601 XP withheld"));
    assert!(lines.iter().any(|l| l.contains("1 XP left over")));
    assert!(xp_add(&d, &aw(10, " TEST ")).is_err(), "double award");
    let mut rng = combat_sim::dice::seeded_rng(1);
    let r = level_up(&d, &d, "Tess", "avg", None, None, &mut rng, true).unwrap();
    assert!(r.lines[0].contains("HP 30 → 38"), "{:?}", r.lines);
    let t = fs::read_to_string(d.join("Characters/Tess.md")).unwrap();
    for want in [
        "level: 5",
        "hp: 38",
        "prof: 3",
        "saves: {str: 6, con: 5}",
        "skills: {athletics: 6, stealth: 8, insight: 1}",
        "to_hit: 6",
        "max: 5,",
        "fighter 5.",
        "## 升级记录",
    ] {
        assert!(t.contains(want), "missing {want}:\n{t}");
    }
    // XP gate: Quill has 6500 too, Tess now needs 14000 for level 6.
    assert!(level_up(&d, &d, "tess", "avg", None, None, &mut rng, true).is_err());
    assert!(level_up(&d, &d, "tess", "11", None, Some("x"), &mut rng, true).is_err());
    // Milestone: level 6, XP raised to the 14000 threshold, logged once.
    let r = level_up(
        &d,
        &d,
        "tess",
        "avg",
        None,
        Some("Vault opened"),
        &mut rng,
        true,
    )
    .unwrap();
    assert!(
        r.lines.iter().any(|l| l.contains("XP 6500 → 14000")),
        "{:?}",
        r.lines
    );
    assert!(r.lines.iter().any(|l| l.contains("long rest")));
    let p = Progress::load(&d).unwrap();
    assert_eq!(p.xp["tess"], 14000);
    assert_eq!(p.xp_log.last().unwrap().level, Some(6));
    assert!(level_up(
        &d,
        &d,
        "tess",
        "avg",
        None,
        Some("vault  opened"),
        &mut rng,
        true
    )
    .is_err());
    assert!(level_up(&d, &d, "tess", "avg", None, Some(" "), &mut rng, true).is_err());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn difficulty_tables_track_and_old_ledger() {
    assert_eq!(difficulty_xp("2014", "hard", 3).unwrap(), 225);
    assert_eq!(difficulty_xp("2014", "deadly", 20).unwrap(), 12700);
    assert_eq!(difficulty_xp("2014", "moderate", 1).unwrap(), 50);
    assert_eq!(difficulty_xp("2024", "moderate", 3).unwrap(), 225);
    assert_eq!(difficulty_xp("2024", "high", 20).unwrap(), 22000);
    assert_eq!(difficulty_xp("2024", "deadly", 1).unwrap(), 100);
    assert!(difficulty_xp("2024", "brutal", 1).is_err());
    let t = builtin_track("../Adventures/keys-from-the-golden-vault/combat");
    assert_eq!(t.len(), 13);
    assert_eq!((t[1].name.as_str(), t[1].level), ("The Stygian Gambit", 2));
    // 0.1.6 ledger (no xp_log) still loads.
    let d = save_dir("old");
    fs::write(d.join(FILE), "xp: {tess: 100}\npurses: {}\n").unwrap();
    let p = Progress::load(&d).unwrap();
    assert_eq!(p.xp["tess"], 100);
    assert!(p.xp_log.is_empty());
    // --difficulty: 2014 save, Tess L4 hard 375 + Quill L1 hard 75 = 450, 225 each.
    let lines = xp_add(
        &d,
        &Award {
            amount: None,
            difficulty: Some("hard"),
            category: "noncombat",
            to: "all",
            reason: "baron negotiation",
            again: false,
        },
    )
    .unwrap();
    assert!(lines[0].starts_with("tess: +225 → 325"), "{lines:?}");
    assert!(xp_add(
        &d,
        &Award {
            amount: Some(5),
            difficulty: None,
            category: "milestone-major",
            to: "all",
            reason: "x",
            again: false,
        },
    )
    .is_err());
    fs::write(
        d.join("combat/campaign.yaml"),
        "party: [tess, quill]\nruleset: \"2014\"\nadventures: [../../../Adventures/keys-from-the-golden-vault/combat]\n",
    )
    .unwrap();
    let show = xp_show(&d).unwrap().join("\n");
    assert!(show.contains("L2  The Stygian Gambit"), "{show}");
    assert!(show.contains("L1  The Murkmire Malevolence  ← party level"));
    assert!(show.contains("before \"The Stygian Gambit\""));
    let p = Progress::load(&d).unwrap();
    assert_eq!(p.xp_log[0].difficulty.as_deref(), Some("hard"));
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn loot_add_give_split_spend() {
    let d = save_dir("loot");
    loot(
        &d,
        LootOp::Add {
            to: "party",
            cp: to_cp(0, 21, 0, 0, 1),
            items: &["rope".into()],
        },
        None,
    )
    .unwrap();
    loot(
        &d,
        LootOp::Give {
            from: "party",
            to: "quill",
            cp: 100,
            items: &["rope".into()],
        },
        None,
    )
    .unwrap();
    loot(&d, LootOp::Split, None).unwrap();
    let p = Progress::load(&d).unwrap();
    assert_eq!(p.purses["party"].cp, 1);
    assert_eq!(p.purses["tess"].cp, 1000);
    assert_eq!(p.purses["quill"].cp, 1100);
    assert_eq!(p.purses["quill"].items, vec!["rope".to_string()]);
    assert!(loot(
        &d,
        LootOp::Spend {
            from: "tess",
            cp: 1001,
            items: &[]
        },
        None
    )
    .is_err());
    assert!(loot(
        &d,
        LootOp::Spend {
            from: "tess",
            cp: 0,
            items: &["rope".into()]
        },
        None
    )
    .is_err());
    loot(
        &d,
        LootOp::Spend {
            from: "quill",
            cp: 100,
            items: &["rope".into()],
        },
        None,
    )
    .unwrap();
    assert!(Progress::load(&d).unwrap().purses["quill"].items.is_empty());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn level_up_regenerates_class_resources_and_spellcasting() {
    for structured in [false, true] {
        let d = std::env::temp_dir().join(format!(
            "talkdnd-lvres-{}-{}",
            u8::from(structured),
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Characters")).unwrap();
        fs::create_dir_all(d.join("combat")).unwrap();
        fs::write(
            d.join("combat/campaign.yaml"),
            "party: [wiz]\nruleset: \"2014\"\n",
        )
        .unwrap();
        let block = "id: wiz\nname: Wiz\nkind: pc\nside: party\nlevel: 4\nhp: 20\nprof: 2\nabilities: {str: 8, dex: 14, con: 12, int: 16, wis: 12, cha: 10}\nresources:\n  hit-dice: {max: 4, recharge: long, die: 6}\n  spell-slot-1: {max: 4, recharge: long}\n  spell-slot-2: {max: 3, recharge: long}\nnotes: \"wizard 4. synthetic\"\n";
        let body = "# Wiz\n\n- **等级**：wizard 4\n";
        let md = format!("{body}\n```combat yaml\n{block}```\n");
        fs::write(d.join("Characters/Wiz.md"), &md).unwrap();
        if structured {
            fs::create_dir_all(d.join("sheets")).unwrap();
            let cf = charsheet::CharFile {
                version: 1,
                id: "wiz".into(),
                name: "Wiz".into(),
                file: "Characters/Wiz.md".into(),
                ruleset: "2014".into(),
                body_md: body.trim_end().to_string(),
                tail_md: "## 升级记录\n\n- old record".into(),
                notes: vec!["keep this note".into()],
                inventory: vec![charsheet::Item {
                    name: "spellbook".into(),
                    qty: 1,
                    ..Default::default()
                }],
                combat: serde_norway::from_str(block).unwrap(),
                ..Default::default()
            };
            charsheet::store(&d, &cf).unwrap();
            fs::write(
                d.join("combat/party-state.yaml"),
                "members:\n  wiz:\n    name: Wiz\n    hp: 20\n    max_hp: 20\n    resources:\n      spell-slot-1: {current: 1, max: 4, recharge: long}\n",
            )
            .unwrap();
        }
        let mut rng = combat_sim::dice::seeded_rng(1);
        level_up(
            &d,
            &d,
            "Wiz",
            "avg",
            None,
            Some("wizard test"),
            &mut rng,
            true,
        )
        .unwrap();

        let block: Value = if structured {
            let cf: charsheet::CharFile =
                serde_norway::from_str(&fs::read_to_string(d.join("sheets/wiz.yaml")).unwrap())
                    .unwrap();
            assert_eq!(cf.notes, vec!["keep this note"]);
            assert!(cf.inventory.iter().any(|item| item.name == "spellbook"));
            assert!(cf.tail_md.contains("old record"));
            assert!(cf.tail_md.contains("升到 5 级"));
            let ps =
                combat_sim::party::PartyState::load(&d.join("combat/party-state.yaml")).unwrap();
            assert_eq!(ps.members["wiz"].resources["spell-slot-1"].current, 1);
            assert_eq!(ps.members["wiz"].resources["spell-slot-3"].max, 2);
            cf.combat
        } else {
            let text = fs::read_to_string(d.join("Characters/Wiz.md")).unwrap();
            let (b0, b1) = block_bounds(&text).unwrap();
            serde_norway::from_str(&text[b0..b1]).unwrap()
        };
        for (slot, max) in [
            ("spell-slot-1", 4),
            ("spell-slot-2", 3),
            ("spell-slot-3", 2),
        ] {
            assert_eq!(
                block["resources"][slot]["max"].as_i64(),
                Some(max),
                "{slot} for structured={structured}"
            );
        }
        assert_eq!(
            block["spellcasting"]["attack"].as_i64(),
            Some(6),
            "int +3 and prof +3"
        );
        assert_eq!(block["spellcasting"]["dc"].as_i64(), Some(14));
        let _ = fs::remove_dir_all(&d);
    }
}

#[test]
fn bad_sheet_levels_error_instead_of_panicking() {
    for bad in ["-1", "0", "25"] {
        let d = save_dir(&format!("badlevel{bad}"));
        let sheet = d.join("Characters/Tess.md");
        let text = fs::read_to_string(&sheet)
            .unwrap()
            .replace("level: 4", &format!("level: {bad}"));
        fs::write(&sheet, text).unwrap();
        let mut rng = combat_sim::dice::seeded_rng(1);
        assert!(
            level_up(&d, &d, "Tess", "avg", None, None, &mut rng, true).is_err(),
            "level {bad}"
        );
        let aw = Award {
            amount: Some(10),
            difficulty: None,
            category: "quest",
            to: "tess",
            reason: "bad level",
            again: false,
        };
        assert!(xp_add(&d, &aw).is_err(), "level {bad}");
        let _ = fs::remove_dir_all(&d);
    }
}

#[test]
fn newer_progress_schema_is_refused_and_store_writes_version_one() {
    let d = save_dir("schema");
    let p = Progress::path(&d);
    fs::write(&p, "version: 99\nxp: {tess: 0}\n").unwrap();
    let err = Progress::load(&d).unwrap_err().to_string();
    assert!(err.contains("progress.yaml") && err.contains("99"), "{err}");
    let mut progress = Progress::default();
    progress.xp.insert("tess".into(), 50);
    progress.store(&d).unwrap();
    let text = fs::read_to_string(&p).unwrap();
    assert!(text.contains("version: 1"), "{text}");
    assert_eq!(Progress::load(&d).unwrap().xp["tess"], 50);
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn level_up_subclass_hint_points_to_char_set_subclass() {
    let d = std::env::temp_dir().join(format!("talkdnd-lvsub-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("Characters")).unwrap();
    fs::create_dir_all(d.join("combat")).unwrap();
    fs::write(
        d.join("combat/campaign.yaml"),
        "party: [wiz]\nruleset: \"2014\"\n",
    )
    .unwrap();
    let block = "id: wiz\nname: Wiz\nkind: pc\nlevel: 1\nhp: 6\nprof: 2\nabilities: {str: 8, dex: 14, con: 12, int: 16, wis: 12, cha: 10}\nresources:\n  hit-dice: {max: 1, recharge: long, die: 6}\nnotes: \"wizard 1. synthetic\"\n";
    let md = format!("# Wiz\n\n- **等级**：wizard 1\n\n```combat yaml\n{block}```\n");
    fs::write(d.join("Characters/Wiz.md"), md).unwrap();
    let mut rng = combat_sim::dice::seeded_rng(1);
    let r = level_up(
        &d,
        &d,
        "Wiz",
        "avg",
        None,
        Some("subclass test"),
        &mut rng,
        true,
    )
    .unwrap();
    assert!(
        r.lines
            .iter()
            .any(|l| l.contains("talkdnd char wiz set subclass <id>")),
        "{:?}",
        r.lines
    );
    assert!(
        !r.lines.iter().any(|l| l.contains("talkdnd options")),
        "{:?}",
        r.lines
    );
    let set_out = charsheet::run(
        &d,
        "wiz",
        charsheet::Op::Set {
            field: "subclass".into(),
            value: vec!["evocation".into()],
            class: None,
            option: None,
            no_gold: false,
            no_items: false,
        },
        &mut rng,
    )
    .unwrap();
    assert!(
        set_out.iter().any(|l| l.contains("子职 evocation")),
        "{set_out:?}"
    );
    let rendered = fs::read_to_string(d.join("Characters/Wiz.md")).unwrap();
    assert!(rendered.contains("- **子职**：evocation"), "{rendered}");
    let _ = fs::remove_dir_all(&d);
}
