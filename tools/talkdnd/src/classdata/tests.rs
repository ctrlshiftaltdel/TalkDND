use super::*;
use crate::chargen::Creation;
use crate::data;
use std::fs;

fn pc(rs: &str, class: &str, lvl: i32, scores: [i32; 6], eq: &[&str]) -> Creation {
    let mut c = Creation {
        ruleset: Some(rs.into()),
        class: Some(class.into()),
        level: lvl,
        equipment: eq.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    for (a, v) in data::ABILITIES.iter().zip(scores) {
        c.scores.insert(a.to_string(), v);
    }
    c
}

fn atk<'a>(g: &'a Generated, id: &str) -> &'a AttackOut {
    g.attacks.iter().find(|a| a.id == id).unwrap()
}

fn res<'a>(g: &'a Generated, id: &str) -> Option<&'a ResOut> {
    g.resources.iter().find(|a| a.id == id)
}

#[test]
fn embedded_data_parses_for_all_classes() {
    for rs in ["2014", "2024"] {
        let b = Book::srd(rs);
        assert_eq!(b.classes.len(), 12, "{rs}");
        for (id, c) in &b.classes {
            assert!(data::class(id).is_some(), "{id}");
            assert_eq!(c.subclasses.len(), 1, "{rs} {id}");
            for r in &c.resources {
                if let Some(t) = &r.by_level {
                    assert_eq!(t.len(), 20, "{rs} {id} {}", r.id);
                }
            }
            for t in [&c.cantrips, &c.known, &c.mastery, &c.martial_arts]
                .into_iter()
                .flatten()
            {
                assert_eq!(t.len(), 20, "{rs} {id}");
            }
        }
        assert!(b.weapons.len() >= 36);
    }
}

#[test]
fn adventure_data_parses() {
    let a = adventure("keys-from-the-golden-vault").unwrap();
    assert_eq!((a.start_level_min, a.start_level_max), (1, 11));
    let c = adventure("curse-of-strahd").unwrap();
    assert_eq!((c.start_level_min, c.start_level_max), (1, 3));
    assert!(adventure("nonesuch").is_none());
}

#[test]
fn life_domain_grants_heavy_armor() {
    let b = Book::srd("2014");
    let life = &b.classes["cleric"].subclasses["life"];
    assert_eq!(life.armor_proficiency, vec!["heavy".to_string()]);
}

#[test]
fn fighter_longsword() {
    let c = pc(
        "2024",
        "fighter",
        1,
        [16, 12, 14, 10, 10, 8],
        &["Longsword", "Shield"],
    );
    let g = generate(&c, &Book::srd("2024"), None);
    let a = atk(&g, "longsword");
    assert_eq!(
        (a.ability.as_str(), a.to_hit, a.dice.as_str()),
        ("str", 5, "1d8+3")
    );
    assert_eq!(a.mastery.as_deref(), Some("sap"));
    assert!(a.note.contains("1d10+3"));
    assert_eq!(res(&g, "second-wind").unwrap().max, 2);
    assert!(g.refs.iter().any(|r| r.0 == "second-wind"));
    assert_eq!(atk(&g, "unarmed").dice, "4");
}

#[test]
fn rogue_rapier_finesse_and_ranged() {
    let c = pc(
        "2014",
        "rogue",
        3,
        [8, 17, 12, 10, 12, 14],
        &["rapier", "shortbow and 20 arrows", "2 daggers"],
    );
    let g = generate(&c, &Book::srd("2014"), None);
    let r = atk(&g, "rapier");
    assert_eq!(
        (r.ability.as_str(), r.to_hit, r.dice.as_str()),
        ("dex", 5, "1d8+3")
    );
    let b = atk(&g, "shortbow");
    assert_eq!((b.kind, b.range), ("ranged", Some([80, 320])));
    assert_eq!(atk(&g, "dagger").kind, "melee_or_ranged");
    assert!(r.mastery.is_none(), "2014 has no mastery");
    assert!(g
        .features
        .iter()
        .any(|f| f.1 == "Sneak Attack" && f.2.contains("2d6")));
    assert!(g.warnings.iter().any(|w| w.contains("subclass")));
}

