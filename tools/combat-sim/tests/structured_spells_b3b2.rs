//! B3b-2 structured spells: Vampiric Touch (`HealEffect::half_damage_dealt` +
//! `to: self`) and Greater Restoration (`Effect::AdjustExhaustion`), per
//! `docs/SPELLCASTING.md` §12.4 & §12.6 (DEC-B3-18).

use std::fs;

use combat_sim::content::check;
use combat_sim::content::schema::{
    Ability, Creature, Effect, Encounter, Scene, SpellSchool, TargetRef, TargetSide, TargetType,
};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, AddConditionOptions, UseOptions};
use combat_sim::space::{CellPos, Footprint, Position, SpatialPose};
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
const PACK_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2014/srd/srd-5.1-spells.pack.json"
);
const PACK_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json"
);

const EDITIONS: [&str; 2] = ["2014", "2024"];
const CASTER: &str = "Caster";
const ALLY: &str = "Ally";
const FOE: &str = "Foe";
const RESISTANT_FOE: &str = "Resistant Foe";

fn source() -> ContentSource {
    ContentSource::new("synthetic-b3b2", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B3b-2 content should deserialize")
}

fn manifest(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn pack_path(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => PACK_2014,
        "2024" => PACK_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn load(ruleset: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest(ruleset).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|error| panic!("{ruleset}: real ruleset should load: {error}"))
}

fn ability<'a>(registry: &'a ContentRegistry, id: &str) -> &'a Ability {
    registry
        .abilities
        .get(id)
        .unwrap_or_else(|| panic!("missing handwritten spell `{id}`"))
}

