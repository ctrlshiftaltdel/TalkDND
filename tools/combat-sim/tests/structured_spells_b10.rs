//! Wave B10 dual-edition combat enhancements & retaliation spells tests:
//! - `fire-shield`: Warm Shield (cold resistance + 2d8 fire melee retaliation <=5 ft) and
//!   Chill Shield (fire resistance + 2d8 cold melee retaliation <=5 ft); ranged hits do not
//!   trigger retaliation.
//! - `freedom-of-movement`: difficult-terrain immunity (spatial movement), paralyzed/restrained
//!   immunity, and 2024 upcast extra targets.
//! - `magic-weapon`: 2014 (concentration, slot 2-3 +1 / 4-5 +2 / 6+ +3) vs 2024
//!   (non-concentration, slot 2 +1 / 3-5 +2 / 6+ +3), non-spell weapon bonus only.
//! - `ray-of-enfeeblement`: 2014 (ranged spell attack -> STR-weapon half damage, DEX weapon
//!   unaffected) vs 2024 (CON save -> pass next-attack disadvantage; fail -1d8 all damage +
//!   STR attack/save/check disadvantage).
//! - `haste`: speed x2, +2 AC, DEX save advantage, and `haste-lethargic` (incapacitated +
//!   speed 0 until end of target's next turn) on concentration break / dispel, skipped if dead.

use combat_sim::content::schema::{ConditionDef, Creature, Encounter, Scene};
use combat_sim::content::{self, ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, AddConditionOptions, AttackOptions, MoveTarget, UseOptions};
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::{json, Value};

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

const EDITIONS: [&str; 2] = ["2014", "2024"];

#[derive(Debug)]
struct FixedRng(u32);

impl DiceRng for FixedRng {
    fn roll_die(&mut self, _sides: u32) -> u32 {
        self.0
    }
}

#[derive(Debug)]
struct SeqRng {
    rolls: Vec<u32>,
    cursor: usize,
}

impl SeqRng {
    fn new(rolls: &[u32]) -> Self {
        Self {
            rolls: rolls.to_vec(),
            cursor: 0,
        }
    }
}

impl DiceRng for SeqRng {
    fn roll_die(&mut self, _sides: u32) -> u32 {
        let value = self
            .rolls
            .get(self.cursor)
            .copied()
            .unwrap_or_else(|| *self.rolls.last().unwrap_or(&1));
        self.cursor += 1;
        value
    }
}