#[test]
fn chinese_names_and_nonproficient() {
    let c = pc(
        "2014",
        "wizard",
        1,
        [10, 14, 12, 16, 12, 8],
        &["长剑", "匕首"],
    );
    let g = generate(&c, &Book::srd("2014"), None);
    assert!(!atk(&g, "longsword").proficient);
    assert_eq!(atk(&g, "longsword").to_hit, 0);
    assert!(atk(&g, "dagger").proficient);
}

#[test]
fn wizard_slots() {
    let b = Book::srd("2014");
    let c = pc("2014", "wizard", 1, [8, 14, 12, 16, 12, 10], &[]);
    let g = generate(&c, &b, None);
    assert_eq!(g.slots, vec![2]);
    assert_eq!(g.cantrips, Some(3));
    assert_eq!(g.spells, Some(("可准备法术", 4)));
    let c = pc("2014", "wizard", 5, [8, 14, 12, 16, 12, 10], &[]);
    let g = generate(&c, &b, None);
    assert_eq!(g.slots, vec![4, 3, 2]);
    assert_eq!(g.spells, Some(("可准备法术", 8)));
    assert_eq!(res(&g, "arcane-recovery").unwrap().max, 1);
}

#[test]
fn half_and_pact_casters() {
    assert!(slots("half", "2014", 1).is_empty());
    assert_eq!(slots("half", "2024", 1), vec![2]);
    assert_eq!(slots("half", "2014", 5), vec![4, 2]);
    assert_eq!(pact(1), (1, 1));
    assert_eq!(pact(5), (2, 3));
    assert_eq!(pact(11), (3, 5));
    let c = pc("2024", "warlock", 3, [8, 14, 12, 10, 12, 16], &[]);
    let g = generate(&c, &Book::srd("2024"), None);
    assert_eq!(g.pact, Some((2, 2)));
}

#[test]
fn barbarian_rage_and_monk() {
    let c = pc(
        "2014",
        "barbarian",
        3,
        [16, 14, 14, 8, 10, 10],
        &["greataxe"],
    );
    let g = generate(&c, &Book::srd("2014"), None);
    assert_eq!(res(&g, "rage").unwrap().max, 3);
    assert_eq!(atk(&g, "greataxe").dice, "1d12+3");
    let c = pc("2024", "barbarian", 1, [16, 14, 14, 8, 10, 10], &[]);
    let g = generate(&c, &Book::srd("2024"), None);
    let r = res(&g, "rage").unwrap();
    assert_eq!((r.max, r.short_regain), (2, Some(1)));
    let c = pc("2024", "monk", 1, [10, 16, 12, 10, 14, 8], &["spear"]);
    let g = generate(&c, &Book::srd("2024"), None);
    assert_eq!(atk(&g, "unarmed").dice, "1d6+3");
    assert_eq!(atk(&g, "spear").ability, "dex");
    assert!(res(&g, "focus").is_none());
}

#[test]
fn bard_inspiration_recharge() {
    let c = pc("2014", "bard", 5, [8, 14, 12, 10, 12, 16], &[]);
    let g = generate(&c, &Book::srd("2014"), None);
    let r = res(&g, "bardic-inspiration").unwrap();
    assert_eq!((r.max, r.recharge.as_str()), (3, "short"));
    assert_eq!(g.spells, Some(("已知法术", 8)));
}

