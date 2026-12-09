//! v1.15 class combat-feature grants: chargen data, level-up sync,
//! `char <who> features sync`, and preservation of hand-written refs.
//!
//! Synthetic saves only; the SRD class data is embedded in `talkdnd`.

use combat_sim::dice::seeded_rng;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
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
    let base = std::env::temp_dir().join(format!("talkdnd-fg-{tag}-{}", std::process::id()));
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

fn sheet(class: &str, level: i32, subclass: Option<&str>, tail: &str) -> String {
    let subclass_line = subclass.map(|s| format!("（{s}）")).unwrap_or_default();
    let abilities = "{str: 16, dex: 14, con: 12, int: 14, wis: 10, cha: 14}";
    format!(
        "# Hero\n\n- **等级**：{class} {level}{subclass_line}\n\n```combat yaml\nid: hero\nname: Hero\nkind: pc\nside: party\nlevel: {level}\nac: 14\nhp: 20\nprof: 2\nabilities: {abilities}\nresources:\n  hit-dice: {{max: {level}, recharge: long, die: 8}}\nnotes: \"{class} {level}. synthetic\"\n{tail}```\n"
    )
}

fn refs(cf: &charsheet::CharFile) -> Vec<(String, String, Option<String>)> {
    let mut out = Vec::new();
    for list in ["actions", "features"] {
        if let Some(serde_norway::Value::Sequence(entries)) = cf.combat.get(list) {
            for entry in entries {
                if let Some(reference) = entry.get("ref").and_then(|v| v.as_str()) {
                    let dice = entry
                        .get("params")
                        .and_then(|p| p.get("dice"))
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    out.push((list.to_string(), reference.to_string(), dice));
                }
            }
        }
    }
    out
}

fn ref_count(cf: &charsheet::CharFile, id: &str) -> usize {
    refs(cf)
        .iter()
        .filter(|(_, reference, _)| reference == id)
        .count()
}

fn dice_of(cf: &charsheet::CharFile, id: &str) -> Option<String> {
    refs(cf)
        .into_iter()
        .find(|(_, reference, _)| reference == id)
        .and_then(|(_, _, dice)| dice)
}

fn sheet_refs(cf: &charsheet::CharFile) -> Vec<(String, String)> {
    refs(cf)
        .into_iter()
        .map(|(list, reference, _)| (list, reference))
        .collect()
}

fn level_to(d: &Path, root: &Path, class: Option<&str>, start: i32, target: i32) -> Vec<String> {
    let mut lines = Vec::new();
    for level in (start + 1)..=target {
        let mut rng = seeded_rng(level as u64);
        let reason = format!("synthetic arc to level {level}");
        let r = progress::level_up_with_opts(
            d,
            root,
            "hero",
            "avg",
            class,
            Some(&reason),
            None,
            &mut rng,
            true,
        )
        .unwrap_or_else(|e| panic!("level-up to {level} failed: {e:#}"));
        lines.extend(r.lines);
    }
    lines
}

#[test]
fn rogue_level_up_grants_and_scales_sneak_attack_in_both_editions() {
    let root = repo_root();
    for edition in ["2014", "2024"] {
        let d = make_save(
            &format!("rogue-{edition}"),
            edition,
            "hero",
            &sheet("rogue", 1, None, ""),
        );
        let book = classdata::Book::srd(edition);
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        // A legacy sheets-made-before-v1.15 block starts without refs.
        assert_eq!(dice_of(&cf, "sneak-attack"), None, "{edition}");

        let lines = level_to(&d, &root, None, 1, 5);
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert_eq!(
            dice_of(&cf, "sneak-attack"),
            Some("3d6".into()),
            "{edition}"
        );
        assert_eq!(ref_count(&cf, "sneak-attack"), 1, "{edition}");
        assert!(
            refs(&cf).contains(&("actions".into(), "cunning-action".into(), None)),
            "{edition}: {:?}",
            refs(&cf)
        );
        assert!(
            refs(&cf).contains(&("actions".into(), "uncanny-dodge".into(), None)),
            "{edition}: {:?}",
            refs(&cf)
        );
        let output = lines.join("\n");
        assert!(
            output.contains("combat block: added actions ref cunning-action (rogue 2)"),
            "{edition}: {output}"
        );
        assert!(
            output.contains("combat block: sneak-attack dice 1d6 → 2d6"),
            "{edition}: {output}"
        );
        assert!(
            output.contains("combat block: sneak-attack dice 2d6 → 3d6"),
            "{edition}: {output}"
        );
        let _ = fs::remove_dir_all(&d);
    }
}