fn source() -> ContentSource {
    ContentSource::new("synthetic-b10", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B10 content should deserialize")
}

fn manifest(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn load(ruleset: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest(ruleset).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|e| panic!("{ruleset}: load failed: {e}"))
}

fn build_state(ruleset: &str) -> EncounterState {
    let mut registry = load(ruleset);
    // Grid with difficult terrain strip (`*`) at x = 4..=6 for Freedom of Movement testing.
    let scene: Scene = from_value(json!({
        "id": "b10-grid",
        "name": "B10 Arena",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {
                ".": {},
                "*": {"difficult": true}
            },
            "rows": [
                "....***.............",
                "....***.............",
                "....***.............",
                "....***.............",
                "....***.............",
                "....***.............",
                "....***.............",
                "....***............."
            ]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    // Caster: INT 18 (+4, DC 15, spell_attack +7), slots 1..=6.
    let caster: Creature = from_value(json!({
        "id": "b10-caster",
        "name": "Selene",
        "kind": "pc",
        "side": "party",
        "level": 11,
        "ac": 13,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 4,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 18, "wis": 12, "cha": 10},
        "spellcasting": {"ability": "int", "dc": 15, "attack": 7},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-2": {"max": 4, "recharge": "long"},
            "spell-slot-3": {"max": 4, "recharge": "long"},
            "spell-slot-4": {"max": 4, "recharge": "long"},
            "spell-slot-5": {"max": 3, "recharge": "long"},
            "spell-slot-6": {"max": 2, "recharge": "long"}
        },
        "actions": [
            {"ref": "fire-shield"},
            {"ref": "freedom-of-movement"},
            {"ref": "magic-weapon"},
            {"ref": "ray-of-enfeeblement"},
            {"ref": "haste"},
            {"ref": "bless"},
            {"ref": "fire-bolt"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    // Martial ally with melee STR sword, ranged DEX bow, and fire-bolt.
    let ally: Creature = from_value(json!({
        "id": "b10-ally",
        "name": "Kael",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 15,
        "hp": 50,
        "speed": {"walk": 30},
        "init_bonus": 1,
        "prof": 3,
        "abilities": {"str": 16, "dex": 14, "con": 14, "int": 12, "wis": 10, "cha": 10},
        "spellcasting": {"ability": "int", "dc": 12, "attack": 4},
        "attacks": [
            {
                "id": "sword",
                "name": "Longsword",
                "to_hit": 6,
                "kind": "melee",
                "reach": 5,
                "ability": "str",
                "damage": [{"dice": "1d8+3", "type": "slashing"}]
            },
            {
                "id": "bow",
                "name": "Shortbow",
                "to_hit": 5,
                "kind": "ranged",
                "range": [80, 320],
                "ability": "dex",
                "damage": [{"dice": "1d6+2", "type": "piercing"}]
            }
        ],
        "actions": [{"ref": "fire-bolt"}]
    }));
    registry.creatures.insert(ally.id.clone(), ally, source());

    // Second ally for Freedom of Movement 2024 upcast.
    let ally2: Creature = from_value(json!({
        "id": "b10-ally2",
        "name": "Mira",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 14,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 3,
        "abilities": {"str": 10, "dex": 14, "con": 12, "int": 12, "wis": 12, "cha": 10}
    }));
    registry.creatures.insert(ally2.id.clone(), ally2, source());

    // Enemy bruiser adjacent to Selene: STR melee axe, DEX ranged javelin/bow, plus Fireball (DEX save).
    let brute: Creature = from_value(json!({
        "id": "b10-brute",
        "name": "Ogre",
        "kind": "npc",
        "side": "enemy",
        "ac": 12,
        "hp": 80,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 2,
        "abilities": {"str": 18, "dex": 12, "con": 12, "int": 8, "wis": 10, "cha": 8},
        "spellcasting": {"ability": "int", "dc": 14, "attack": 5},
        "resources": {
            "spell-slot-3": {"max": 2, "recharge": "long"}
        },
        "attacks": [
            {
                "id": "greataxe",
                "name": "Greataxe",
                "to_hit": 6,
                "kind": "melee",
                "reach": 5,
                "ability": "str",
                "damage": [{"dice": "1d12+4", "type": "slashing"}]
            },
            {
                "id": "sling",
                "name": "Sling",
                "to_hit": 3,
                "kind": "ranged",
                "range": [30, 120],
                "ability": "dex",
                "damage": [{"dice": "1d6+1", "type": "bludgeoning"}]
            }
        ],
        "actions": [
            {"ref": "fireball"},
            {
                "id": "str-test",
                "name": "STR Save Test",
                "activation": "action",
                "range": 30,
                "target": {"type": "creature", "side": "ally", "count": 1},
                "effects": [
                    {"save": {"ability": "str", "dc": 15, "on_fail": [{"note": "str-save-failed"}]}}
                ]
            },
            {
                "id": "str-check-test",
                "name": "STR Check Test",
                "activation": "action",
                "target": {"type": "self"},
                "effects": [
                    {"check": {"ability": "str", "dc": 15, "on_fail": [{"note": "str-check-failed"}]}}
                ]
            }
        ]
    }));
    registry.creatures.insert(brute.id.clone(), brute, source());

    // Ranged enemy at 20 ft to confirm Fire Shield ignores ranged hits.
    let archer: Creature = from_value(json!({
        "id": "b10-archer",
        "name": "Archer",
        "kind": "npc",
        "side": "enemy",
        "ac": 12,
        "hp": 40,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "abilities": {"str": 10, "dex": 14, "con": 10, "int": 10, "wis": 10, "cha": 10},
        "attacks": [
            {
                "id": "longbow",
                "name": "Longbow",
                "to_hit": 6,
                "kind": "ranged",
                "range": [80, 320],
                "ability": "dex",
                "damage": [{"dice": "1d8+2", "type": "piercing"}]
            }
        ]
    }));
    registry
        .creatures
        .insert(archer.id.clone(), archer, source());

    let encounter: Encounter = from_value(json!({
        "id": "b10-fight",
        "name": "B10 Fight",
        "scene": "b10-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "b10-caster", "name": "Selene", "pos": [2, 2]},
            {"creature": "b10-ally", "name": "Kael", "pos": [3, 2]},
            {"creature": "b10-ally2", "name": "Mira", "pos": [2, 3]},
            {"creature": "b10-brute", "name": "Ogre", "pos": [2, 1]},
            {"creature": "b10-archer", "name": "Archer", "pos": [8, 2]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b10-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B10 encounter builds");

    state.round = 1;
    state.initiative = (0..state.combatants.len()).collect();
    state.turn = 0;
    state
}

fn idx(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn has_cond(state: &EncounterState, name: &str, cond: &str) -> bool {
    let i = idx(state, name);
    state.combatants[i].has_condition(&state.content, cond)
}

fn cast(
    state: &mut EncounterState,
    who: &str,
    ability: &str,
    targets: &[&str],
    slot: Option<i32>,
    option: Option<usize>,
    rng: &mut dyn DiceRng,
) -> anyhow::Result<Vec<String>> {
    let mut log = Vec::new();
    let opts = UseOptions {
        targets: targets.iter().map(|t| (*t).to_string()).collect(),
        slot_level: slot,
        option,
        ignore_components: true,
        no_reactions: true,
        ..UseOptions::default()
    };
    engine::use_ability(state, who, ability, &opts, rng, &mut log)?;
    Ok(log)
}

fn reset_turn(state: &mut EncounterState, name: &str) {
    let i = idx(state, name);
    state.combatants[i].action_used = false;
    state.combatants[i].bonus_action_used = false;
    state.combatants[i].once_used.clear();
}

// ---------------------------------------------------------------------------
// 1. Fire Shield: Warm/Chill resistance + 5 ft melee retaliation (ranged ignored)
// ---------------------------------------------------------------------------

#[test]
fn b10_fire_shield_warm_and_chill_resistance_and_melee_retaliation() {
    for ruleset in EDITIONS {
        // Warm Shield (--option 1): cold resistance + 2d8 fire retaliation on melee hit <=5 ft.
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(1);
        cast(
            &mut state,
            "Selene",
            "fire-shield",
            &[],
            None,
            Some(1),
            &mut rng,
        )
        .expect("warm fire-shield casts");
        assert!(has_cond(&state, "Selene", "fire-shield-warm"));

        // Cold resistance halves 10 cold -> 5.
        let selene = idx(&state, "Selene");
        let hp_before = state.combatants[selene].hp;
        let mut log = Vec::new();
        engine::damage(
            &mut state,
            "Selene",
            "10",
            Some("cold"),
            false,
            &mut rng,
            &mut log,
        )
        .expect("cold damage");
        assert_eq!(
            state.combatants[selene].hp,
            hp_before - 5,
            "{ruleset}: Warm Shield resists cold"
        );

        // Melee hit from Ogre at 5 ft triggers 2d8 fire retaliation (FixedRng(5) -> 10 fire).
        let ogre = idx(&state, "Ogre");
        let ogre_hp_before = state.combatants[ogre].hp;
        let mut log = Vec::new();
        let mut seq = SeqRng::new(&[15, 4, 5, 5]);
        engine::attack(
            &mut state,
            "Ogre",
            "Selene",
            "greataxe",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut seq,
            &mut log,
        )
        .expect("Ogre melee hits Selene");
        let joined = log.join("\n");
        assert_eq!(
            state.combatants[ogre].hp,
            ogre_hp_before - 10,
            "{ruleset}: Warm Shield deals 2d8 (10) fire retaliation to Ogre: {joined}"
        );
        assert!(joined.contains("fire"), "{ruleset}: fire damage: {joined}");

        // Ranged hit from Archer at 30 ft does NOT trigger retaliation.
        let archer = idx(&state, "Archer");
        let archer_hp_before = state.combatants[archer].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Archer",
            "Selene",
            "longbow",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 4]),
            &mut log,
        )
        .expect("Archer ranged hits Selene");
        assert_eq!(
            state.combatants[archer].hp, archer_hp_before,
            "{ruleset}: ranged hit does not trigger Fire Shield retaliation"
        );

        // Chill Shield (--option 2): fire resistance + 2d8 cold retaliation.
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Selene",
            "fire-shield",
            &[],
            None,
            Some(2),
            &mut rng,
        )
        .expect("chill fire-shield casts");
        assert!(has_cond(&state, "Selene", "fire-shield-chill"));
        let selene = idx(&state, "Selene");
        let hp_before = state.combatants[selene].hp;
        let mut log = Vec::new();
        engine::damage(
            &mut state,
            "Selene",
            "10",
            Some("fire"),
            false,
            &mut rng,
            &mut log,
        )
        .expect("fire damage");
        assert_eq!(
            state.combatants[selene].hp,
            hp_before - 5,
            "{ruleset}: Chill Shield resists fire"
        );
        let ogre = idx(&state, "Ogre");
        let ogre_hp_before = state.combatants[ogre].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Ogre",
            "Selene",
            "greataxe",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 4, 6, 6]),
            &mut log,
        )
        .expect("Ogre melee hits Chill Selene");
        let joined = log.join("\n");
        assert_eq!(
            state.combatants[ogre].hp,
            ogre_hp_before - 12,
            "{ruleset}: Chill Shield deals 2d8 (12) cold retaliation: {joined}"
        );
        assert!(joined.contains("cold"), "{ruleset}: cold damage: {joined}");
    }
}

// ---------------------------------------------------------------------------
// 2. Freedom of Movement: difficult terrain immunity, paralyzed/restrained immunity, 2024 upcast
// ---------------------------------------------------------------------------

#[test]
fn b10_freedom_of_movement_difficult_terrain_immunities_and_2024_upcast() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(2);

        // Without Freedom of Movement: Kael at (3,2) moving 3 cells East across difficult terrain
        // (4,2), (5,2), (6,2) costs 30 ft (10 ft per difficult cell).
        let kael = idx(&state, "Kael");
        state.combatants[kael].speed_left = 30;
        let mut log = Vec::new();
        engine::move_to(
            &mut state,
            "Kael",
            &MoveTarget::Cell(6, 2),
            true,
            &mut rng,
            &mut log,
        )
        .expect("normal difficult move");
        assert_eq!(
            state.combatants[kael].speed_left, 0,
            "{ruleset}: normal movement spends 30 ft across 3 difficult cells"
        );

        // With Freedom of Movement: same 3 difficult cells cost only 15 ft!
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Selene",
            "freedom-of-movement",
            &["Kael"],
            None,
            None,
            &mut rng,
        )
        .expect("freedom-of-movement casts");
        assert!(has_cond(&state, "Kael", "freedom-of-movement"));

        let kael = idx(&state, "Kael");
        state.combatants[kael].speed_left = 30;
        let mut log = Vec::new();
        engine::move_to(
            &mut state,
            "Kael",
            &MoveTarget::Cell(6, 2),
            true,
            &mut rng,
            &mut log,
        )
        .expect("FoM difficult move");
        assert_eq!(
            state.combatants[kael].speed_left, 15,
            "{ruleset}: Freedom of Movement ignores difficult terrain (15 ft spent, 15 ft left)"
        );

        // Paralyzed & Restrained immunity.
        for blocked in ["paralyzed", "restrained"] {
            let mut log = Vec::new();
            engine::add_condition(
                &mut state,
                "Kael",
                blocked,
                &AddConditionOptions::default(),
                &mut rng,
                &mut log,
            )
            .expect("immunity no-op");
            assert!(
                !has_cond(&state, "Kael", blocked),
                "{ruleset}: FoM blocks {blocked}"
            );
        }

        // 2024 upcast with slot 5 targets 2 allies (Kael & Mira).
        if ruleset == "2024" {
            let mut state = build_state(ruleset);
            cast(
                &mut state,
                "Selene",
                "freedom-of-movement",
                &["Kael", "Mira"],
                Some(5),
                None,
                &mut rng,
            )
            .expect("2024 upcast FoM casts on 2 targets");
            assert!(has_cond(&state, "Kael", "freedom-of-movement"));
            assert!(has_cond(&state, "Mira", "freedom-of-movement"));
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Magic Weapon: 2014 vs 2024 slot tiers, concentration difference, weapon-only bonus
// ---------------------------------------------------------------------------

#[test]
fn b10_magic_weapon_editions_slot_tiers_and_weapon_only() {
    for ruleset in EDITIONS {
        // Concentration difference: Bless active first.
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(3);
        cast(
            &mut state,
            "Selene",
            "bless",
            &["Mira"],
            None,
            None,
            &mut rng,
        )
        .expect("bless casts");
        reset_turn(&mut state, "Selene");
        cast(
            &mut state,
            "Selene",
            "magic-weapon",
            &["Kael"],
            Some(2),
            None,
            &mut rng,
        )
        .expect("magic-weapon slot 2");
        assert!(has_cond(&state, "Kael", "magic-weapon-1"));
        if ruleset == "2014" {
            assert!(
                !has_cond(&state, "Mira", "blessed"),
                "2014: Magic Weapon concentration replaces Bless"
            );
        } else {
            assert!(
                has_cond(&state, "Mira", "blessed"),
                "2024: non-concentration Magic Weapon preserves Bless"
            );
        }

        // Slot 3 tier split: 2014 -> +1 (`magic-weapon-1`), 2024 -> +2 (`magic-weapon-2`).
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Selene",
            "magic-weapon",
            &["Kael"],
            Some(3),
            None,
            &mut rng,
        )
        .expect("magic-weapon slot 3");
        if ruleset == "2014" {
            assert!(has_cond(&state, "Kael", "magic-weapon-1"));
        } else {
            assert!(has_cond(&state, "Kael", "magic-weapon-2"));
        }

        // Slot 4 -> +2 in both editions; Slot 6 -> +3 in both editions.
        for (slot, expected) in [(4, "magic-weapon-2"), (6, "magic-weapon-3")] {
            let mut state = build_state(ruleset);
            cast(
                &mut state,
                "Selene",
                "magic-weapon",
                &["Kael"],
                Some(slot),
                None,
                &mut rng,
            )
            .expect("magic-weapon upcast");
            assert!(
                has_cond(&state, "Kael", expected),
                "{ruleset}: slot {slot} grants {expected}"
            );
        }

        // Verify +3 weapon attack & damage bonus applies to Longsword (weapon), NOT to Fire Bolt (spell).
        let mut state = build_state(ruleset);
        cast(
            &mut state,
            "Selene",
            "magic-weapon",
            &["Kael"],
            Some(6),
            None,
            &mut rng,
        )
        .expect("magic-weapon slot 6");
        let ogre = idx(&state, "Ogre");
        let hp_before = state.combatants[ogre].hp;
        let mut log = Vec::new();
        // Longsword: +6 base + 3 (Magic Weapon) = +9; roll 10 -> 19 HIT; damage 1d8(4)+3 + 3 = 10.
        engine::attack(
            &mut state,
            "Kael",
            "Ogre",
            "sword",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[10, 4]),
            &mut log,
        )
        .expect("Kael weapon attack");
        assert_eq!(
            state.combatants[ogre].hp,
            hp_before - 10,
            "{ruleset}: Magic Weapon (+3) adds +3 to weapon damage: {:?}",
            log
        );

        // Fire Bolt (spell): ranged in melee rolls twice (15, 15 -> 15+4=19 HIT, no +3); damage 2d10(5,5) = 10 (no +3).
        let hp_before = state.combatants[ogre].hp;
        reset_turn(&mut state, "Kael");
        let log = cast(
            &mut state,
            "Kael",
            "fire-bolt",
            &["Ogre"],
            None,
            None,
            &mut SeqRng::new(&[15, 15, 5, 5]),
        )
        .expect("Kael fire-bolt");
        assert_eq!(
            state.combatants[ogre].hp,
            hp_before - 10,
            "{ruleset}: Magic Weapon does NOT boost spell damage: {:?}",
            log
        );
    }
}

// ---------------------------------------------------------------------------
// 4. Ray of Enfeeblement: 2014 STR-weapon half damage vs 2024 pass-disadv & fail -1d8/STR-disadv
// ---------------------------------------------------------------------------

#[test]
fn b10_ray_of_enfeeblement_2014_half_str_vs_2024_save_and_penalty() {
    // 2014: ranged spell attack -> hit applies enfeebled-2014; STR weapon damage halved, DEX weapon unaffected.
    {
        let mut state = build_state("2014");
        cast(
            &mut state,
            "Selene",
            "ray-of-enfeeblement",
            &["Ogre"],
            None,
            None,
            &mut FixedRng(15),
        )
        .expect("2014 ray-of-enfeeblement hits");
        assert!(has_cond(&state, "Ogre", "enfeebled-2014"));

        // STR weapon (Greataxe: 1d12(6)+4 = 10 -> halved to 5).
        let selene = idx(&state, "Selene");
        let hp_before = state.combatants[selene].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Ogre",
            "Selene",
            "greataxe",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 6, 15]),
            &mut log,
        )
        .expect("Ogre STR melee attack");
        let joined = log.join("\n");
        assert_eq!(
            state.combatants[selene].hp,
            hp_before - 5,
            "2014: STR weapon damage 10 halved to 5: {joined}"
        );
        assert!(joined.contains("halved[Enfeebled (2014)]"), "{joined}");

        // DEX weapon (Sling: ranged in melee rolls 15, 15 -> HIT; 1d6(4)+1 = 5 -> NOT halved, deals full 5).
        reset_turn(&mut state, "Ogre");
        let hp_before = state.combatants[selene].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Ogre",
            "Selene",
            "sling",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[15, 15, 4, 15]),
            &mut log,
        )
        .expect("Ogre DEX ranged attack");
        let joined = log.join("\n");
        assert_eq!(
            state.combatants[selene].hp,
            hp_before - 5,
            "2014: DEX weapon damage NOT halved: {joined}"
        );
        assert!(!joined.contains("halved["), "{joined}");
    }

    // 2024: CON save pass -> enfeebled-2024-pass (disadvantage on next attack, consumed on own_attack).
    {
        let mut state = build_state("2024");
        cast(
            &mut state,
            "Selene",
            "ray-of-enfeeblement",
            &["Ogre"],
            None,
            None,
            &mut FixedRng(18),
        )
        .expect("2024 ray-of-enfeeblement (pass)");
        assert!(has_cond(&state, "Ogre", "enfeebled-2024-pass"));
        assert!(!has_cond(&state, "Ogre", "enfeebled-2024"));

        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Ogre",
            "Selene",
            "greataxe",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[18, 2]),
            &mut log,
        )
        .expect("Ogre attacks with pass disadvantage");
        let joined = log.join("\n");
        assert!(
            joined.contains("dis:"),
            "2024 pass grants disadvantage: {joined}"
        );
        assert!(
            !has_cond(&state, "Ogre", "enfeebled-2024-pass"),
            "2024 pass condition consumed on own_attack"
        );
    }

    // 2024: CON save fail -> enfeebled-2024 (-1d8 damage on all attacks + STR attack/save/check disadvantage).
    {
        let mut state = build_state("2024");
        cast(
            &mut state,
            "Selene",
            "ray-of-enfeeblement",
            &["Ogre"],
            None,
            None,
            &mut FixedRng(2),
        )
        .expect("2024 ray-of-enfeeblement (fail)");
        assert!(has_cond(&state, "Ogre", "enfeebled-2024"));

        // STR melee attack has disadvantage AND -1d8 damage (rolls 18, 15 -> keeps 15; damage 1d12(8)+4 - 1d8(5) = 7).
        let selene = idx(&state, "Selene");
        let hp_before = state.combatants[selene].hp;
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Ogre",
            "Selene",
            "greataxe",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[18, 15, 8, 5, 15]),
            &mut log,
        )
        .expect("Ogre enfeebled-2024 attack");
        let joined = log.join("\n");
        assert!(
            joined.contains("dis:"),
            "2024 fail grants STR attack disadvantage: {joined}"
        );
        assert_eq!(
            state.combatants[selene].hp,
            hp_before - 7,
            "2024 fail subtracts 1d8 (5) from 12 damage -> 7: {joined}"
        );

        // STR save has disadvantage.
        reset_turn(&mut state, "Ogre");
        let log = cast(
            &mut state,
            "Ogre",
            "str-test",
            &["Ogre"],
            None,
            None,
            &mut SeqRng::new(&[18, 3]),
        )
        .expect("STR save test");
        let joined = log.join("\n");
        assert!(
            joined.contains("dis:") && joined.contains("Enfeebled (2024)"),
            "2024 fail grants STR save disadvantage: {joined}"
        );

        // STR check has disadvantage.
        reset_turn(&mut state, "Ogre");
        let log = cast(
            &mut state,
            "Ogre",
            "str-check-test",
            &[],
            None,
            None,
            &mut SeqRng::new(&[18, 3]),
        )
        .expect("STR check test");
        let joined = log.join("\n");
        assert!(
            joined.contains("dis:") && joined.contains("Enfeebled (2024)"),
            "2024 fail grants STR check disadvantage: {joined}"
        );
    }
}