#[test]
fn local_override_merges() {
    let dir = std::env::temp_dir().join(format!("talkdnd-local-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(LOCAL_DIR)).unwrap();
    fs::write(
            dir.join(LOCAL_DIR).join("mine.yaml"),
            "ruleset: \"2024\"\nclasses:\n  fighter:\n    subclasses:\n      test-knight:\n        name: Test Knight\n        features:\n          - [3, Shiny Shield, synthetic]\n  tester:\n    hit_die: 10\n    weapons: [simple]\n    features:\n      - [1, Probe, synthetic]\n    resources:\n      - {id: probe, name: Probe, recharge: short, formula: prof}\nweapons:\n  - {id: test-blade, name: Test Blade, category: martial, dice: 1d10, type: slashing}\n",
        )
        .unwrap();
    let b = Book::load("2024", Some(&dir)).unwrap();
    assert_eq!(b.local_files.len(), 1);
    let mut c = pc(
        "2024",
        "fighter",
        3,
        [16, 12, 14, 10, 10, 8],
        &["test blade"],
    );
    c.subclass = Some("test-knight".into());
    let g = generate(&c, &b, Some(&dir));
    assert!(g.features.iter().any(|f| f.1 == "Shiny Shield"));
    assert!(atk(&g, "test-blade").proficient);
    assert!(g.warnings.iter().all(|w| !w.contains("subclass")));
    let c = pc("2024", "tester", 1, [10; 6], &[]);
    let g = generate(&c, &b, Some(&dir));
    assert_eq!(res(&g, "probe").unwrap().max, 2);
    assert_eq!(res(&g, "hit-dice").unwrap().name, "Hit Dice (d10)");
    // Not loaded for the other ruleset.
    assert!(Book::load("2014", Some(&dir))
        .unwrap()
        .class("tester")
        .is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn missing_data_prints_command() {
    let dir = std::env::temp_dir().join(format!("talkdnd-miss-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("Rules/2024")).unwrap();
    let mut c = pc("2024", "fighter", 3, [10; 6], &[]);
    c.subclass = Some("nonesuch".into());
    let g = generate(&c, &Book::srd("2024"), Some(&dir));
    let w = g.warnings.join("\n");
    assert!(w.contains("python -m pdf2md run"), "{w}");
    assert!(w.contains("talkdnd data import --ruleset 2024"), "{w}");
    let md = dir.join("Rules/2024/.md/Book/Book.md");
    fs::create_dir_all(md.parent().unwrap()).unwrap();
    fs::write(&md, "x").unwrap();
    let g = generate(&c, &Book::srd("2024"), Some(&dir));
    let w = g.warnings.join("\n");
    assert!(
        !w.contains("pdf2md run") && w.contains("talkdnd data import --ruleset 2024"),
        "{w}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn importer_reads_2014_layout() {
    let dir = std::env::temp_dir().join(format!("talkdnd-imp14-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("b.md");
    fs::write(
            &f,
            "## Cleric\n### Divine Domains\nintro\n### Life Domain\n#### Bonus Proficiency\n### Gear Domain\n#### Gear Domain Spells\n#### Cleric Level Spells\n#### Cog Blessing\nAt 1st level, you tinker.\n#### Channel Divinity:\n#### Wind Up\nStarting at 2nd level, you wind.\n#### Spring Strike\nAt 8th level, you strike.\n### Martial Archetypes\n### Champion\n### Second Wind\n#### Improved Critical\nBeginning when you choose this archetype at 3rd level\n### Gizmo Knight\n#### Cog Shield\nWhen you choose this archetype at 3rd level, shield.\n## Monk\n### Way of Nothing\n",
        )
        .unwrap();
    let df = import_markdown("2014", &Book::srd("2014"), &[f]).unwrap();
    let g = &df.classes["cleric"].subclasses["gear-domain"];
    let names: Vec<_> = g.features.iter().map(|f| (f.0, f.1.as_str())).collect();
    assert_eq!(
        names,
        vec![
            (1, "Gear Domain Spells"),
            (1, "Cog Blessing"),
            (2, "Channel Divinity: Wind Up"),
            (8, "Spring Strike")
        ]
    );
    assert!(!df.classes["cleric"].subclasses.contains_key("life-domain"));
    assert!(!df.classes["cleric"].subclasses.contains_key("life"));
    let k = &df.classes["fighter"].subclasses;
    assert!(
        k.contains_key("gizmo-knight") && !k.contains_key("second-wind"),
        "{k:?}"
    );
    assert!(!df.classes.contains_key("monk"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn importer_reads_synthetic_markdown() {
    let dir = std::env::temp_dir().join(format!("talkdnd-imp-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("b.md");
    fs::write(
            &f,
            "## Fighter Subclasses\n### Champion\n### Level 3: Improved Critical\n### Gizmo Knight\nbody\n### Level 3: Cog Shield\n### EVEL7: :SPRING STEP\n## Monk\n### Level 1: Not A Subclass\n",
        )
        .unwrap();
    let df = import_markdown("2024", &Book::srd("2024"), &[f]).unwrap();
    let s = &df.classes["fighter"].subclasses["gizmo-knight"];
    assert_eq!(s.name.as_deref(), Some("Gizmo Knight"));
    let names: Vec<_> = s.features.iter().map(|f| (f.0, f.1.as_str())).collect();
    assert_eq!(names, vec![(3, "Cog Shield"), (7, "Spring Step")]);
    assert!(!df.classes["fighter"].subclasses.contains_key("champion"));
    assert_eq!(df.classes.len(), 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reimport_backs_up_a_better_import_and_stale_checks_the_importer_version() {
    let root = std::env::temp_dir().join(format!("talkdnd-reimport-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let md = root.join("Rules/2024/.md/Book/Book.md");
    fs::create_dir_all(md.parent().unwrap()).unwrap();
    fs::write(
        &md,
        "## Fighter Subclasses\n### Gizmo Knight\nbody\n### Level 3: Cog Shield\n",
    )
    .unwrap();
    let (out, subs, _bgs) = run_import(&root, "2024").unwrap();
    assert_eq!(subs, 1);
    assert!(!import_stale(&root, "2024"), "a fresh import is current");
    let text = fs::read_to_string(&out).unwrap();
    assert!(text.contains("importer_version: 2"), "{text}");

    // A worse re-import keeps the old file and still writes the new one.
    fs::write(&md, "## Monk\n### Level 1: Not A Subclass\n").unwrap();
    let (_out, subs, _bgs) = run_import(&root, "2024").unwrap();
    assert_eq!(subs, 0);
    let backup = root.join(LOCAL_DIR).join("imported-2024.yaml.bak");
    let old = fs::read_to_string(&backup).unwrap();
    assert!(old.contains("gizmo-knight"), "{old}");
    let text = fs::read_to_string(root.join(LOCAL_DIR).join("imported-2024.yaml")).unwrap();
    assert!(!text.contains("gizmo-knight"), "{text}");

    // An import from an older importer is stale even when it is newer on disk.
    let p = root.join(LOCAL_DIR).join("imported-2024.yaml");
    fs::write(&p, "ruleset: \"2024\"\nclasses: {}\nbackgrounds: {}\n").unwrap();
    assert!(import_stale(&root, "2024"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn importer_2014_known_subclasses_untangle_columns() {
    let dir = std::env::temp_dir().join(format!("talkdnd-imp14k-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("b.md");
    // Two OCR columns woven together: Tempest headings inside Nature's run,
    // War features before the War Domain heading, one lost name heading.
    fs::write(
            &f,
            "## Cleric\n### Divine Domains\n### Nature Domain\n#### Nature Domain Spells\nx\n#### Acolyte of Nature\nAt 1st level, you learn.\n#### Tempest Domain Spells\nx\n#### Wrath of the Storm\nAlso at 1st level, you rebuke.\n#### Master of Nature\nAt 17th level, you command.\n### Tempest Domain\n#### Thunderbolt Strike\nAt 6th level, you push.\n#### Trickery Domain Spells\n#### Blessing of the Trickster\nStarting at 1st level, you bless.\n#### War Priest\nFrom 1st level, you attack.\n#### Improved Duplicity\nAt 17th level, you copy.\n#### War Domain\nintro\n#### Avatar of Battle\nAt 17th level, you resist.\n#### Oath Lore\nNot a feature.\n## Druid\n### Druid Circles\n",
        )
        .unwrap();
    let df = import_markdown("2014", &Book::srd("2014"), &[f]).unwrap();
    let names = |s: &str| -> Vec<(i32, String)> {
        df.classes["cleric"].subclasses[s]
            .features
            .iter()
            .map(|f| (f.0, f.1.clone()))
            .collect()
    };
    let n = |v: &[(i32, &str)]| {
        v.iter()
            .map(|(a, b)| (*a, b.to_string()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names("nature-domain"),
        n(&[
            (1, "Nature Domain Spells"),
            (1, "Acolyte Of Nature"),
            (17, "Master Of Nature")
        ])
    );
    assert_eq!(
        names("tempest-domain"),
        n(&[
            (1, "Tempest Domain Spells"),
            (1, "Wrath Of The Storm"),
            (6, "Thunderbolt Strike")
        ])
    );
    assert_eq!(
        names("trickery-domain"),
        n(&[
            (1, "Trickery Domain Spells"),
            (1, "Blessing Of The Trickster"),
            (17, "Improved Duplicity")
        ])
    );
    assert_eq!(
        names("war-domain"),
        n(&[(1, "War Priest"), (17, "Avatar Of Battle")])
    );
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(test)]
mod background_import_tests {
    use super::*;

    // Synthetic text in the books' layout (no book prose).
    #[test]
    fn imports_2014_backgrounds_even_when_fields_precede_the_heading() {
        let t = "#### Tester\n\nFlavor.\n\n#### Skill Proficiencies: Insight, History\n\n**Languages:** Two of your choice\n\n**Equipment:** A quill, a set of common clothes, and a belt pouch containing 10 gp\n\n#### Feature: Test Feature\n\nText.\n\n#### Suggested Characteristics\n\nx\n\n**Skill Proficiencies:** History, Persuasion\n\n**Tool Proficiencies:** One type of gaming set\n\n**Languages:** One of your choice **Equipment:** A set of fine clothes, a signet ring, and a purse containing 25 gp\n\n#### Other Testers\n\n#### Heir\n\nFlavor.\n\n#### Feature: Heir Privilege\n";
        let b = import_backgrounds("2014", t);
        let a = &b["tester"];
        assert_eq!(a.feature.as_deref(), Some("Test Feature"));
        assert_eq!(a.languages, 2);
        assert_eq!(a.gold, 10);
        assert_eq!(a.skills, vec!["insight", "history"]);
        let h = &b["heir"];
        assert_eq!(h.feature.as_deref(), Some("Heir Privilege"));
        assert_eq!(h.equipment, vec!["fine clothes", "signet ring", "purse"]);
        assert_eq!(h.gold, 25);
        assert_eq!(h.tools, vec!["One type of gaming set"]);
        assert_eq!(h.languages, 1);
    }

    #[test]
    fn imports_2024_background_options() {
        let t = "### TESTER\n\nAbility Scores: Strength, Dexterity, Wisdom Feat: Alert (see chapter 5) Skill Proficiencies: Athletics and Stealth Tool Proficiency: Thieves' Tools\n\nEquipment: Choose A or 8: (A) Dagger, Rope, 12 CP; or (8) 50 GP\n";
        let b = import_backgrounds("2024", t);
        let x = &b["tester"];
        assert_eq!(x.feat.as_deref(), Some("Alert"));
        assert_eq!(x.skills, vec!["athletics", "stealth"]);
        assert_eq!(x.options["A"].items, vec!["Dagger", "Rope"]);
        assert_eq!(x.options["A"].gold, 12);
        assert_eq!(x.options["B"].gold, 50);
    }
}

fn refs(g: &Generated) -> Vec<(String, Option<String>, bool)> {
    g.refs.clone()
}

#[test]
fn class_combat_features_are_data_driven_in_both_editions() {
    for rs in ["2014", "2024"] {
        let book = Book::srd(rs);

        let rogue1 = generate(&pc(rs, "rogue", 1, [10; 6], &[]), &book, None);
        assert_eq!(
            refs(&rogue1),
            vec![(
                "sneak-attack".to_string(),
                Some("{dice: \"1d6\"}".to_string()),
                false
            )],
            "{rs} rogue 1"
        );
        let rogue2 = generate(&pc(rs, "rogue", 2, [10; 6], &[]), &book, None);
        assert!(
            refs(&rogue2).contains(&("cunning-action".into(), None, true)),
            "{rs} rogue 2: {:?}",
            refs(&rogue2)
        );
        let rogue5 = generate(&pc(rs, "rogue", 5, [10; 6], &[]), &book, None);
        assert_eq!(
            refs(&rogue5),
            vec![
                (
                    "sneak-attack".to_string(),
                    Some("{dice: \"3d6\"}".to_string()),
                    false
                ),
                ("cunning-action".to_string(), None, true),
                ("uncanny-dodge".to_string(), None, true),
            ],
            "{rs} rogue 5"
        );

        let fighter1 = generate(&pc(rs, "fighter", 1, [10; 6], &[]), &book, None);
        assert_eq!(
            refs(&fighter1),
            vec![("second-wind".to_string(), None, true)],
            "{rs} fighter 1"
        );
        let fighter5 = generate(&pc(rs, "fighter", 5, [10; 6], &[]), &book, None);
        assert!(
            refs(&fighter5).contains(&("extra-attack".into(), None, false)),
            "{rs} fighter 5: {:?}",
            refs(&fighter5)
        );
        let fighter11 = generate(&pc(rs, "fighter", 11, [10; 6], &[]), &book, None);
        assert!(
            refs(&fighter11).contains(&("two-extra-attacks".into(), None, false)),
            "{rs} fighter 11: {:?}",
            refs(&fighter11)
        );
        let fighter20 = generate(&pc(rs, "fighter", 20, [10; 6], &[]), &book, None);
        assert!(
            refs(&fighter20).contains(&("three-extra-attacks".into(), None, false)),
            "{rs} fighter 20: {:?}",
            refs(&fighter20)
        );

        let barbarian1 = generate(&pc(rs, "barbarian", 1, [10; 6], &[]), &book, None);
        assert!(
            refs(&barbarian1).contains(&("rage".into(), None, true)),
            "{rs} barbarian 1: {:?}",
            refs(&barbarian1)
        );
        let barbarian2 = generate(&pc(rs, "barbarian", 2, [10; 6], &[]), &book, None);
        assert!(
            refs(&barbarian2).contains(&("reckless-attack".into(), None, true)),
            "{rs} barbarian 2: {:?}",
            refs(&barbarian2)
        );

        let monk2 = generate(&pc(rs, "monk", 2, [10; 6], &[]), &book, None);
        for id in ["flurry-of-blows", "patient-defense", "step-of-the-wind"] {
            assert!(
                refs(&monk2).contains(&(id.into(), None, true)),
                "{rs} monk 2 missing {id}: {:?}",
                refs(&monk2)
            );
        }

        let smite = if rs == "2014" {
            "divine-smite"
        } else {
            "paladin-smite"
        };
        let paladin2 = generate(&pc(rs, "paladin", 2, [10; 6], &[]), &book, None);
        assert!(
            refs(&paladin2).contains(&(smite.into(), None, true)),
            "{rs} paladin 2: {:?}",
            refs(&paladin2)
        );

        let bard1 = generate(&pc(rs, "bard", 1, [10; 6], &[]), &book, None);
        assert!(
            refs(&bard1).contains(&("bardic-inspiration".into(), None, true)),
            "{rs} bard 1: {:?}",
            refs(&bard1)
        );
    }
    // Life Domain: subclass grant at its own level (2014: 1, 2024: 3).
    let book14 = Book::srd("2014");
    let mut life14 = pc("2014", "cleric", 1, [10; 6], &[]);
    life14.subclass = Some("life".into());
    assert!(
        refs(&generate(&life14, &book14, None)).contains(&("disciple-of-life".into(), None, false)),
        "2014 life 1"
    );
    let book24 = Book::srd("2024");
    let mut life24 = pc("2024", "cleric", 3, [10; 6], &[]);
    life24.subclass = Some("life".into());
    assert!(
        refs(&generate(&life24, &book24, None)).contains(&("disciple-of-life".into(), None, false)),
        "2024 life 3"
    );
}

#[test]
fn sneak_attack_dice_scale_with_the_class_level() {
    let book = Book::srd("2014");
    for (level, dice) in [
        (1, "1d6"),
        (2, "1d6"),
        (3, "2d6"),
        (5, "3d6"),
        (19, "10d6"),
        (20, "10d6"),
    ] {
        let g = generate(&pc("2014", "rogue", level, [10; 6], &[]), &book, None);
        let sneak = g
            .refs
            .iter()
            .find(|r| r.0 == "sneak-attack")
            .unwrap_or_else(|| panic!("level {level} has no sneak-attack ref"));
        assert_eq!(
            sneak.1.as_deref(),
            Some(&*format!("{{dice: \"{dice}\"}}")),
            "level {level}"
        );
        assert!(g
            .features
            .iter()
            .any(|f| f.1 == "Sneak Attack" && f.2.contains(dice)));
    }
}

#[test]
fn combat_feature_data_mistakes_fail_closed() {
    let grant = |level, reference: &str, list: &str, params: &[(&str, &str)]| CombatFeature {
        level,
        reference: reference.into(),
        list: list.into(),
        params: params
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    };
    let cases = [
        (grant(1, "x", "bogus", &[]), "unknown list `bogus`"),
        (grant(0, "x", "actions", &[]), "must be >= 1"),
        (grant(1, "  ", "actions", &[]), "empty `ref`"),
        (
            grant(1, "x", "features", &[("dice", "{nonesuch}")]),
            "unknown template `{nonesuch}`",
        ),
        (
            grant(1, "x", "features", &[("dice", "{sneak_attack_dice")]),
            "unterminated",
        ),
    ];
    for (grant, expected) in cases {
        let error = resolve_combat_feature(&grant, 5)
            .err()
            .unwrap_or_else(|| panic!("`{expected}` was accepted"));
        assert!(
            error.to_string().contains(expected),
            "expected `{expected}`, got `{error}`"
        );
    }
    let (action, params) = resolve_combat_feature(
        &grant(
            1,
            "sneak-attack",
            "features",
            &[("dice", "{sneak_attack_dice}d6")],
        ),
        5,
    )
    .unwrap();
    assert!(!action);
    assert_eq!(params["dice"], "3d6d6");
}

fn combat_feature_refs(rs: &str) -> Vec<String> {
    let book = Book::srd(rs);
    let mut out = Vec::new();
    for class in book.classes.values() {
        out.extend(class.combat_features.iter().map(|g| g.reference.clone()));
        for sub in class.subclasses.values() {
            out.extend(sub.combat_features.iter().map(|g| g.reference.clone()));
        }
    }
    out
}

#[test]
fn class_data_combat_refs_exist_in_the_edition_features_file() {
    for rs in ["2014", "2024"] {
        let path = format!(
            "{}/../../LetsPlay/Rules/combat/{rs}/features.yaml",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
        let value: serde_norway::Value = serde_norway::from_str(&text).unwrap();
        let ids: std::collections::BTreeSet<&str> = value
            .get("abilities")
            .and_then(|v| v.as_sequence())
            .unwrap_or_else(|| panic!("{path} has no abilities"))
            .iter()
            .filter_map(|ability| ability.get("id").and_then(|id| id.as_str()))
            .collect();
        for reference in combat_feature_refs(rs) {
            assert!(
                ids.contains(reference.as_str()),
                "{rs}: combat_features references `{reference}`, not in {path}"
            );
        }
        let refs = combat_feature_refs(rs);
        let (present, absent) = if rs == "2014" {
            ("divine-smite", "paladin-smite")
        } else {
            ("paladin-smite", "divine-smite")
        };
        assert!(refs.iter().any(|r| r == present), "{rs} misses {present}");
        assert!(
            !refs.iter().any(|r| r == absent),
            "{rs} references the other edition's smite id `{absent}`"
        );
    }
}

#[test]
fn sync_feat_combat_refs_maps_top_15_feats_idempotently_by_edition() {
    // 2014: GWM -> actions, Sharpshooter -> features + actions, Mobile -> features, Lucky -> luck-points max 3.
    let mut b14: serde_norway::Value = serde_norway::from_str("id: hero\n").unwrap();
    let feats14 = vec![
        "Alert".to_string(),
        "Lucky".to_string(),
        "Great Weapon Master".to_string(),
        "Sharpshooter".to_string(),
        "Mobile".to_string(),
        "Speedy".to_string(), // 2024-only: ignored in 2014
        "Resilient (CON)".to_string(),
    ];
    let lines14 = sync_feat_combat_refs(&mut b14, "2014", &feats14, 4).unwrap();
    assert!(!lines14.is_empty());
    assert_eq!(find_ref(&b14, "feat-alert").map(|x| x.0), Some("features"));
    assert_eq!(find_ref(&b14, "feat-lucky").map(|x| x.0), Some("actions"));
    assert_eq!(
        find_ref(&b14, "feat-great-weapon-master").map(|x| x.0),
        Some("actions")
    );
    assert_eq!(
        find_ref(&b14, "feat-sharpshooter").map(|x| x.0),
        Some("features")
    );
    assert_eq!(
        find_ref(&b14, "feat-sharpshooter-power-shot").map(|x| x.0),
        Some("actions")
    );
    assert_eq!(find_ref(&b14, "feat-mobile").map(|x| x.0), Some("features"));
    assert!(find_ref(&b14, "feat-speedy").is_none());
    assert_eq!(
        find_ref(&b14, "feat-resilient").map(|x| x.0),
        Some("features")
    );
    assert_eq!(
        b14.get("resources")
            .and_then(|r| r.get("luck-points"))
            .and_then(|l| l.get("max"))
            .and_then(|m| m.as_i64()),
        Some(3)
    );
    // Idempotent second call makes zero changes.
    assert!(sync_feat_combat_refs(&mut b14, "2014", &feats14, 4)
        .unwrap()
        .is_empty());

    // 2024: GWM -> features, Sharpshooter -> features only, Speedy -> features, Musician -> features, Lucky -> max prof.
    let mut b24: serde_norway::Value = serde_norway::from_str("id: hero\n").unwrap();
    let feats24 = vec![
        "Lucky".to_string(),
        "Great Weapon Master".to_string(),
        "Sharpshooter".to_string(),
        "Speedy".to_string(),
        "Musician".to_string(),
        "Mobile".to_string(), // 2014-only: ignored in 2024
    ];
    let lines24 = sync_feat_combat_refs(&mut b24, "2024", &feats24, 4).unwrap();
    assert!(!lines24.is_empty());
    assert_eq!(
        find_ref(&b24, "feat-great-weapon-master").map(|x| x.0),
        Some("features")
    );
    assert_eq!(
        find_ref(&b24, "feat-sharpshooter").map(|x| x.0),
        Some("features")
    );
    assert!(find_ref(&b24, "feat-sharpshooter-power-shot").is_none());
    assert_eq!(find_ref(&b24, "feat-speedy").map(|x| x.0), Some("features"));
    assert_eq!(
        find_ref(&b24, "feat-musician").map(|x| x.0),
        Some("features")
    );
    assert!(find_ref(&b24, "feat-mobile").is_none());
    assert_eq!(
        b24.get("resources")
            .and_then(|r| r.get("luck-points"))
            .and_then(|l| l.get("max"))
            .and_then(|m| m.as_i64()),
        Some(4)
    );
    assert!(sync_feat_combat_refs(&mut b24, "2024", &feats24, 4)
        .unwrap()
        .is_empty());
}