fn pack_manual(ruleset: &str, id: &str) -> String {
    let path = pack_path(ruleset);
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let pack: Value = serde_json::from_str(&text).expect("pack json");
    pack["content"]["abilities"]
        .as_array()
        .expect("abilities array")
        .iter()
        .find(|a| a["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("{id} missing from {path}"))["manual"]
        .as_str()
        .expect("manual text")
        .to_string()
}

fn state(ruleset: &str) -> EncounterState {
    let mut registry = load(ruleset);

    let scene: Scene = from_value(json!({
        "id": "b3b2-grid",
        "name": "B3b-2 Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(12); 12]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster: Creature = from_value(json!({
        "id": "b3b2-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 9,
        "ac": 14,
        "hp": 80,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 4,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 16, "wis": 16, "cha": 10},
        "spellcasting": {"ability": "int", "attack": 7, "dc": 15},
        "resources": {
            "spell-slot-3": {"max": 2, "recharge": "long"},
            "spell-slot-5": {"max": 2, "recharge": "long"}
        },
        "actions": [
            {"ref": "vampiric-touch"},
            {"ref": "greater-restoration"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let ally: Creature = from_value(json!({
        "id": "b3b2-ally",
        "name": "Ally",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 15,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 1,
        "prof": 3,
        "abilities": {"str": 12, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10}
    }));
    registry.creatures.insert(ally.id.clone(), ally, source());

    let foe: Creature = from_value(json!({
        "id": "b3b2-foe",
        "name": "Foe",
        "kind": "monster",
        "side": "enemy",
        "ac": 14,
        "hp": 120,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 2,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 8, "wis": 8, "cha": 8}
    }));
    registry.creatures.insert(foe.id.clone(), foe, source());

    let resistant_foe: Creature = from_value(json!({
        "id": "b3b2-resistant-foe",
        "name": "Resistant Foe",
        "kind": "monster",
        "side": "enemy",
        "ac": 14,
        "hp": 120,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 2,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 8, "wis": 8, "cha": 8},
        "resistances": ["necrotic"]
    }));
    registry
        .creatures
        .insert(resistant_foe.id.clone(), resistant_foe, source());

    let encounter: Encounter = from_value(json!({
        "id": "b3b2-fight",
        "name": "B3b-2 Fight",
        "scene": "b3b2-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "b3b2-caster", "name": CASTER, "pos": [2, 2]},
            {"creature": "b3b2-ally", "name": ALLY, "pos": [2, 3]},
            {"creature": "b3b2-foe", "name": FOE, "pos": [3, 2]},
            {"creature": "b3b2-resistant-foe", "name": RESISTANT_FOE, "pos": [1, 2]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b3b2-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B3b-2 encounter builds");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    for combatant in &mut state.combatants {
        combatant.pose = match combatant.position() {
            Position::Cell { x, y } => Some(SpatialPose {
                cell: CellPos { x, y, z: 0 },
                footprint: Footprint::ONE,
                facing: None,
            }),
            Position::Zone { .. } => None,
        };
    }
    state
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn hp(state: &EncounterState, name: &str) -> i32 {
    state.combatants[index(state, name)].hp
}

fn set_hp(state: &mut EncounterState, name: &str, value: i32) {
    let i = index(state, name);
    state.combatants[i].hp = value;
}

fn slots(state: &EncounterState, resource: &str) -> i32 {
    state.combatants[index(state, CASTER)]
        .resource(resource)
        .map(|resource| resource.current)
        .unwrap_or(0)
}

fn has_condition(state: &EncounterState, name: &str, condition: &str) -> bool {
    state.combatants[index(state, name)].has_condition(&state.content, condition)
}

fn reset_turn(state: &mut EncounterState) {
    let caster = index(state, CASTER);
    state.combatants[caster].action_used = false;
    state.combatants[caster].bonus_action_used = false;
}

fn cast(
    state: &mut EncounterState,
    ability: &str,
    targets: &[&str],
    option: Option<usize>,
    slot: Option<i32>,
    material: Option<&str>,
    seed: u64,
) -> anyhow::Result<Vec<String>> {
    reset_turn(state);
    let mut rng = seeded_rng(seed);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        CASTER,
        ability,
        &UseOptions {
            targets: targets.iter().map(|s| s.to_string()).collect(),
            option,
            slot_level: slot,
            material: material.map(str::to_string),
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )?;
    Ok(log)
}

fn add_cond(state: &mut EncounterState, who: &str, condition: &str, level: Option<u32>) {
    let mut rng = seeded_rng(1);
    let mut log = Vec::new();
    engine::add_condition(
        state,
        who,
        condition,
        &AddConditionOptions {
            level,
            ..AddConditionOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|e| panic!("add condition {condition} to {who}: {e}"));
}

// ---------------------------------------------------------------------------
// Data layer verification across both editions
// ---------------------------------------------------------------------------

#[test]
fn b3b2_data_matches_specs_and_packs() {
    for ruleset in EDITIONS {
        let registry = load(ruleset);

        for id in ["vampiric-touch", "greater-restoration"] {
            let entry = ability(&registry, id);
            assert!(
                entry.todo.is_empty(),
                "{ruleset} `{id}`: todo must be empty"
            );
            assert_eq!(
                entry.manual.as_deref(),
                Some(pack_manual(ruleset, id).as_str()),
                "{ruleset} `{id}`: manual must match pack verbatim"
            );
            assert!(entry.spell.is_some(), "{ruleset} `{id}`: spell metadata");
        }

        // vampiric-touch
        let vt = ability(&registry, "vampiric-touch");
        assert_eq!(vt.range, Some(5));
        assert!(vt.concentration);
        assert_eq!(vt.duration.as_ref().and_then(|d| d.minutes), Some(1));
        let vt_target = vt.target.as_ref().unwrap();
        assert_eq!(vt_target.target_type, TargetType::Creature);
        assert_eq!(vt_target.side, Some(TargetSide::Enemy));
        assert_eq!(vt_target.count, Some(1));
        match &vt.effects[0] {
            Effect::Attack(atk) => {
                assert_eq!(atk.damage[0].dice.as_text(), "3d6");
                assert_eq!(atk.damage[0].damage_type.0, "necrotic");
                match &atk.on_hit[0] {
                    Effect::Heal(h) => {
                        assert!(h.dice.is_none());
                        assert!(h.half_damage_dealt);
                        assert_eq!(h.to, TargetRef::SelfTarget);
                    }
                    other => panic!("{ruleset} vampiric-touch on_hit: {other:?}"),
                }
            }
            other => panic!("{ruleset} vampiric-touch: {other:?}"),
        }
        let vt_meta = vt.spell.as_ref().unwrap();
        assert_eq!(vt_meta.school, Some(SpellSchool::Necromancy));
        let upcast = vt_meta.upcast.as_ref().unwrap();
        for (slot, dice) in [
            (4, "4d6"),
            (5, "5d6"),
            (6, "6d6"),
            (7, "7d6"),
            (8, "8d6"),
            (9, "9d6"),
        ] {
            assert_eq!(
                upcast.dice_by_level.get(&slot).map(String::as_str),
                Some(dice)
            );
        }

        // greater-restoration
        let gr = ability(&registry, "greater-restoration");
        assert_eq!(gr.range, Some(5));
        assert!(!gr.concentration);
        let gr_target = gr.target.as_ref().unwrap();
        assert_eq!(gr_target.target_type, TargetType::Creature);
        assert_eq!(gr_target.side, Some(TargetSide::Ally));
        assert_eq!(gr_target.count, Some(1));
        match &gr.effects[0] {
            Effect::Choice(branches) => {
                assert_eq!(branches.len(), 4);
                assert!(branches[0].iter().any(
                    |e| matches!(e, Effect::AdjustExhaustion(a) if a.delta == -1 && a.to == TargetRef::Target)
                ));
                assert!(branches[1].iter().any(
                    |e| matches!(e, Effect::RemoveCondition(r) if r.condition == "charmed" && r.from == TargetRef::Target)
                ));
                assert!(branches[2].iter().any(
                    |e| matches!(e, Effect::RemoveCondition(r) if r.condition == "petrified" && r.from == TargetRef::Target)
                ));
                assert!(branches[3].iter().any(|e| matches!(e, Effect::Note(_))));
            }
            other => panic!("{ruleset} greater-restoration: {other:?}"),
        }
        let gr_meta = gr.spell.as_ref().unwrap();
        assert_eq!(gr_meta.school, Some(SpellSchool::Abjuration));
        let mat = gr_meta.components.material.as_ref().unwrap();
        assert_eq!(mat.cost_gp, Some(100));
        assert!(mat.consumed);
    }
}

// ---------------------------------------------------------------------------
// Vampiric Touch runtime contracts
// ---------------------------------------------------------------------------

#[test]
fn vampiric_touch_heals_caster_for_half_actual_damage_and_respects_miss_and_upcast() {
    for ruleset in EDITIONS {
        let mut saw_hit = false;
        let mut saw_miss = false;
        for seed in 0..128 {
            let mut state = state(ruleset);
            set_hp(&mut state, CASTER, 40);
            let foe_before = hp(&state, FOE);
            let log = cast(&mut state, "vampiric-touch", &[FOE], None, None, None, seed)
                .expect("vampiric-touch resolves");
            let dealt = foe_before - hp(&state, FOE);
            if dealt > 0 {
                saw_hit = true;
                assert_eq!(
                    hp(&state, CASTER),
                    40 + (dealt / 2),
                    "{ruleset}: caster heals floor(dealt/2) on hit (dealt={dealt})"
                );
                assert!(
                    log.iter().any(|l| l.contains("half of")),
                    "{ruleset}: half-damage heal logged: {log:?}"
                );
                assert!(
                    state.concentration.contains_key(CASTER),
                    "{ruleset}: concentration started"
                );
            } else {
                saw_miss = true;
                assert_eq!(hp(&state, CASTER), 40, "{ruleset}: no heal on miss");
            }
            if saw_hit && saw_miss {
                break;
            }
        }
        assert!(saw_hit && saw_miss, "{ruleset}: saw both hit and miss");

        // Resistance: caster heals half of damage *actually dealt* (after resistance).
        let mut saw_resisted_hit = false;
        for seed in 0..128 {
            let mut state = state(ruleset);
            set_hp(&mut state, CASTER, 40);
            let foe_before = hp(&state, RESISTANT_FOE);
            cast(
                &mut state,
                "vampiric-touch",
                &[RESISTANT_FOE],
                None,
                None,
                None,
                seed,
            )
            .expect("vampiric-touch vs resistant resolves");
            let dealt = foe_before - hp(&state, RESISTANT_FOE);
            if dealt > 0 {
                saw_resisted_hit = true;
                assert_eq!(
                    hp(&state, CASTER),
                    40 + (dealt / 2),
                    "{ruleset}: caster heals half of post-resistance damage (dealt={dealt})"
                );
                break;
            }
        }
        assert!(saw_resisted_hit, "{ruleset}: saw hit on resistant foe");

        // Upcast to slot 5 scales attack damage to 5d6 and still heals caster half dealt.
        let mut saw_upcast_hit = false;
        for seed in 0..128 {
            let mut state = state(ruleset);
            set_hp(&mut state, CASTER, 30);
            let foe_before = hp(&state, FOE);
            let log = cast(
                &mut state,
                "vampiric-touch",
                &[FOE],
                None,
                Some(5),
                None,
                seed,
            )
            .expect("slot-5 vampiric-touch resolves");
            let dealt = foe_before - hp(&state, FOE);
            if dealt > 0 {
                saw_upcast_hit = true;
                assert!(
                    log.iter().any(|l| l.contains("5d6(")),
                    "{ruleset}: upcast 5d6: {log:?}"
                );
                assert_eq!(hp(&state, CASTER), 30 + (dealt / 2), "{ruleset}");
                assert_eq!(slots(&state, "spell-slot-5"), 1, "{ruleset}");
                break;
            }
        }
        assert!(saw_upcast_hit, "{ruleset}: saw upcast hit");
    }
}

// ---------------------------------------------------------------------------
// Greater Restoration runtime contracts
// ---------------------------------------------------------------------------

#[test]
fn greater_restoration_gates_material_and_option_and_settles_all_four_branches() {
    for ruleset in EDITIONS {
        // Negative 1: missing --option rejected with zero side effects.
        let mut st = state(ruleset);
        let err = cast(
            &mut st,
            "greater-restoration",
            &[ALLY],
            None,
            None,
            Some("diamond dust worth 100 gp"),
            1,
        )
        .expect_err("missing --option rejected");
        assert!(
            format!("{err:#}").contains("--option"),
            "{ruleset}: {err:#}"
        );
        assert_eq!(slots(&st, "spell-slot-5"), 2, "{ruleset}: slot untouched");
        assert!(
            !st.combatants[index(&st, CASTER)].action_used,
            "{ruleset}: action untouched"
        );

        // Negative 2: out-of-range --option 5 rejected with zero side effects.
        let err = cast(
            &mut st,
            "greater-restoration",
            &[ALLY],
            Some(5),
            None,
            Some("diamond dust worth 100 gp"),
            1,
        )
        .expect_err("out-of-range --option rejected");
        assert!(
            format!("{err:#}").contains("out of range"),
            "{ruleset}: {err:#}"
        );
        assert_eq!(slots(&st, "spell-slot-5"), 2, "{ruleset}: slot untouched");

        // Negative 3: missing --material rejected with zero side effects.
        let err = cast(
            &mut st,
            "greater-restoration",
            &[ALLY],
            Some(1),
            None,
            None,
            1,
        )
        .expect_err("missing --material rejected");
        assert!(
            format!("{err:#}").contains("--material"),
            "{ruleset}: {err:#}"
        );
        assert_eq!(slots(&st, "spell-slot-5"), 2, "{ruleset}: slot untouched");
        assert!(
            !st.combatants[index(&st, CASTER)].action_used,
            "{ruleset}: action untouched"
        );

        // Option 1a: exhaustion 3 -> 2 (condition remains).
        let mut st = state(ruleset);
        add_cond(&mut st, ALLY, "exhaustion", Some(3));
        assert_eq!(st.combatants[index(&st, ALLY)].exhaustion_level, 3);
        let log = cast(
            &mut st,
            "greater-restoration",
            &[ALLY],
            Some(1),
            None,
            Some("diamond dust worth 100 gp"),
            1,
        )
        .expect("option 1 reduces exhaustion 3->2");
        assert_eq!(
            st.combatants[index(&st, ALLY)].exhaustion_level,
            2,
            "{ruleset}"
        );
        assert!(has_condition(&st, ALLY, "exhaustion"), "{ruleset}");
        assert!(
            log.iter().any(|l| l.contains("MATERIAL CONSUMED")),
            "{ruleset}: {log:?}"
        );

        // Option 1b: exhaustion 1 -> 0 (condition cleared).
        let mut st = state(ruleset);
        add_cond(&mut st, ALLY, "exhaustion", Some(1));
        cast(
            &mut st,
            "greater-restoration",
            &[ALLY],
            Some(1),
            None,
            Some("diamond dust worth 100 gp"),
            1,
        )
        .expect("option 1 reduces exhaustion 1->0");
        assert_eq!(
            st.combatants[index(&st, ALLY)].exhaustion_level,
            0,
            "{ruleset}"
        );
        assert!(!has_condition(&st, ALLY, "exhaustion"), "{ruleset}");

        // Option 1c: exhaustion 0 -> 0 (clamped no-op).
        let mut st = state(ruleset);
        let log = cast(
            &mut st,
            "greater-restoration",
            &[ALLY],
            Some(1),
            None,
            Some("diamond dust worth 100 gp"),
            1,
        )
        .expect("option 1 at exhaustion 0 is a no-op");
        assert_eq!(
            st.combatants[index(&st, ALLY)].exhaustion_level,
            0,
            "{ruleset}"
        );
        assert!(
            log.iter().any(|l| l.contains("remains at level 0")),
            "{ruleset}: {log:?}"
        );

        // Option 2: removes charmed.
        let mut st = state(ruleset);
        add_cond(&mut st, ALLY, "charmed", None);
        assert!(has_condition(&st, ALLY, "charmed"));
        cast(
            &mut st,
            "greater-restoration",
            &[ALLY],
            Some(2),
            None,
            Some("diamond dust worth 100 gp"),
            1,
        )
        .expect("option 2 removes charmed");
        assert!(!has_condition(&st, ALLY, "charmed"), "{ruleset}");

        // Option 3: removes petrified.
        let mut st = state(ruleset);
        add_cond(&mut st, ALLY, "petrified", None);
        assert!(has_condition(&st, ALLY, "petrified"));
        cast(
            &mut st,
            "greater-restoration",
            &[ALLY],
            Some(3),
            None,
            Some("diamond dust worth 100 gp"),
            1,
        )
        .expect("option 3 removes petrified");
        assert!(!has_condition(&st, ALLY, "petrified"), "{ruleset}");

        // Option 4: logs manual note for curse / ability-score / HP-max reduction.
        let mut st = state(ruleset);
        let log = cast(
            &mut st,
            "greater-restoration",
            &[ALLY],
            Some(4),
            None,
            Some("diamond dust worth 100 gp"),
            1,
        )
        .expect("option 4 logs manual note");
        assert!(
            log.iter()
                .any(|l| l.contains("MANUAL:") && l.contains("curse")),
            "{ruleset}: {log:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Static validation (`content check`) negative cases
// ---------------------------------------------------------------------------

#[test]
fn content_check_rejects_invalid_heal_and_zero_delta_exhaustion() {
    let mut registry = load("2024");

    let both_heal: Ability = from_value(json!({
        "id": "bad-heal-both",
        "activation": "action",
        "effects": [{"heal": {"dice": "1d8", "half_damage_dealt": true}}]
    }));
    let neither_heal: Ability = from_value(json!({
        "id": "bad-heal-neither",
        "activation": "action",
        "effects": [{"heal": {}}]
    }));
    let zero_exhaustion: Ability = from_value(json!({
        "id": "bad-exhaustion-zero",
        "activation": "action",
        "effects": [{"adjust_exhaustion": {"delta": 0}}]
    }));

    registry
        .abilities
        .insert(both_heal.id.clone(), both_heal, source());
    registry
        .abilities
        .insert(neither_heal.id.clone(), neither_heal, source());
    registry
        .abilities
        .insert(zero_exhaustion.id.clone(), zero_exhaustion, source());

    let report = check::check(&registry);
    let errors: Vec<String> = report.errors().map(|e| e.message.clone()).collect();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("bad-heal-both") && m.contains("cannot specify both")),
        "expected both-fields heal error, got: {errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|m| m.contains("bad-heal-neither") && m.contains("must specify either")),
        "expected empty heal error, got: {errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|m| m.contains("bad-exhaustion-zero") && m.contains("must be non-zero")),
        "expected zero-delta exhaustion error, got: {errors:?}"
    );
}
