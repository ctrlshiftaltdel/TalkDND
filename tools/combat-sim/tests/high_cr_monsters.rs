//! Phase C / PR-C3 integration tests for CR/XP metadata, SRD pack backfill,
//! and dual-edition handcrafted high-CR & spellcasting SRD monsters.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::ai::Ai;
use combat_sim::content::check::check;
use combat_sim::content::schema::{Activation, Creature};
use combat_sim::content::{ContentRegistry, ContentSources};
use combat_sim::dice::{seeded_rng, RollMode};
use combat_sim::engine::{self, UseOptions};
use combat_sim::sim;
use combat_sim::state::{
    EncounterState, NewEncounter, LEGENDARY_ACTIONS_RESOURCE, LEGENDARY_RESISTANCE_RESOURCE,
};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("combat-sim-c3-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn write(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.dir.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(&path, text).expect("write file");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn load_edition(edition: &str) -> ContentRegistry {
    let combat = repo_root().join("LetsPlay/Rules/combat");
    let sources = ContentSources {
        libraries: vec![combat.join("common"), combat.join(edition)],
        ..ContentSources::default()
    };
    sources.load().expect("load edition library")
}

fn load_edition_with_adventure(edition: &str, adventure: PathBuf) -> ContentRegistry {
    let combat = repo_root().join("LetsPlay/Rules/combat");
    let sources = ContentSources {
        libraries: vec![combat.join("common"), combat.join(edition)],
        adventures: vec![adventure],
        ..ContentSources::default()
    };
    sources.load().expect("load edition + adventure")
}

#[test]
fn cr_validation_and_srd_pack_metadata_backfill() {
    // Valid CR strings.
    for valid in ["0", "1/8", "1/4", "1/2", "1", "5", "10", "17", "21", "30"] {
        assert!(Creature::is_valid_cr(valid), "expected valid CR `{valid}`");
    }
    // Invalid CR strings.
    for invalid in ["", "01", "31", "-1", "1/3", "1/16", "0.5", "CR 5", " 5"] {
        assert!(
            !Creature::is_valid_cr(invalid),
            "expected invalid CR `{invalid}`"
        );
    }

    // Content check catches invalid `cr`.
    let scratch = Scratch::new("bad-cr");
    scratch.write(
        "content/bad.yaml",
        "creatures:\n  - id: bad-cr-monster\n    hp: 10\n    cr: \"31\"\n",
    );
    let reg = ContentSources {
        libraries: vec![scratch.dir.join("content")],
        ..ContentSources::default()
    }
    .load()
    .expect("loads for check");
    let report = check(&reg);
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.message.contains("invalid cr `31`")),
        "expected invalid cr error: {:?}",
        report.issues
    );

    // Every SRD pack monster in both 2014 and 2024 exposes valid `cr` and `xp`.
    for edition in ["2014", "2024"] {
        let registry = load_edition(edition);
        let report = check(&registry);
        assert_eq!(
            report.error_count(),
            0,
            "{edition} content check errors: {:?}",
            report.issues
        );
        let srd_count = registry
            .creatures
            .iter()
            .filter(|(_, c)| {
                c.tags
                    .as_ref()
                    .is_some_and(|tags| tags.iter().any(|t| t == "srd"))
            })
            .count();
        assert!(
            srd_count >= 330,
            "expected at least 330 SRD creatures in {edition}, got {srd_count}"
        );
        for (id, creature) in registry.creatures.iter() {
            if creature
                .tags
                .as_ref()
                .is_some_and(|tags| tags.iter().any(|t| t == "srd"))
            {
                let cr = creature
                    .cr
                    .as_deref()
                    .unwrap_or_else(|| panic!("{edition} SRD creature `{id}` missing cr"));
                assert!(
                    Creature::is_valid_cr(cr),
                    "{edition} SRD creature `{id}` has invalid cr `{cr}`"
                );
                assert!(
                    creature.xp.is_some(),
                    "{edition} SRD creature `{id}` missing xp"
                );
            }
        }
    }
}

