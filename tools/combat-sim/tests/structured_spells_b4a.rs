//! B4a structured L6-9 instant spells: Circle of Death, Disintegrate,
//! Freezing Sphere, Heal, Finger of Death, Fire Storm, Sunburst and Meteor
//! Swarm (`docs/decisions/2026-12-10-batch-3-l6-9-spells-design.md` §5 rows
//! B4-01..B4-14, Issue #556).
//!
//! The content is the real `LetsPlay/Rules/combat` layer; the grid scene,
//! caster and probes are synthetic so every cell and side is known.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::schema::{
    Ability, CastingUnit, Creature, Effect, Encounter, SaveEndsAt, Scene, SpellSchool, TargetSide,
    TargetType,
};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, AddConditionOptions, UseOptions};
use combat_sim::service::{self, CastRequest, Context};
use combat_sim::space::{AreaShape, CellPos, Footprint, Position, SpatialPose};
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
const SRD_2014_OVERLAY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2014/srd/srd-spells.yaml"
);

const EDITIONS: [&str; 2] = ["2014", "2024"];
const B4A_SPELLS: [&str; 8] = [
    "circle-of-death",
    "disintegrate",
    "freezing-sphere",
    "heal",
    "finger-of-death",
    "fire-storm",
    "sunburst",
    "meteor-swarm",
];
const NO_UPCAST: [&str; 4] = ["finger-of-death", "fire-storm", "sunburst", "meteor-swarm"];

const CASTER: &str = "Caster";
const ALLY: &str = "Ally";
const FOE_IN: &str = "Foe In";
const FOE_NEAR: &str = "Foe Near";
const FOE_OUT: &str = "Foe Out";