#[test]
fn fighter_extra_attack_refs_arrive_at_5_and_11_in_both_editions() {
    let root = repo_root();
    for edition in ["2014", "2024"] {
        let d = make_save(
            &format!("fighter-{edition}"),
            edition,
            "hero",
            &sheet("fighter", 1, None, ""),
        );
        level_to(&d, &root, None, 1, 11);
        let book = classdata::Book::srd(edition);
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert_eq!(ref_count(&cf, "extra-attack"), 1, "{edition}");
        assert_eq!(ref_count(&cf, "two-extra-attacks"), 1, "{edition}");
        assert!(
            refs(&cf).contains(&("features".into(), "extra-attack".into(), None)),
            "{edition}: {:?}",
            refs(&cf)
        );
        assert!(
            refs(&cf).contains(&("features".into(), "two-extra-attacks".into(), None)),
            "{edition}: {:?}",
            refs(&cf)
        );
        let _ = fs::remove_dir_all(&d);
    }
}

#[test]
fn barbarian_chargen_refs_are_rage_and_level_two_adds_reckless_attack() {
    let root = repo_root();
    for edition in ["2014", "2024"] {
        let book = classdata::Book::srd(edition);
        let mut creation = talkdnd::chargen::Creation {
            ruleset: Some(edition.to_string()),
            class: Some("barbarian".into()),
            level: 1,
            ..Default::default()
        };
        for (ability, score) in [
            ("str", 16),
            ("dex", 14),
            ("con", 14),
            ("int", 8),
            ("wis", 10),
            ("cha", 10),
        ] {
            creation.scores.insert(ability.to_string(), score);
        }
        let generated = classdata::generate(&creation, &book, None);
        assert!(
            generated.refs.contains(&("rage".to_string(), None, true)),
            "{edition}: chargen refs {:?}",
            generated.refs
        );
        // Write the chargen sheet exactly as `chargen sheet` would.
        let tail = "actions:\n  - {ref: rage}\n";
        let d = make_save(
            &format!("barb-{edition}"),
            edition,
            "hero",
            &sheet("barbarian", 1, None, tail),
        );
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert!(refs(&cf).contains(&("actions".into(), "rage".into(), None)));
        level_to(&d, &root, None, 1, 2);
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert!(
            refs(&cf).contains(&("actions".into(), "reckless-attack".into(), None)),
            "{edition}: {:?}",
            refs(&cf)
        );
        assert_eq!(ref_count(&cf, "rage"), 1, "{edition}");
        let _ = fs::remove_dir_all(&d);
    }
}

#[test]
fn multiclass_extra_attack_does_not_stack_and_wizard_adds_none() {
    let root = repo_root();
    for edition in ["2014", "2024"] {
        // Fighter 5 -> Paladin 5: one extra-attack entry.
        let d = make_save(
            &format!("mc-pal-{edition}"),
            edition,
            "hero",
            &sheet("fighter", 5, None, ""),
        );
        level_to(&d, &root, Some("paladin"), 5, 10);
        let book = classdata::Book::srd(edition);
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert!(cf.is_multiclass(), "{edition}");
        assert_eq!(
            ref_count(&cf, "extra-attack"),
            1,
            "{edition}: {:?}",
            refs(&cf)
        );

        // Fighter 5 / Wizard 3: the wizard levels add no extra-attack.
        let d = make_save(
            &format!("mc-wiz-{edition}"),
            edition,
            "hero",
            &sheet("fighter", 5, None, ""),
        );
        level_to(&d, &root, Some("wizard"), 5, 8);
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert_eq!(
            ref_count(&cf, "extra-attack"),
            1,
            "{edition}: {:?}",
            refs(&cf)
        );

        // Fighter 11 / Paladin 5: both passive refs, once each.
        let d = make_save(
            &format!("mc-eleven-{edition}"),
            edition,
            "hero",
            &sheet("fighter", 11, None, ""),
        );
        level_to(&d, &root, Some("paladin"), 11, 16);
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert_eq!(
            ref_count(&cf, "extra-attack"),
            1,
            "{edition}: {:?}",
            refs(&cf)
        );
        assert_eq!(
            ref_count(&cf, "two-extra-attacks"),
            1,
            "{edition}: {:?}",
            refs(&cf)
        );
        let _ = fs::remove_dir_all(&d);
    }
}