#[test]
fn six_handcrafted_monsters_verify_2014_vs_2024_differences() {
    let r2014 = load_edition("2014");
    let r2024 = load_edition("2024");

    let expected = [
        ("adult-red-dragon", "17", 18_000u32),
        ("lich", "21", 33_000),
        ("aboleth", "10", 5_900),
        ("troll", "5", 1_800),
        ("vampire", "13", 10_000),
        ("mage", "6", 2_300),
    ];

    for (id, cr, xp) in expected {
        let c14 = r2014
            .resolve_creature(id)
            .unwrap_or_else(|e| panic!("2014 resolve `{id}`: {e}"));
        let c24 = r2024
            .resolve_creature(id)
            .unwrap_or_else(|e| panic!("2024 resolve `{id}`: {e}"));
        assert_eq!(c14.cr.as_deref(), Some(cr), "2014 {id} cr");
        assert_eq!(c14.xp, Some(xp), "2014 {id} xp");
        assert_eq!(c24.cr.as_deref(), Some(cr), "2024 {id} cr");
        assert_eq!(c24.xp, Some(xp), "2024 {id} xp");
    }

    // 1. Adult Red Dragon: 2014 (lair_bonus 0, no spellcasting, 2-pt Wing Attack)
    // vs 2024 (lair_bonus 1, CHA spellcasting, 1-pt legendary actions).
    let d14 = r2014.resolve_creature("adult-red-dragon").unwrap();
    let d24 = r2024.resolve_creature("adult-red-dragon").unwrap();
    assert_eq!(d14.legendary_resistance.as_ref().unwrap().lair_bonus, 0);
    assert_eq!(d14.legendary_actions.as_ref().unwrap().lair_bonus, 0);
    assert!(d14.spellcasting.is_none());
    assert_eq!(d24.legendary_resistance.as_ref().unwrap().lair_bonus, 1);
    assert_eq!(d24.legendary_actions.as_ref().unwrap().lair_bonus, 1);
    assert!(d24.spellcasting.is_some());

    // 2014 Wing Attack costs 2 points; all 2024 legendary actions cost 1 point.
    let wing14 = d14
        .actions
        .as_ref()
        .unwrap()
        .iter()
        .filter_map(|e| r2014.resolve_ability(e).ok())
        .find(|a| a.ability.id == "wing-attack")
        .expect("2014 wing-attack");
    assert_eq!(wing14.ability.activation, Activation::Legendary);
    assert_eq!(wing14.ability.cost.as_ref().unwrap().amount, 2);
    for entry in d24.actions.as_ref().unwrap() {
        let ab = r2024.resolve_ability(entry).unwrap();
        if ab.ability.activation == Activation::Legendary {
            assert_eq!(
                ab.ability.cost.as_ref().unwrap().amount,
                1,
                "2024 dragon legendary action `{}` should cost 1",
                ab.ability.id
            );
        }
    }

    // 2. Lich: 2014 (AC 17, HP 135, necrotic resistance) vs 2024 (AC 20, HP 315, necrotic immunity).
    let l14 = r2014.resolve_creature("lich").unwrap();
    let l24 = r2024.resolve_creature("lich").unwrap();
    assert_eq!((l14.ac(), l14.max_hp()), (17, 135));
    assert_eq!((l24.ac(), l24.max_hp()), (20, 315));
    assert!(l14
        .resistances
        .as_ref()
        .unwrap()
        .iter()
        .any(|r| r == "necrotic"));
    assert!(l24
        .immunities
        .as_ref()
        .unwrap()
        .iter()
        .any(|i| i == "necrotic"));

    // 3. Aboleth: 2014 (HP 135, no LR) vs 2024 (HP 150, LR 3 + 1 in lair).
    let a14 = r2014.resolve_creature("aboleth").unwrap();
    let a24 = r2024.resolve_creature("aboleth").unwrap();
    assert_eq!(a14.max_hp(), 135);
    assert!(a14.legendary_resistance.is_none());
    assert_eq!(a24.max_hp(), 150);
    assert_eq!(a24.legendary_resistance.as_ref().unwrap().max, 3);
    assert_eq!(a24.legendary_resistance.as_ref().unwrap().lair_bonus, 1);

    // 4. Troll: 2014 (HP 84) vs 2024 (HP 94).
    assert_eq!(r2014.resolve_creature("troll").unwrap().max_hp(), 84);
    assert_eq!(r2024.resolve_creature("troll").unwrap().max_hp(), 94);

    // 5. Vampire: 2014 (HP 144, walk 30) vs 2024 (HP 195, walk 40, climb 40).
    let v14 = r2014.resolve_creature("vampire").unwrap();
    let v24 = r2024.resolve_creature("vampire").unwrap();
    assert_eq!((v14.max_hp(), v14.speed().walk), (144, 30));
    assert_eq!(
        (v24.max_hp(), v24.speed().walk, v24.speed().climb),
        (195, 40, 40)
    );

    // 6. Mage: 2014 (AC 12, HP 40) vs 2024 (AC 15, HP 81).
    let m14 = r2014.resolve_creature("mage").unwrap();
    let m24 = r2024.resolve_creature("mage").unwrap();
    assert_eq!((m14.ac(), m14.max_hp()), (12, 40));
    assert_eq!((m24.ac(), m24.max_hp()), (15, 81));
}