// ---------------------------------------------------------------------------
// 5. Haste: speed x2, +2 AC, DEX save advantage, lethargy on concentration break
// ---------------------------------------------------------------------------

#[test]
fn b10_haste_speed_ac_dex_save_and_lethargy_on_end() {
    for ruleset in EDITIONS {
        let mut state = build_state(ruleset);
        let mut rng = seeded_rng(5);

        cast(
            &mut state,
            "Selene",
            "haste",
            &["Kael"],
            None,
            None,
            &mut rng,
        )
        .expect("haste casts");
        assert!(has_cond(&state, "Kael", "hasted"));

        // Speed doubled: advancing to Kael's turn sets speed_left = 60 (30 x 2).
        let kael = idx(&state, "Kael");
        state.turn = 0; // Selene -> Kael (1)
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("advance to Kael");
        assert_eq!(
            state.combatants[kael].speed_left, 60,
            "{ruleset}: Haste doubles speed 30 -> 60"
        );

        // +2 AC: Kael AC 15 -> 17 (Ogre +6 rolls 10 -> total 16 vs AC 17 MISS).
        let mut log = Vec::new();
        engine::attack(
            &mut state,
            "Ogre",
            "Kael",
            "greataxe",
            &AttackOptions {
                no_reactions: true,
                ..AttackOptions::default()
            },
            &mut SeqRng::new(&[10, 4]),
            &mut log,
        )
        .expect("Ogre attacks Hasted Kael");
        let joined = log.join("\n");
        assert!(
            joined.contains("vs AC 15+2[Hasted]=17 MISS"),
            "{ruleset}: Haste grants +2 AC: {joined}"
        );

        // DEX save advantage: move Selene outside Fireball's 20-ft blast so her concentration
        // stays intact, then Ogre casts Fireball hitting Kael (rolls 3, 18 -> keeps 18 -> PASS).
        let selene = idx(&state, "Selene");
        state.combatants[selene].pos = Some(combat_sim::space::Position::cell(12, 7));
        state.combatants[selene].pose = None;
        reset_turn(&mut state, "Ogre");
        let log = cast(
            &mut state,
            "Ogre",
            "fireball",
            &["Kael"],
            None,
            None,
            &mut SeqRng::new(&[3, 18, 3, 3, 3, 3, 3, 3, 3, 3]),
        )
        .expect("Fireball resolves");
        let joined = log.join("\n");
        assert!(
            joined.contains("adv:") && joined.contains("Hasted"),
            "{ruleset}: Haste grants DEX save advantage: {joined}"
        );

        // Dropping concentration on Selene's turn (casting Bless on self) ends Haste and applies
        // `haste-lethargic` (incapacitated + speed 0 until end of Kael's next turn).
        state.turn = 0; // Selene's turn
        reset_turn(&mut state, "Selene");
        cast(
            &mut state,
            "Selene",
            "bless",
            &["Selene"],
            None,
            None,
            &mut rng,
        )
        .expect("bless breaks Haste concentration");
        assert!(!has_cond(&state, "Kael", "hasted"));
        assert!(
            has_cond(&state, "Kael", "haste-lethargic"),
            "{ruleset}: ending Haste applies haste-lethargic"
        );
        assert!(
            has_cond(&state, "Kael", "incapacitated"),
            "{ruleset}: haste-lethargic implies incapacitated"
        );

        // Advance from Selene -> Kael: speed_left is 0; at end of Kael's turn, lethargy expires!
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("start Kael's lethargic turn");
        assert_eq!(
            state.combatants[kael].speed_left, 0,
            "{ruleset}: lethargy sets speed to 0"
        );
        let mut log = Vec::new();
        engine::next_turn(&mut state, &mut rng, &mut log).expect("end Kael's lethargic turn");
        assert!(
            !has_cond(&state, "Kael", "haste-lethargic"),
            "{ruleset}: haste-lethargic expires at end of target's next turn"
        );
    }
}

#[test]
fn b10_validator_rejects_unknown_on_remove_condition() {
    let mut reg = load("2024");
    let bad: ConditionDef = from_value(json!({
        "id": "bad-on-remove",
        "on_remove_condition": "does-not-exist"
    }));
    reg.conditions.insert(bad.id.clone(), bad, source());
    let report = content::check::check(&reg);
    let errors: Vec<&str> = report.errors().map(|e| e.message.as_str()).collect();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("bad-on-remove") && m.contains("does-not-exist")),
        "expected unknown on_remove_condition error, got: {errors:?}"
    );
}