#[test]
fn features_sync_is_idempotent_and_preserves_hand_edits() {
    let book = classdata::Book::srd("2014");
    let d = make_save(
        "sync-preserve",
        "2014",
        "hero",
        &sheet(
            "rogue",
            5,
            None,
            "actions:\n  - {ref: second-wind}\nfeatures:\n  - {ref: sneak-attack, params: {dice: \"2d4\"}}\n  - {ref: cunning-action}\n",
        ),
    );
    let mut rng = seeded_rng(1);
    let first = charsheet::run(
        &d,
        "hero",
        charsheet::Op::Features {
            cmd: charsheet::FeaturesCmd::Sync,
        },
        &mut rng,
    )
    .unwrap()
    .join("\n");
    let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
    // Hand-written values survive verbatim; no duplicate or move.
    assert_eq!(dice_of(&cf, "sneak-attack"), Some("2d4".into()));
    assert_eq!(
        refs(&cf)
            .iter()
            .filter(|(list, reference, _)| list == "features" && reference == "cunning-action")
            .count(),
        1
    );
    assert_eq!(
        refs(&cf)
            .iter()
            .filter(|(_, reference, _)| reference == "cunning-action")
            .count(),
        1
    );
    assert!(refs(&cf).contains(&("actions".into(), "second-wind".into(), None)));
    assert!(refs(&cf).contains(&("actions".into(), "uncanny-dodge".into(), None)));
    assert!(first.contains("sneak-attack dice 2d4 kept"), "{first}");
    assert!(first.contains("cunning-action is in features"), "{first}");

    // A clean sheet: the first sync changes it, the second is a no-op with an
    // identical block.
    let d = make_save("sync-idem", "2014", "hero", &sheet("rogue", 3, None, ""));
    let bin = env!("CARGO_BIN_EXE_talkdnd");
    let run = || {
        let out = Command::new(bin)
            .arg("--root")
            .arg(d.parent().unwrap().parent().unwrap())
            .arg("--save")
            .arg("slot1")
            .args(["char", "hero", "features", "sync"])
            .env("TALKDND_NO_PDF2MD", "1")
            .env("TALKDND_COMBAT_SIM", d.join("no-such-combat-sim"))
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).to_string()
                + &String::from_utf8_lossy(&out.stderr),
        )
    };
    let (ok, first) = run();
    assert!(ok, "{first}");
    assert!(first.contains("added features ref sneak-attack"), "{first}");
    let block = charsheet::path(&d, "hero");
    let before = fs::read(&block).unwrap();
    let (ok, second) = run();
    assert!(ok, "{second}");
    assert!(
        second.contains("combat block: class features already in sync"),
        "{second}"
    );
    assert_eq!(
        before,
        fs::read(&block).unwrap(),
        "second sync changed the sheet"
    );
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn legacy_sheet_without_lists_gains_the_refs_for_its_level() {
    for edition in ["2014", "2024"] {
        let book = classdata::Book::srd(edition);
        let d = make_save(
            &format!("legacy-{edition}"),
            edition,
            "hero",
            &sheet("rogue", 5, None, ""),
        );
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert!(refs(&cf).is_empty(), "{edition}: legacy block starts empty");
        let mut rng = seeded_rng(2);
        charsheet::run(
            &d,
            "hero",
            charsheet::Op::Features {
                cmd: charsheet::FeaturesCmd::Sync,
            },
            &mut rng,
        )
        .unwrap();
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert_eq!(
            sheet_refs(&cf),
            vec![
                ("actions".into(), "cunning-action".into()),
                ("actions".into(), "uncanny-dodge".into()),
                ("features".into(), "sneak-attack".into()),
            ],
            "{edition}"
        );
        assert_eq!(dice_of(&cf, "sneak-attack"), Some("3d6".into()));
        let _ = fs::remove_dir_all(&d);
    }
}

#[test]
fn set_subclass_life_grants_disciple_of_life_at_its_subclass_level() {
    for edition in ["2014", "2024"] {
        let level = if edition == "2024" { 3 } else { 1 };
        let d = make_save(
            &format!("life-{edition}"),
            edition,
            "hero",
            &sheet("cleric", level, None, ""),
        );
        let book = classdata::Book::srd(edition);
        let mut rng = seeded_rng(3);
        charsheet::run(
            &d,
            "hero",
            charsheet::Op::Set {
                field: "subclass".into(),
                value: vec!["life".into()],
                class: None,
                option: None,
                no_gold: false,
                no_items: false,
            },
            &mut rng,
        )
        .unwrap();
        let (cf, _) = charsheet::load(&d, "hero", &book).unwrap();
        assert!(
            refs(&cf).contains(&("features".into(), "disciple-of-life".into(), None)),
            "{edition}: {:?}",
            refs(&cf)
        );
        let _ = fs::remove_dir_all(&d);
    }
}

#[test]
fn a_class_without_combat_features_grants_nothing() {
    let mut book = classdata::Book::srd("2024");
    book.classes.insert(
        "tester".into(),
        classdata::ClassDef {
            hit_die: Some(10),
            ..Default::default()
        },
    );
    let mut block: serde_norway::Value = serde_norway::from_str("level: 1\nhp: 5\n").unwrap();
    let before = block.clone();
    let lines = classdata::sync_combat_feature_refs(
        &mut block,
        &book,
        "2024",
        &[charsheet::ClassEntry {
            id: "tester".into(),
            level: 5,
            subclass: None,
            primary: true,
        }],
    )
    .unwrap();
    assert!(lines.is_empty());
    assert_eq!(block, before);
}