#[test]
fn regeneration_works_and_is_suppressed_by_acid_fire_or_radiant() {
    let scratch = Scratch::new("regen");
    let adv = scratch.write(
        "arena.yaml",
        r#"
creatures:
  - id: test-fighter
    name: Test Fighter
    kind: pc
    side: party
    ac: 18
    hp: 100
    abilities: {str: 18, dex: 14, con: 16, int: 10, wis: 12, cha: 10}
scenes:
  - id: regen-arena
    name: Regen Arena
    mode: zones
    zones: [{id: center, name: Center}]
encounters:
  - id: troll-test
    scene: regen-arena
    party_zone: center
    members: [{creature: troll, zone: center}]
  - id: vampire-test
    scene: regen-arena
    party_zone: center
    members: [{creature: vampire, zone: center}]
"#,
    );

    // 2014 Troll (+10 HP) & 2024 Troll (+15 HP), both suppressed by fire/acid.
    for (edition, expected_heal) in [("2014", 10), ("2024", 15)] {
        let reg = load_edition_with_adventure(edition, adv.clone());
        let mut state = EncounterState::from_encounter(
            reg,
            &NewEncounter {
                encounter: "troll-test".into(),
                party: vec!["test-fighter".into()],
                party_zone: None,
                adds: Vec::new(),
                in_lair: false,
            },
        )
        .unwrap();
        let fighter = state.find_index("Test Fighter").unwrap();
        let troll = state.find_index("Troll").unwrap();
        let mut rng = seeded_rng(1);
        engine::init(
            &mut state,
            &[(fighter, 20), (troll, 10)],
            &mut rng,
            &mut Vec::new(),
        )
        .unwrap();

        // Deal slashing damage (30) -> Troll regenerates +10 / +15 at start of its turn.
        let max_hp = state.combatants[troll].max_hp;
        engine::damage(
            &mut state,
            "Troll",
            "30",
            Some("slashing"),
            false,
            &mut rng,
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(state.combatants[troll].hp, max_hp - 30);
        engine::next_turn(&mut state, &mut rng, &mut Vec::new()).unwrap(); // Troll's turn
        assert_eq!(
            state.combatants[troll].hp,
            max_hp - 30 + expected_heal,
            "{edition} Troll should regenerate +{expected_heal} HP"
        );

        // Advance back to Fighter, deal fire damage (10) -> Troll's next regeneration is suppressed!
        engine::next_turn(&mut state, &mut rng, &mut Vec::new()).unwrap(); // Fighter's turn
        let hp_before_fire = state.combatants[troll].hp;
        engine::damage(
            &mut state,
            "Troll",
            "10",
            Some("fire"),
            false,
            &mut rng,
            &mut Vec::new(),
        )
        .unwrap();
        assert!(state.combatants[troll].has_condition(&state.content, "regeneration-suppressed"));
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // Troll's turn: suppressed
        assert_eq!(
            state.combatants[troll].hp,
            hp_before_fire - 10,
            "{edition} Troll regeneration must be suppressed after fire damage:\n{}",
            log.join("\n")
        );
        assert!(
            !state.combatants[troll].has_condition(&state.content, "regeneration-suppressed"),
            "suppression flag must clear after skipping one turn's regeneration"
        );

        // Following turn without acid/fire -> regenerates again!
        engine::next_turn(&mut state, &mut rng, &mut Vec::new()).unwrap(); // Fighter
        engine::next_turn(&mut state, &mut rng, &mut Vec::new()).unwrap(); // Troll
        assert_eq!(
            state.combatants[troll].hp,
            hp_before_fire - 10 + expected_heal,
            "{edition} Troll should resume regenerating next turn"
        );
    }

    // 2014 Vampire (+20 HP, suppressed by radiant).
    let reg14 = load_edition_with_adventure("2014", adv);
    let mut state = EncounterState::from_encounter(
        reg14,
        &NewEncounter {
            encounter: "vampire-test".into(),
            party: vec!["test-fighter".into()],
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .unwrap();
    let fighter = state.find_index("Test Fighter").unwrap();
    let vamp = state.find_index("Vampire").unwrap();
    let mut rng = seeded_rng(1);
    engine::init(
        &mut state,
        &[(fighter, 20), (vamp, 10)],
        &mut rng,
        &mut Vec::new(),
    )
    .unwrap();
    engine::damage(
        &mut state,
        "Vampire",
        "40",
        Some("slashing"),
        false,
        &mut rng,
        &mut Vec::new(),
    )
    .unwrap();
    engine::next_turn(&mut state, &mut rng, &mut Vec::new()).unwrap(); // Vampire heals +20
    assert_eq!(state.combatants[vamp].hp, 144 - 40 + 20);

    engine::next_turn(&mut state, &mut rng, &mut Vec::new()).unwrap(); // Fighter
    engine::damage(
        &mut state,
        "Vampire",
        "10",
        Some("radiant"),
        false,
        &mut rng,
        &mut Vec::new(),
    )
    .unwrap();
    engine::next_turn(&mut state, &mut rng, &mut Vec::new()).unwrap(); // Vampire suppressed
    assert_eq!(state.combatants[vamp].hp, 144 - 40 + 20 - 10);
}

#[test]
fn dual_edition_boss_simulation_with_lr_la_lair_and_spellcasting() {
    let scratch = Scratch::new("boss-sim");
    let adv = scratch.write(
        "boss_encounters.yaml",
        r#"
abilities:
  - id: lair-magma-plume
    name: Magma Plume
    activation: lair
    target: {type: creature, side: enemy, count: 1}
    effects:
      - save:
          ability: dex
          dc: 15
          half: true
          on_fail:
            - damage: {dice: "4d6", type: fire}
  - id: lair-tremor
    name: Volcanic Tremor
    activation: lair
    target: {type: creature, side: enemy, count: 1}
    effects:
      - save:
          ability: dex
          dc: 15
          on_fail:
            - apply_condition: {condition: prone, to: target}
            - damage: {dice: "2d6", type: bludgeoning}

creatures:
  - id: hero-paladin
    name: Hero Paladin
    kind: pc
    side: party
    ac: 20
    hp: 160
    speed: {walk: 30}
    init_bonus: 2
    prof: 6
    abilities: {str: 20, dex: 12, con: 18, int: 10, wis: 14, cha: 18}
    saves: {wis: 8, cha: 10}
    attacks:
      - id: greatsword
        name: Greatsword
        kind: melee
        ability: str
        to_hit: 11
        reach: 5
        damage: [{dice: "2d6+5", type: slashing}]
    multiattack: [greatsword, greatsword]
    ai: {template: brute}

  - id: hero-wizard
    name: Hero Wizard
    kind: pc
    side: party
    ac: 16
    hp: 110
    speed: {walk: 30}
    init_bonus: 3
    prof: 6
    abilities: {str: 8, dex: 16, con: 14, int: 20, wis: 14, cha: 10}
    spellcasting: {ability: int, dc: 19, attack: 11}
    resources:
      spell-slot-3: {max: 3, recharge: long}
      spell-slot-5: {max: 2, recharge: long}
    actions:
      - {ref: ray-of-frost}
      - {ref: fireball}
      - {ref: cone-of-cold}
    ai: {template: caster}

scenes:
  - id: dragon-lair
    name: Dragon Lair
    mode: zones
    zones:
      - id: cavern
        name: Cavern
    lair_actions:
      initiative_count: 20
      owner: adult-red-dragon
      no_consecutive_repeat: true
      actions:
        - {ref: lair-magma-plume}
        - {ref: lair-tremor}

encounters:
  - id: red-dragon-boss
    name: Red Dragon Boss
    scene: dragon-lair
    party_zone: cavern
    members:
      - creature: adult-red-dragon
        zone: cavern
  - id: lich-mage-cabals
    name: Lich and Mage
    scene: dragon-lair
    party_zone: cavern
    members:
      - creature: lich
        zone: cavern
      - creature: mage
        zone: cavern
"#,
    );

    // 1. Adult Red Dragon in-lair multi-round boss simulation in BOTH 2014 and 2024.
    for (edition, expected_lair_pool) in [("2014", 3), ("2024", 4)] {
        let reg = load_edition_with_adventure(edition, adv.clone());
        let mut state = EncounterState::from_encounter(
            reg,
            &NewEncounter {
                encounter: "red-dragon-boss".into(),
                party: vec!["hero-paladin".into(), "hero-wizard".into()],
                party_zone: None,
                adds: Vec::new(),
                in_lair: true,
            },
        )
        .unwrap();

        let dragon = state.get("Adult Red Dragon").unwrap();
        assert_eq!(
            dragon.resources[LEGENDARY_RESISTANCE_RESOURCE].max, expected_lair_pool,
            "{edition} in-lair LR max"
        );
        assert_eq!(
            dragon.resources[LEGENDARY_ACTIONS_RESOURCE].max, expected_lair_pool,
            "{edition} in-lair LA max"
        );

        // Trigger Legendary Resistance explicitly via high-DC save before simulation.
        let mut lr_log = Vec::new();
        engine::save(
            &mut state,
            "Adult Red Dragon",
            "int",
            30,
            RollMode::Normal,
            &mut seeded_rng(1),
            &mut lr_log,
        )
        .unwrap();
        assert!(
            lr_log
                .iter()
                .any(|l| l.contains("uses Legendary Resistance")),
            "{edition} dragon should use LR:\n{}",
            lr_log.join("\n")
        );

        // Run a 4-round automated boss battle with Lair Actions & Legendary Actions.
        let ai = Ai::prepare(&state);
        let mut sim_log = Vec::new();
        let outcome = sim::play(state, &ai, &mut seeded_rng(7), 4, &mut sim_log)
            .unwrap_or_else(|e| panic!("{edition} dragon sim failed: {e}"));
        assert!(outcome.rounds >= 1);
        assert!(
            sim_log
                .iter()
                .any(|l| l.contains("Lair action (initiative 20")),
            "{edition} dragon sim should fire lair actions:\n{}",
            sim_log.join("\n")
        );
    }

    // 2. Lich + Mage spellcasting check in BOTH 2014 and 2024 (reusing Phase B spells).
    for edition in ["2014", "2024"] {
        let reg = load_edition_with_adventure(edition, adv.clone());
        let mut state = EncounterState::from_encounter(
            reg,
            &NewEncounter {
                encounter: "lich-mage-cabals".into(),
                party: vec!["hero-paladin".into(), "hero-wizard".into()],
                party_zone: None,
                adds: Vec::new(),
                in_lair: false,
            },
        )
        .unwrap();
        let mage = state.find_index("Mage").unwrap();
        let lich = state.find_index("Lich").unwrap();
        let pal = state.find_index("Hero Paladin").unwrap();
        let wiz = state.find_index("Hero Wizard").unwrap();
        let mut rng = seeded_rng(11);
        engine::init(
            &mut state,
            &[(mage, 25), (lich, 20), (pal, 15), (wiz, 10)],
            &mut rng,
            &mut Vec::new(),
        )
        .unwrap();

        // Mage casts Phase B `fireball` into cavern.
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Mage",
            "fireball",
            &UseOptions {
                targets: vec!["cavern".into()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .unwrap_or_else(|e| panic!("{edition} Mage fireball failed: {e}"));
        assert!(
            log.iter().any(|l| l.contains("Mage uses Fireball")),
            "{edition} Mage cast fireball:\n{}",
            log.join("\n")
        );

        // Advance to Lich's turn; Lich casts Phase B `blight` on Hero Paladin.
        engine::next_turn(&mut state, &mut rng, &mut Vec::new()).unwrap();
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Lich",
            "blight",
            &UseOptions {
                targets: vec!["Hero Paladin".into()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .unwrap_or_else(|e| panic!("{edition} Lich blight failed: {e}"));
        assert!(
            log.iter().any(|l| l.contains("Lich uses Blight")),
            "{edition} Lich cast blight:\n{}",
            log.join("\n")
        );
    }
}