fn source() -> ContentSource {
    ContentSource::new("synthetic-b4a", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B4a content should deserialize")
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
    let pack: serde_json::Value = serde_json::from_str(&text).expect("pack json");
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

/// Caster at (1,1), ally beside it. `Foe In` sits 65 ft east, beyond a 60-ft
/// sphere centred on it but inside every spell's range; `Foe Near` is 5 ft
/// west of the centre; `Foe Out` is 95 ft north of the centre.
fn members() -> Vec<Value> {
    vec![
        json!({"creature": "b4a-caster", "name": CASTER, "pos": [1, 1]}),
        json!({"creature": "b4a-ally", "name": ALLY, "pos": [2, 1]}),
        json!({"creature": "b4a-foe", "name": FOE_IN, "pos": [14, 1]}),
        json!({"creature": "b4a-foe", "name": FOE_NEAR, "pos": [13, 1]}),
        json!({"creature": "b4a-foe", "name": FOE_OUT, "pos": [14, 20]}),
    ]
}

fn fight(ruleset: &str) -> EncounterState {
    let mut registry = load(ruleset);

    let scene: Scene = from_value(json!({
        "id": "b4a-grid",
        "name": "B4a Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(40); 40]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster: Creature = from_value(json!({
        "id": "b4a-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 17,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 6,
        "abilities": {"str": 10, "dex": 12, "con": 16, "int": 16, "wis": 12, "cha": 10},
        "spellcasting": {"ability": "int", "attack": 9, "dc": 17},
        "resources": {
            "spell-slot-1": {"max": 4, "recharge": "long"},
            "spell-slot-6": {"max": 2, "recharge": "long"},
            "spell-slot-7": {"max": 2, "recharge": "long"},
            "spell-slot-8": {"max": 2, "recharge": "long"},
            "spell-slot-9": {"max": 2, "recharge": "long"}
        },
        "actions": [
            {"ref": "sanctuary"},
            {"ref": "circle-of-death"},
            {"ref": "disintegrate"},
            {"ref": "freezing-sphere"},
            {"ref": "heal"},
            {"ref": "finger-of-death"},
            {"ref": "fire-storm"},
            {"ref": "sunburst"},
            {"ref": "meteor-swarm"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let ally: Creature = from_value(json!({
        "id": "b4a-ally",
        "name": "Ally",
        "kind": "pc",
        "side": "party",
        "level": 9,
        "ac": 15,
        "hp": 100,
        "speed": {"walk": 30},
        "init_bonus": 1,
        "prof": 4,
        "abilities": {"str": 12, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10}
    }));
    registry.creatures.insert(ally.id.clone(), ally, source());

    let foe: Creature = from_value(json!({
        "id": "b4a-foe",
        "name": "Foe",
        "kind": "monster",
        "side": "enemy",
        "ac": 12,
        "hp": 200,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "prof": 2,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 8, "wis": 8, "cha": 8}
    }));
    registry.creatures.insert(foe.id.clone(), foe, source());

    let encounter: Encounter = from_value(json!({
        "id": "b4a-fight",
        "name": "B4a Fight",
        "scene": "b4a-grid",
        "party_zone": "floor",
        "members": members()
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b4a-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("B4a encounter builds");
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

fn reset_turn(state: &mut EncounterState) {
    let caster = index(state, CASTER);
    state.combatants[caster].action_used = false;
    state.combatants[caster].bonus_action_used = false;
    state.combatants[caster].speed_left = 30;
}

fn cast_with_seed(
    state: &mut EncounterState,
    ability: &str,
    targets: &[&str],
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
            targets: targets.iter().map(|name| name.to_string()).collect(),
            slot_level: slot,
            material: material.map(str::to_string),
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )?;
    Ok(log)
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

fn add_condition(state: &mut EncounterState, name: &str, condition: &str) {
    let mut rng = seeded_rng(1);
    let mut log = Vec::new();
    engine::add_condition(
        state,
        name,
        condition,
        &AddConditionOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|error| panic!("add condition {condition} to {name}: {error}"));
}

fn line_with<'a>(log: &'a [String], needle: &str) -> Option<&'a String> {
    log.iter().find(|line| line.contains(needle))
}

fn lines_with<'a>(log: &'a [String], needle: &str) -> Vec<&'a String> {
    log.iter().filter(|line| line.contains(needle)).collect()
}

// ---------------------------------------------------------------------------
// Data layer: B4-25 (manual verbatim, handwritten source, placeholder gone)
// ---------------------------------------------------------------------------

#[test]
fn b4_25_data_resolves_from_the_handwritten_layer_and_matches_the_packs() {
    for ruleset in EDITIONS {
        let registry = load(ruleset);
        let expected_file = format!("{ruleset}/spells.yaml");
        for id in B4A_SPELLS {
            let entry = ability(&registry, id);
            assert!(entry.todo.is_empty(), "{ruleset} `{id}`: todo");
            assert!(
                entry.spell.is_some(),
                "{ruleset} `{id}`: handwritten layer needs spell metadata"
            );
            assert_eq!(
                entry.manual.as_deref(),
                Some(pack_manual(ruleset, id).as_str()),
                "{ruleset} `{id}`: manual must be the pack text verbatim"
            );
            let source = registry
                .source_of(combat_sim::content::ItemKind::Ability, id)
                .unwrap_or_else(|| panic!("{ruleset} `{id}` source"));
            assert!(
                source.path.ends_with(&expected_file)
                    || source.path.ends_with(expected_file.replace('/', "\\")),
                "{ruleset} `{id}` should come from {expected_file}: {}",
                source.path.display()
            );
            let spell = entry.spell.as_ref().unwrap();
            assert_eq!(
                i32::from(spell.level),
                entry.slot_level.unwrap_or(0),
                "{ruleset} `{id}`: level agrees with slot_level"
            );
            if NO_UPCAST.contains(&id) {
                assert!(
                    spell.upcast.is_none(),
                    "{ruleset} `{id}`: no upcast table on purpose"
                );
            }
        }
        // Meteor Swarm's pack range parses as 1 mile; the handwritten layer
        // keeps feet so the engine can range-check it (DEC-B4-17).
        assert_eq!(ability(&registry, "meteor-swarm").range, Some(5280));
        assert_eq!(
            ability(&registry, "meteor-swarm")
                .spell
                .as_ref()
                .unwrap()
                .range_text
                .as_deref(),
            Some("1 mile")
        );
    }

    let overlay = fs::read_to_string(SRD_2014_OVERLAY).expect("read 2014 srd-spells.yaml");
    for id in B4A_SPELLS {
        assert!(
            !overlay.contains(&format!("\n  id: {id}\n")),
            "2014/srd/srd-spells.yaml must not keep a `{id}` placeholder"
        );
    }
}

// ---------------------------------------------------------------------------
// B4-01 / B4-02 / B4-03: Circle of Death
// ---------------------------------------------------------------------------

fn circle_dice(ruleset: &str) -> &'static str {
    if ruleset == "2014" {
        "8d6"
    } else {
        "8d8"
    }
}

#[test]
fn b4_01_circle_of_death_saves_each_creature_in_the_sphere() {
    for ruleset in EDITIONS {
        let dice = circle_dice(ruleset);
        let (mut saw_fail, mut saw_pass) = (false, false);
        for seed in 0..128 {
            let mut state = fight(ruleset);
            let log = cast_with_seed(
                &mut state,
                "circle-of-death",
                &[FOE_IN],
                None,
                Some("black pearl powder worth 500 gp"),
                seed,
            )
            .expect("circle-of-death resolves");
            if log
                .iter()
                .any(|line| line.contains("Foe Near CON save") && line.ends_with("FAIL"))
            {
                saw_fail = true;
                let line = line_with(&log, "Foe Near takes ").expect("damage line");
                assert!(line.contains(&format!("{dice}(")), "{ruleset}: {line}");
                assert!(line.contains("necrotic"), "{ruleset}: {line}");
                assert!(hp(&state, FOE_NEAR) < 200, "{ruleset}: failed save hurts");
            }
            if log
                .iter()
                .any(|line| line.contains("Foe Near CON save") && line.ends_with("PASS"))
            {
                saw_pass = true;
                let line = line_with(&log, "Foe Near takes ").expect("damage line");
                assert!(line.contains("x0.5"), "{ruleset}: half on success: {line}");
            }
            assert_eq!(
                hp(&state, CASTER),
                60,
                "{ruleset}: caster outside the sphere"
            );
            assert_eq!(
                hp(&state, FOE_OUT),
                200,
                "{ruleset}: outside creature untouched"
            );
            if saw_fail && saw_pass {
                break;
            }
        }
        assert!(saw_fail && saw_pass, "{ruleset}: saw both save outcomes");
    }
}

#[test]
fn b4_02_circle_of_death_upcasts_and_spends_the_chosen_slot() {
    for ruleset in EDITIONS {
        let per_edition = |slot: i32| match (ruleset, slot) {
            ("2014", 7) => "10d6",
            ("2014", 8) => "12d6",
            ("2014", 9) => "14d6",
            (_, 7) => "10d8",
            (_, 8) => "12d8",
            _ => "14d8",
        };
        for slot in [7, 8, 9] {
            let mut state = fight(ruleset);
            let log = cast_with_seed(
                &mut state,
                "circle-of-death",
                &[FOE_IN],
                Some(slot),
                Some("black pearl powder worth 500 gp"),
                5,
            )
            .unwrap_or_else(|error| panic!("{ruleset}: slot {slot}: {error}"));
            let dice = per_edition(slot);
            assert!(
                log.iter().any(|line| line.contains(&format!("{dice}("))),
                "{ruleset}: slot {slot} rolls {dice}: {log:?}"
            );
            let resource = format!("spell-slot-{slot}");
            assert_eq!(slots(&state, &resource), 1, "{ruleset}: {resource} spent");
            for other in [6, 7, 8, 9] {
                if other != slot {
                    let resource = format!("spell-slot-{other}");
                    assert_eq!(
                        slots(&state, &resource),
                        2,
                        "{ruleset}: {resource} untouched"
                    );
                }
            }
        }
    }
}

static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("combat-sim-b4a-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn service_context(ruleset: &str, label: &str) -> (Scratch, PathBuf, Context) {
    let scratch = Scratch::new(label);
    let state = fight(ruleset);
    let path = scratch.dir.join("b4a.state.json");
    state.save(&path).expect("save B4a state");
    let ctx = Context {
        sources: ContentSources {
            campaign: Some(manifest(ruleset).into()),
            ..ContentSources::default()
        },
        state: Some(path.clone()),
        save: Some(scratch.dir.clone()),
        seed: Some(7),
        player: false,
    };
    (scratch, path, ctx)
}

fn cast_request(
    ability: &str,
    targets: &[&str],
    slot: Option<i32>,
    material: Option<&str>,
    confirm_manual: Option<bool>,
) -> CastRequest {
    CastRequest {
        who: CASTER.to_string(),
        ability: ability.to_string(),
        targets: targets.iter().map(|target| target.to_string()).collect(),
        option: None,
        slot,
        material: material.map(str::to_string),
        ignore_components: false,
        confirm_manual,
        adv: false,
        dis: false,
        no_reactions: false,
        nonlethal: false,
        force: false,
        exempt: Vec::new(),
        unanchored: false,
        ring: false,
        side: None,
        facing: None,
        no_legendary_resist: false,
        use_legendary_resist: false,
        sustain: false,
    }
}

fn load_state(path: &Path) -> EncounterState {
    EncounterState::load(path).expect("load B4a state")
}

#[test]
fn b4_03_circle_of_death_refuses_without_slot_or_material() {
    for ruleset in EDITIONS {
        // No 6th-level slot: the service refuses and writes nothing.
        let (scratch, path, ctx) = service_context(ruleset, "circle-no-slot");
        {
            let mut state = load_state(&path);
            let caster = index(&state, CASTER);
            state.combatants[caster]
                .resource_mut("spell-slot-6")
                .expect("slot-6 resource")
                .current = 0;
            state.save(&path).expect("resave state");
        }
        let before = fs::read(&path).expect("read state bytes");
        let error = service::cast(
            &ctx,
            cast_request(
                "circle-of-death",
                &[FOE_IN],
                None,
                Some("black pearl powder worth 500 gp"),
                None,
            ),
        )
        .expect_err("no 6th-level slot is refused");
        assert!(
            format!("{error}").contains("cannot afford 1 spell-slot-6"),
            "{ruleset}: {error}"
        );
        assert_eq!(
            fs::read(&path).expect("read state bytes"),
            before,
            "{ruleset}: refused cast writes nothing"
        );
        drop(scratch);

        // Missing 500 gp material: refused with no action or slot spent.
        let mut state = fight(ruleset);
        let error = cast_with_seed(&mut state, "circle-of-death", &[FOE_IN], None, None, 7)
            .expect_err("500 gp material must be declared");
        assert!(
            format!("{error:#}").contains("--material"),
            "{ruleset}: {error:#}"
        );
        assert_eq!(
            slots(&state, "spell-slot-6"),
            2,
            "{ruleset}: slot untouched"
        );
        assert!(
            !state.combatants[index(&state, CASTER)].action_used,
            "{ruleset}: action untouched"
        );

        // Same-turn rule: a bonus-action levelled spell blocks this spell.
        let mut state = fight(ruleset);
        cast_with_seed(&mut state, "sanctuary", &[ALLY], None, None, 3)
            .expect("sanctuary resolves");
        let error = cast_with_seed(
            &mut state,
            "circle-of-death",
            &[FOE_IN],
            None,
            Some("black pearl powder worth 500 gp"),
            7,
        )
        .expect_err("same-turn rule still applies");
        let message = format!("{error}");
        if ruleset == "2014" {
            assert!(
                message.contains("bonus-action spell"),
                "{ruleset}: {message}"
            );
        } else {
            assert!(
                message.contains("only one spell slot"),
                "{ruleset}: {message}"
            );
        }
        assert_eq!(
            slots(&state, "spell-slot-6"),
            2,
            "{ruleset}: slot untouched"
        );
    }
}

// ---------------------------------------------------------------------------
// B4-04 / B4-05: Disintegrate
// ---------------------------------------------------------------------------

#[test]
fn b4_04_disintegrate_hits_one_enemy_and_deals_nothing_on_a_success() {
    for ruleset in EDITIONS {
        let (mut saw_fail, mut saw_pass) = (false, false);
        for seed in 0..128 {
            let mut state = fight(ruleset);
            let log = cast_with_seed(&mut state, "disintegrate", &[FOE_NEAR], None, None, seed)
                .expect("disintegrate resolves");
            if log
                .iter()
                .any(|line| line.contains("Foe Near DEX save") && line.ends_with("FAIL"))
            {
                saw_fail = true;
                let line = line_with(&log, "Foe Near takes ").expect("damage line");
                assert!(line.contains("10d6("), "{ruleset}: {line}");
                assert!(line.contains("+40"), "{ruleset}: flat bonus: {line}");
                assert!(line.contains("force"), "{ruleset}: {line}");
                assert!(hp(&state, FOE_NEAR) < 200, "{ruleset}: failed save hurts");
            }
            if log
                .iter()
                .any(|line| line.contains("Foe Near DEX save") && line.ends_with("PASS"))
            {
                saw_pass = true;
                assert_eq!(hp(&state, FOE_NEAR), 200, "{ruleset}: no half on a success");
            }
            if saw_fail && saw_pass {
                break;
            }
        }
        assert!(saw_fail && saw_pass, "{ruleset}: saw both save outcomes");

        // A non-enemy target is refused.
        let mut state = fight(ruleset);
        let error = cast_with_seed(&mut state, "disintegrate", &[ALLY], None, None, 7)
            .expect_err("ally is not an enemy");
        assert!(
            format!("{error:#}").contains("target side restriction"),
            "{ruleset}: {error:#}"
        );
        assert_eq!(
            slots(&state, "spell-slot-6"),
            2,
            "{ruleset}: slot untouched"
        );

        // 65 ft is beyond the 60 ft range.
        let mut state = fight(ruleset);
        let error = cast_with_seed(&mut state, "disintegrate", &[FOE_IN], None, None, 7)
            .expect_err("65 ft is out of range");
        assert!(
            format!("{error:#}").contains("out of range"),
            "{ruleset}: {error:#}"
        );
        assert!(
            !state.combatants[index(&state, CASTER)].action_used,
            "{ruleset}: action untouched"
        );
    }
}

#[test]
fn b4_05_disintegrate_upcast_table_covers_slots_seven_to_nine() {
    for ruleset in EDITIONS {
        for (slot, dice) in [(7, "13d6"), (8, "16d6"), (9, "19d6")] {
            let mut state = fight(ruleset);
            let log = cast_with_seed(&mut state, "disintegrate", &[FOE_NEAR], Some(slot), None, 5)
                .unwrap_or_else(|error| panic!("{ruleset}: slot {slot}: {error}"));
            assert!(
                log.iter().any(|line| line.contains(&format!("{dice}("))),
                "{ruleset}: slot {slot} rolls {dice}: {log:?}"
            );
            assert!(
                log.iter().any(|line| line.contains("+40")),
                "{ruleset}: slot {slot} keeps the flat bonus: {log:?}"
            );
            let resource = format!("spell-slot-{slot}");
            assert_eq!(slots(&state, &resource), 1, "{ruleset}: {resource} spent");
        }
        // No gap: every requested slot resolves instead of refusing to guess.
        let spell = ability(&load(ruleset), "disintegrate")
            .spell
            .clone()
            .unwrap();
        let table = spell.upcast.unwrap().dice_by_level;
        assert_eq!(table.keys().copied().collect::<Vec<_>>(), vec![7, 8, 9]);
    }
}

// ---------------------------------------------------------------------------
// B4-06: Freezing Sphere
// ---------------------------------------------------------------------------

#[test]
fn b4_06_freezing_sphere_deals_cold_and_upcasts_to_12d6() {
    for ruleset in EDITIONS {
        let (mut saw_fail, mut saw_pass) = (false, false);
        for seed in 0..128 {
            let mut state = fight(ruleset);
            let log = cast_with_seed(&mut state, "freezing-sphere", &[FOE_IN], None, None, seed)
                .expect("freezing-sphere resolves");
            if log
                .iter()
                .any(|line| line.contains("Foe Near CON save") && line.ends_with("FAIL"))
            {
                saw_fail = true;
                let line = line_with(&log, "Foe Near takes ").expect("damage line");
                assert!(line.contains("10d6("), "{ruleset}: {line}");
                assert!(line.contains("cold"), "{ruleset}: {line}");
            }
            if log
                .iter()
                .any(|line| line.contains("Foe Near CON save") && line.ends_with("PASS"))
            {
                saw_pass = true;
                let line = line_with(&log, "Foe Near takes ").expect("damage line");
                assert!(line.contains("x0.5"), "{ruleset}: half: {line}");
            }
            if saw_fail && saw_pass {
                break;
            }
        }
        assert!(saw_fail && saw_pass, "{ruleset}: saw both save outcomes");

        let mut state = fight(ruleset);
        let log = cast_with_seed(&mut state, "freezing-sphere", &[FOE_IN], Some(8), None, 5)
            .expect("slot-8 freezing-sphere resolves");
        assert!(
            log.iter().any(|line| line.contains("12d6(")),
            "{ruleset}: slot 8 rolls 12d6: {log:?}"
        );
        assert_eq!(slots(&state, "spell-slot-8"), 1, "{ruleset}: slot 8 spent");

        let registry = load(ruleset);
        let classes: Vec<&str> = ability(&registry, "freezing-sphere")
            .spell
            .as_ref()
            .unwrap()
            .classes
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(
            classes,
            match ruleset {
                "2014" => vec!["wizard"],
                _ => vec!["sorcerer", "wizard"],
            },
            "{ruleset}: class list"
        );
    }
}

// ---------------------------------------------------------------------------
// B4-07 / B4-08: Heal
// ---------------------------------------------------------------------------

#[test]
fn b4_07_heal_restores_70_and_removes_the_edition_conditions() {
    for ruleset in EDITIONS {
        let mut state = fight(ruleset);
        set_hp(&mut state, ALLY, 20);
        for condition in ["blinded", "deafened", "poisoned"] {
            add_condition(&mut state, ALLY, condition);
        }
        let log =
            cast_with_seed(&mut state, "heal", &[ALLY], None, None, 7).expect("heal resolves");
        assert!(
            line_with(&log, "Ally regains 70 HP").is_some(),
            "{ruleset}: {log:?}"
        );
        assert_eq!(hp(&state, ALLY), 90, "{ruleset}: 20 + 70");
        assert!(
            !has_condition(&state, ALLY, "blinded"),
            "{ruleset}: blinded removed"
        );
        assert!(
            !has_condition(&state, ALLY, "deafened"),
            "{ruleset}: deafened removed"
        );
        assert_eq!(
            has_condition(&state, ALLY, "poisoned"),
            ruleset == "2014",
            "{ruleset}: poisoned is a 2024 removal only"
        );

        // Capped at maximum HP.
        let mut state = fight(ruleset);
        set_hp(&mut state, ALLY, 60);
        let log =
            cast_with_seed(&mut state, "heal", &[ALLY], None, None, 7).expect("heal resolves");
        assert_eq!(hp(&state, ALLY), 100, "{ruleset}: capped at max HP");
        assert!(
            line_with(&log, "Ally regains 40 HP").is_some(),
            "{ruleset}: capped healing logged: {log:?}"
        );
    }
}

#[test]
fn b4_08_heal_upcast_and_edition_school() {
    for ruleset in EDITIONS {
        let mut state = fight(ruleset);
        set_hp(&mut state, ALLY, 10);
        let log = cast_with_seed(&mut state, "heal", &[ALLY], Some(8), None, 7)
            .expect("slot-8 heal resolves");
        assert!(
            line_with(&log, "Ally regains 90 HP").is_some(),
            "{ruleset}: slot 8 heals 90: {log:?}"
        );
        assert_eq!(hp(&state, ALLY), 100, "{ruleset}: 10 + 90");
        assert_eq!(slots(&state, "spell-slot-8"), 1, "{ruleset}: slot 8 spent");

        let spell = ability(&load(ruleset), "heal").spell.clone().unwrap();
        assert_eq!(
            spell.school,
            Some(if ruleset == "2014" {
                SpellSchool::Evocation
            } else {
                SpellSchool::Abjuration
            }),
            "{ruleset}: heal school"
        );
        assert_eq!(spell.casting_time.unit, CastingUnit::Action);
    }
}

// ---------------------------------------------------------------------------
// B4-09: Finger of Death
// ---------------------------------------------------------------------------

#[test]
fn b4_09_finger_of_death_deals_7d8_plus_30_and_needs_confirmation_to_upcast() {
    for ruleset in EDITIONS {
        let (mut saw_fail, mut saw_pass) = (false, false);
        for seed in 0..128 {
            let mut state = fight(ruleset);
            let log = cast_with_seed(&mut state, "finger-of-death", &[FOE_NEAR], None, None, seed)
                .expect("finger-of-death resolves");
            if log
                .iter()
                .any(|line| line.contains("Foe Near CON save") && line.ends_with("FAIL"))
            {
                saw_fail = true;
                let line = line_with(&log, "Foe Near takes ").expect("damage line");
                assert!(line.contains("7d8("), "{ruleset}: {line}");
                assert!(line.contains("+30"), "{ruleset}: {line}");
                assert!(line.contains("necrotic"), "{ruleset}: {line}");
            }
            if log
                .iter()
                .any(|line| line.contains("Foe Near CON save") && line.ends_with("PASS"))
            {
                saw_pass = true;
                let line = line_with(&log, "Foe Near takes ").expect("damage line");
                assert!(line.contains("x0.5"), "{ruleset}: half: {line}");
            }
            if saw_fail && saw_pass {
                break;
            }
        }
        assert!(saw_fail && saw_pass, "{ruleset}: saw both save outcomes");

        // No upcast table: slot 8 needs manual confirmation.
        let (scratch, path, ctx) = service_context(ruleset, "finger-upcast-denied");
        let before = fs::read(&path).expect("read state bytes");
        let error = service::cast(
            &ctx,
            cast_request("finger-of-death", &[FOE_NEAR], Some(8), None, Some(false)),
        )
        .expect_err("unconfirmed unmodelled upcast is rejected");
        assert!(
            format!("{error}").contains("needs manual settlement"),
            "{ruleset}: {error}"
        );
        assert_eq!(
            fs::read(&path).expect("read state bytes"),
            before,
            "{ruleset}: unconfirmed upcast writes nothing"
        );
        drop(scratch);

        let (scratch, path, ctx) = service_context(ruleset, "finger-upcast-ok");
        let response = service::cast(
            &ctx,
            cast_request("finger-of-death", &[FOE_NEAR], Some(8), None, Some(true)),
        )
        .expect("confirmed upcast resolves");
        assert!(
            response
                .lines
                .iter()
                .any(|line| line.contains("UPCAST NOT MODELED")),
            "{ruleset}: {response:?}"
        );
        assert!(
            response.lines.iter().any(|line| line.contains("7d8(")),
            "{ruleset}: base dice kept: {response:?}"
        );
        let saved = load_state(&path);
        assert_eq!(slots(&saved, "spell-slot-8"), 1, "{ruleset}: slot spent");
        drop(scratch);
    }
}

// ---------------------------------------------------------------------------
// B4-10: Fire Storm
// ---------------------------------------------------------------------------

#[test]
fn b4_10_fire_storm_is_a_30_foot_cube_with_7d10() {
    for ruleset in EDITIONS {
        let registry = load(ruleset);
        let entry = ability(&registry, "fire-storm");
        let area = entry.area.as_ref().expect("fire-storm area");
        assert_eq!(area.shape, Some(AreaShape::Cube), "{ruleset}: cube");
        assert_eq!(area.radius, 30, "{ruleset}: 30 ft cube");
        let notes = entry.notes.as_deref().unwrap_or_default();
        assert!(notes.contains("30-foot cube"), "{ruleset}: notes: {notes}");

        let (mut saw_fail, mut saw_pass) = (false, false);
        for seed in 0..128 {
            let mut state = fight(ruleset);
            let log = cast_with_seed(&mut state, "fire-storm", &[FOE_IN], None, None, seed)
                .expect("fire-storm resolves");
            let damage_lines: Vec<&String> = log
                .iter()
                .filter(|line| line.contains(" damage ("))
                .collect();
            if log
                .iter()
                .any(|line| line.contains("DEX save") && line.ends_with("FAIL"))
            {
                saw_fail = true;
                let line = damage_lines
                    .iter()
                    .find(|line| line.contains("7d10("))
                    .unwrap_or_else(|| panic!("{ruleset}: 7d10 damage line missing: {log:?}"));
                assert!(line.contains("fire"), "{ruleset}: {line}");
            }
            if log
                .iter()
                .any(|line| line.contains("DEX save") && line.ends_with("PASS"))
            {
                saw_pass = true;
                assert!(
                    damage_lines.iter().any(|line| line.contains("x0.5")),
                    "{ruleset}: half on success: {log:?}"
                );
            }
            if saw_fail && saw_pass {
                break;
            }
        }
        assert!(saw_fail && saw_pass, "{ruleset}: saw both save outcomes");
    }
}

// ---------------------------------------------------------------------------
// B4-11 / B4-12: Sunburst
// ---------------------------------------------------------------------------

#[test]
fn b4_11_sunburst_blinds_and_the_end_of_turn_save_ends_it() {
    for ruleset in EDITIONS {
        let mut removed = false;
        for seed in 0..256 {
            let mut state = fight(ruleset);
            let log = cast_with_seed(&mut state, "sunburst", &[FOE_IN], None, None, seed)
                .expect("sunburst resolves");
            if !has_condition(&state, FOE_NEAR, "blinded") {
                continue;
            }
            let line = line_with(&log, "Foe Near takes ").expect("damage line");
            assert!(line.contains("12d6("), "{ruleset}: {line}");
            assert!(line.contains("radiant"), "{ruleset}: {line}");

            // Caster(0) -> Ally(1) -> Foe In(2) -> Foe Near(3): three advances
            // start its turn; the fourth ends it and triggers the repeat save.
            let mut rng = seeded_rng(seed + 1000);
            let mut turns = Vec::new();
            for _ in 0..3 {
                engine::next_turn(&mut state, &mut rng, &mut turns).expect("next turn");
            }
            assert!(
                has_condition(&state, FOE_NEAR, "blinded"),
                "{ruleset}: still blinded during its turn"
            );
            engine::next_turn(&mut state, &mut rng, &mut turns).expect("end of foe turn");
            let repeat = line_with(&turns, "Foe Near save to end blinded")
                .unwrap_or_else(|| panic!("{ruleset}: repeat save missing: {turns:?}"));
            if repeat.ends_with("PASS") {
                assert!(
                    !has_condition(&state, FOE_NEAR, "blinded"),
                    "{ruleset}: passed save removes blinded"
                );
                removed = true;
                break;
            }
            assert!(
                has_condition(&state, FOE_NEAR, "blinded"),
                "{ruleset}: failed save keeps blinded"
            );
        }
        assert!(removed, "{ruleset}: found a repeat save that ends blinded");
    }
}

#[test]
fn b4_12_sunburst_success_is_half_damage_without_blindness() {
    for ruleset in EDITIONS {
        let mut saw_pass = false;
        for seed in 0..128 {
            let mut state = fight(ruleset);
            let log = cast_with_seed(&mut state, "sunburst", &[FOE_IN], None, None, seed)
                .expect("sunburst resolves");
            if log
                .iter()
                .any(|line| line.contains("Foe Near CON save") && line.ends_with("PASS"))
            {
                saw_pass = true;
                let line = line_with(&log, "Foe Near takes ").expect("damage line");
                assert!(line.contains("x0.5"), "{ruleset}: half: {line}");
                assert!(
                    !has_condition(&state, FOE_NEAR, "blinded"),
                    "{ruleset}: a success applies no blinded"
                );
                break;
            }
        }
        assert!(saw_pass, "{ruleset}: found a successful save");
        let notes = ability(&load(ruleset), "sunburst")
            .notes
            .clone()
            .unwrap_or_default();
        if ruleset == "2014" {
            assert!(notes.contains("disadvantage"), "2014 notes: {notes}");
        }
        assert!(notes.contains("darkness"), "{ruleset} notes: {notes}");
    }
}

// ---------------------------------------------------------------------------
// B4-13 / B4-14: Meteor Swarm
// ---------------------------------------------------------------------------

#[test]
fn b4_13_meteor_swarm_rolls_fire_and_bludgeoning_and_halves_both() {
    for ruleset in EDITIONS {
        let (mut saw_fail, mut saw_pass) = (false, false);
        for seed in 0..128 {
            let mut state = fight(ruleset);
            let log = cast_with_seed(&mut state, "meteor-swarm", &[FOE_IN], None, None, seed)
                .expect("meteor-swarm resolves");
            if log
                .iter()
                .any(|line| line.contains("Foe In DEX save") && line.ends_with("FAIL"))
            {
                saw_fail = true;
                let damages: Vec<&String> = lines_with(&log, "Foe In takes ")
                    .into_iter()
                    .filter(|line| line.contains(" damage ("))
                    .collect();
                assert_eq!(damages.len(), 2, "{ruleset}: two segments: {log:?}");
                assert!(
                    damages
                        .iter()
                        .any(|line| line.contains("20d6(") && line.contains("fire")),
                    "{ruleset}: fire segment: {log:?}"
                );
                assert!(
                    damages
                        .iter()
                        .any(|line| line.contains("20d6(") && line.contains("bludgeoning")),
                    "{ruleset}: bludgeoning segment: {log:?}"
                );
            }
            if log
                .iter()
                .any(|line| line.contains("Foe In DEX save") && line.ends_with("PASS"))
            {
                saw_pass = true;
                let damages: Vec<&String> = lines_with(&log, "Foe In takes ")
                    .into_iter()
                    .filter(|line| line.contains(" damage ("))
                    .collect();
                assert_eq!(
                    damages.iter().filter(|line| line.contains("x0.5")).count(),
                    2,
                    "{ruleset}: both segments halve: {log:?}"
                );
            }
            if saw_fail && saw_pass {
                break;
            }
        }
        assert!(saw_fail && saw_pass, "{ruleset}: saw both save outcomes");
    }
}

#[test]
fn b4_14_meteor_swarm_range_is_5280_feet_and_needs_a_ninth_level_slot() {
    for ruleset in EDITIONS {
        let registry = load(ruleset);
        let entry = ability(&registry, "meteor-swarm");
        assert_eq!(entry.range, Some(5280), "{ruleset}: range in feet");
        assert_eq!(
            entry.spell.as_ref().unwrap().range_text.as_deref(),
            Some("1 mile"),
            "{ruleset}: range text"
        );

        let (scratch, path, ctx) = service_context(ruleset, "meteor-no-slot");
        {
            let mut state = load_state(&path);
            let caster = index(&state, CASTER);
            state.combatants[caster]
                .resource_mut("spell-slot-9")
                .expect("slot-9 resource")
                .current = 0;
            state.save(&path).expect("resave state");
        }
        let before = fs::read(&path).expect("read state bytes");
        let error = service::cast(
            &ctx,
            cast_request("meteor-swarm", &[FOE_IN], None, None, None),
        )
        .expect_err("no 9th-level slot is refused");
        assert!(
            format!("{error}").contains("cannot afford 1 spell-slot-9"),
            "{ruleset}: {error}"
        );
        assert_eq!(
            fs::read(&path).expect("read state bytes"),
            before,
            "{ruleset}: refused cast writes nothing"
        );
        drop(scratch);
    }
}

// ---------------------------------------------------------------------------
// Data-level edition differences that the rows above rely on.
// ---------------------------------------------------------------------------

#[test]
fn b4_edition_differences_live_only_in_the_data() {
    let y2014 = load("2014");
    let y2024 = load("2024");
    for (registry, label) in [(&y2014, "2014"), (&y2024, "2024")] {
        let sunburst = ability(registry, "sunburst");
        let target = sunburst.target.as_ref().unwrap();
        assert_eq!(target.target_type, TargetType::Zone);
        assert_eq!(
            sunburst.area.as_ref().unwrap().shape,
            Some(AreaShape::Sphere)
        );
        let Effect::Save(save) = &sunburst.effects[0] else {
            panic!("{label}: sunburst save missing");
        };
        assert!(save.half, "{label}: sunburst half on a success");
        assert!(save.on_fail.iter().any(|effect| matches!(
            effect,
            Effect::ApplyCondition(apply)
                if apply.condition == "blinded"
                    && apply.save_ends.as_ref().is_some_and(|ends| {
                        ends.at == SaveEndsAt::EndOfTurn && ends.ability.as_str() == "con"
                    })
        )));

        let meteor = ability(registry, "meteor-swarm");
        let Effect::Save(save) = &meteor.effects[0] else {
            panic!("{label}: meteor-swarm save missing");
        };
        assert!(save.half, "{label}: meteor-swarm half on a success");
        let damages: Vec<_> = save
            .on_fail
            .iter()
            .filter_map(|effect| match effect {
                Effect::Damage(damage) => {
                    Some((damage.dice.as_text(), damage.damage_type.0.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            damages,
            vec![
                ("20d6".to_string(), "fire".to_string()),
                ("20d6".to_string(), "bludgeoning".to_string())
            ],
            "{label}: meteor-swarm segments"
        );
    }

    let heal14 = ability(&y2014, "heal");
    let heal24 = ability(&y2024, "heal");
    assert_eq!(
        heal14.target.as_ref().unwrap().side,
        Some(TargetSide::Ally),
        "heal targets an ally"
    );
    assert_eq!(
        heal14
            .effects
            .iter()
            .filter(|effect| matches!(effect, Effect::RemoveCondition(_)))
            .count(),
        2,
        "2014 heal removes blinded and deafened"
    );
    assert_eq!(
        heal24
            .effects
            .iter()
            .filter(|effect| matches!(effect, Effect::RemoveCondition(_)))
            .count(),
        3,
        "2024 heal also removes poisoned"
    );
}
