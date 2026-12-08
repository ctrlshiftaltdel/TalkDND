//! B2b-4: Spike Growth two-edition data and the per-5-feet movement trigger on
//! the real rule sets (`docs/SPELLCASTING.md` §11.1.4, §11.3, §11.5, §11.6,
//! §11.7; Z-12, Z-22, plus the no-upcast-table regression pin).
//!
//! The content is the real `LetsPlay/Rules/combat` layer; the scene, caster and
//! foes are synthetic so positions are known cells.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::schema::{Creature, Effect, Encounter, Scene, TargetType, ZoneTag};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, MoveTarget, UseOptions};
use combat_sim::space::{AreaShape, CellPos, FlightState, Footprint, SpatialPose, VerticalState};
use combat_sim::state::{EncounterState, NewEncounter, ZoneGeometry};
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

const MANUAL_2024: &str = "The ground is camouflaged as natural terrain; a creature that cannot see the area when the spell is cast must use a Search action and succeed on a Wisdom (Perception or Survival) check against the spell save DC to recognize it before entering, settled by the DM.";

fn source() -> ContentSource {
    ContentSource::new("synthetic-spike-growth", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic spike-growth content should deserialize")
}

fn manifest(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn load_ruleset(ruleset: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest(ruleset).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|error| panic!("{ruleset}: real ruleset should load: {error}"))
}

fn grid_scene() -> Scene {
    from_value(json!({
        "id": "spike-grid",
        "name": "Spike Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["...................."; 20]
        }
    }))
}

fn caster() -> Creature {
    from_value(json!({
        "id": "spike-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 3,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 10, "wis": 16, "cha": 10},
        "spellcasting": {"ability": "wis", "attack": 6, "dc": 15},
        "resources": {
            "spell-slot-2": {"max": 3, "recharge": "long"},
            "spell-slot-3": {"max": 2, "recharge": "long"}
        },
        "actions": [{"ref": "spike-growth"}, {"ref": "spike-shove"}]
    }))
}

fn foe(id: &str, name: &str, hp: i32) -> Creature {
    from_value(json!({
        "id": id,
        "name": name,
        "kind": "monster",
        "side": "enemy",
        "ac": 12,
        "hp": hp,
        "speed": {"walk": 30, "fly": 30},
        "init_bonus": 0,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }))
}

/// A synthetic forced-move action so Z-22 can shove a creature through the
/// real Spike Growth zone without inventing spell data.
fn shove() -> combat_sim::content::schema::Ability {
    from_value(json!({
        "id": "spike-shove",
        "name": "Spike Shove",
        "activation": "action",
        "range": 150,
        "target": {"type": "creature", "count": 1},
        "effects": [{"forced_move": {"distance": 15, "direction": "away"}}]
    }))
}

fn grid_registry(ruleset: &str, members: Vec<Value>) -> ContentRegistry {
    let mut registry = load_ruleset(ruleset);
    let scene = grid_scene();
    registry.scenes.insert(scene.id.clone(), scene, source());
    let caster = caster();
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());
    let ability = shove();
    registry
        .abilities
        .insert(ability.id.clone(), ability, source());
    for (id, name, hp) in [("spike-foe", "Foe", 200), ("spike-flyer", "Flyer", 200)] {
        let creature = foe(id, name, hp);
        registry
            .creatures
            .insert(creature.id.clone(), creature, source());
    }
    let encounter: Encounter = from_value(json!({
        "id": "spike-fight",
        "name": "Spike Fight",
        "scene": "spike-grid",
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn build_state(ruleset: &str, scene_members: Vec<Value>) -> EncounterState {
    let registry = grid_registry(ruleset, scene_members);
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "spike-fight".into(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("spike-growth encounter builds");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    state
}

fn grid_state(ruleset: &str, foe: (i32, i32)) -> EncounterState {
    build_state(
        ruleset,
        vec![
            json!({"creature": "spike-caster", "name": "Caster", "pos": [0, 0]}),
            json!({"creature": "spike-foe", "name": "Foe", "pos": [foe.0, foe.1]}),
        ],
    )
}

fn two_foe_grid_state(ruleset: &str, ground: (i32, i32), flying: (i32, i32)) -> EncounterState {
    let mut state = build_state(
        ruleset,
        vec![
            json!({"creature": "spike-caster", "name": "Caster", "pos": [0, 0]}),
            json!({"creature": "spike-foe", "name": "Foe", "pos": [ground.0, ground.1]}),
            json!({"creature": "spike-flyer", "name": "Flyer", "pos": [flying.0, flying.1]}),
        ],
    );
    let flyer = index(&state, "Flyer");
    state.combatants[flyer].vertical = Some(VerticalState {
        flight: FlightState::Flying,
        altitude_ft: 10,
        fall_distance_ft: 0,
    });
    state.combatants[flyer].pose = Some(SpatialPose {
        cell: CellPos {
            x: flying.0,
            y: flying.1,
            z: 10,
        },
        footprint: Footprint::ONE,
        facing: None,
    });
    state
}

fn zone_graph_state(ruleset: &str) -> EncounterState {
    let mut registry = load_ruleset(ruleset);
    let scene: Scene = from_value(json!({
        "id": "spike-graph",
        "name": "Spike Graph",
        "mode": "zones",
        "zones": [{"id": "west"}, {"id": "mid"}, {"id": "east"}, {"id": "far"}],
        "edges": [
            {"a": "west", "b": "mid", "distance": 3},
            {"a": "mid", "b": "east", "distance": 3},
            {"a": "east", "b": "far", "distance": 3}
        ]
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());
    let caster = caster();
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());
    let ability = shove();
    registry
        .abilities
        .insert(ability.id.clone(), ability, source());
    let creature = foe("spike-foe", "Foe", 200);
    registry
        .creatures
        .insert(creature.id.clone(), creature, source());
    let encounter: Encounter = from_value(json!({
        "id": "spike-graph-fight",
        "name": "Spike Graph Fight",
        "scene": "spike-graph",
        "party_zone": "west",
        "members": [
            {"creature": "spike-caster", "name": "Caster", "zone": "west"},
            {"creature": "spike-foe", "name": "Foe", "zone": "west"}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "spike-graph-fight".into(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("spike-growth zone graph builds");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    state
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn ready(state: &mut EncounterState, name: &str) {
    let actor = index(state, name);
    state.combatants[actor].action_used = false;
    state.combatants[actor].bonus_action_used = false;
    state.combatants[actor].speed_left = 60;
}

fn cast(state: &mut EncounterState, center: &str, slot: Option<i32>) -> Vec<String> {
    ready(state, "Caster");
    let mut rng = seeded_rng(7);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        "spike-growth",
        &UseOptions {
            targets: vec![center.to_string()],
            slot_level: slot,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|error| panic!("cast spike-growth at {center}: {error}"));
    log
}

fn next_turn(state: &mut EncounterState, rng: &mut dyn combat_sim::dice::DiceRng) -> Vec<String> {
    let mut log = Vec::new();
    engine::next_turn(state, rng, &mut log).expect("next turn");
    log
}

fn move_to(state: &mut EncounterState, who: &str, x: i32, y: i32) -> Vec<String> {
    ready(state, who);
    move_to_now(state, who, x, y)
}

fn move_to_now(state: &mut EncounterState, who: &str, x: i32, y: i32) -> Vec<String> {
    let mut rng = seeded_rng(11);
    let mut log = Vec::new();
    engine::move_to(
        state,
        who,
        &MoveTarget::Cell(x, y),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|error| panic!("{who} moves to {x},{y}: {error}"));
    log
}

fn move_cost(state: &mut EncounterState, who: &str, x: i32, y: i32) -> (Vec<String>, i32) {
    ready(state, who);
    let actor = index(state, who);
    let before = state.combatants[actor].speed_left;
    let log = move_to_now(state, who, x, y);
    (log, before - state.combatants[actor].speed_left)
}

fn move_zone(state: &mut EncounterState, who: &str, zone: &str) -> Vec<String> {
    ready(state, who);
    let mut rng = seeded_rng(13);
    let mut log = Vec::new();
    engine::move_to(
        state,
        who,
        &MoveTarget::Zone(zone.to_string()),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|error| panic!("{who} moves to {zone}: {error}"));
    log
}

fn damage_lines(log: &[String]) -> Vec<&String> {
    log.iter()
        .filter(|line| line.contains("piercing ("))
        .collect()
}

fn assert_geometry(state: &EncounterState) {
    assert_eq!(state.zones.len(), 1, "one spike-growth zone");
    assert_eq!(
        state.zones[0].geometry,
        ZoneGeometry::Area {
            shape: AreaShape::Sphere,
            size_ft: 20,
            width_ft: None,
        },
        "spike-growth must be a 20 ft sphere"
    );
}

// ---------------------------------------------------------------------------
// Z-22: `on_move` settles once per full 5 ft of actual displacement.
// ---------------------------------------------------------------------------

#[test]
fn z22_on_move_settles_once_per_five_feet_and_never_on_enter() {
    for edition in ["2014", "2024"] {
        let mut state = grid_state(edition, (10, 14));
        cast(&mut state, "10,10", None);
        assert_geometry(&state);
        let foe = index(&state, "Foe");
        let before = state.combatants[foe].hp;

        // Three 5 ft steps all land inside the 20 ft sphere: 15 ft of actual
        // displacement settles three 2d4 instances and nothing on entry.
        let log = move_to(&mut state, "Foe", 10, 11);
        assert_eq!(
            damage_lines(&log).len(),
            3,
            "{edition}: 15 ft must settle three on_move ticks: {log:?}"
        );
        assert!(
            !log.iter().any(|line| line.contains("save:")),
            "{edition}: the data has no on_enter, so entering settles no save: {log:?}"
        );
        assert!(
            state.combatants[foe].hp < before,
            "{edition}: on_move damage must reduce HP"
        );
    }
}

#[test]
fn z22_standing_still_takes_no_damage() {
    for edition in ["2014", "2024"] {
        let mut state = grid_state(edition, (10, 10));
        cast(&mut state, "10,10", None);
        let foe = index(&state, "Foe");
        let before = state.combatants[foe].hp;
        let mut rng = seeded_rng(23);

        // Two consecutive turns starting and ending inside the zone without
        // moving: the data has no turn trigger, so HP is unchanged.
        let mut log = next_turn(&mut state, &mut rng);
        log.extend(next_turn(&mut state, &mut rng));
        assert_eq!(
            state.combatants[foe].hp, before,
            "{edition}: standing still must not take damage: {log:?}"
        );
        assert!(
            damage_lines(&log).is_empty(),
            "{edition}: no on_move without movement: {log:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Z-12: difficult terrain doubles the cost for ground movement only.
// ---------------------------------------------------------------------------

#[test]
fn z12_difficult_terrain_doubles_cost_for_ground_not_flying() {
    for edition in ["2014", "2024"] {
        let mut state = two_foe_grid_state(edition, (13, 10), (10, 13));
        cast(&mut state, "10,10", None);

        // Ground Foe: three 5 ft steps inside the zone cost 30 ft.
        let (_, ground_spent) = move_cost(&mut state, "Foe", 10, 10);
        assert_eq!(
            ground_spent, 30,
            "{edition}: three difficult-terrain steps must cost 30 ft"
        );

        // Flying Flyer: the same three steps cost only 15 ft.
        let (_, fly_spent) = move_cost(&mut state, "Flyer", 10, 10);
        assert_eq!(
            fly_spent, 15,
            "{edition}: a flying creature ignores ground difficult terrain"
        );
    }
}

// ---------------------------------------------------------------------------
// Z-22: `on_move` does not look at flight; a flying creature still settles.
// ---------------------------------------------------------------------------

#[test]
fn z22_flying_creature_still_takes_on_move_damage() {
    for edition in ["2014", "2024"] {
        let mut state = two_foe_grid_state(edition, (13, 10), (10, 13));
        cast(&mut state, "10,10", None);
        let flyer = index(&state, "Flyer");
        let before = state.combatants[flyer].hp;

        let log = move_to(&mut state, "Flyer", 10, 10);
        assert_eq!(
            damage_lines(&log).len(),
            3,
            "{edition}: flying movement still settles three on_move ticks: {log:?}"
        );
        assert!(
            state.combatants[flyer].hp < before,
            "{edition}: flying does not exempt a creature from on_move"
        );
    }
}

// ---------------------------------------------------------------------------
// Z-22: forced movement settles by actual displacement.
// ---------------------------------------------------------------------------

#[test]
fn z22_forced_move_settles_by_displacement() {
    for edition in ["2014", "2024"] {
        // Caster due west of the foe so "away" is straight east and every
        // 5 ft landing stays inside the 20 ft sphere.
        let mut state = build_state(
            edition,
            vec![
                json!({"creature": "spike-caster", "name": "Caster", "pos": [0, 10]}),
                json!({"creature": "spike-foe", "name": "Foe", "pos": [10, 10]}),
            ],
        );
        cast(&mut state, "10,10", None);
        ready(&mut state, "Caster");

        let mut rng = seeded_rng(37);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "spike-shove",
            &UseOptions {
                targets: vec!["Foe".into()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("shove the foe through the zone");

        // Shoved 15 ft away from the caster: three 5 ft steps inside the zone.
        assert_eq!(
            damage_lines(&log).len(),
            3,
            "{edition}: forced movement settles on_move per 5 ft: {log:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Z-22: a sub-5-ft remainder does not carry across move commands.
// ---------------------------------------------------------------------------

#[test]
fn z22_remainder_does_not_cross_move_commands() {
    // A 3 ft edge graph cannot express a "less than 5 ft" move on a 5 ft grid.
    let mut state = zone_graph_state("2024");
    cast(&mut state, "mid", None);
    assert_eq!(state.zones.len(), 1);

    // Three separate 3 ft commands: 9 ft total but never 5 ft in one command.
    let mut log = move_zone(&mut state, "Foe", "mid");
    log.extend(move_zone(&mut state, "Foe", "east"));
    log.extend(move_zone(&mut state, "Foe", "far"));
    assert!(
        damage_lines(&log).is_empty(),
        "sub-5-ft commands must not settle and must not bank a remainder: {log:?}"
    );

    // One command over the same 9 ft path settles floor(9 / 5) = 1 tick.
    let log = move_zone(&mut state, "Foe", "west");
    assert_eq!(
        damage_lines(&log).len(),
        1,
        "9 ft in a single command settles exactly once: {log:?}"
    );
}

// ---------------------------------------------------------------------------
// Z-22: no upcast table -> "UPCAST NOT MODELED" and base 2d4 dice.
// ---------------------------------------------------------------------------

#[test]
fn z22_upcast_without_a_table_keeps_the_base_dice() {
    for edition in ["2014", "2024"] {
        let mut state = grid_state(edition, (10, 14));
        let log = cast(&mut state, "10,10", Some(3));
        assert!(
            log.iter().any(|line| line.contains("UPCAST NOT MODELED")),
            "{edition}: a higher slot without a table is flagged: {log:?}"
        );
        assert_geometry(&state);

        let log = move_to(&mut state, "Foe", 10, 11);
        let damage = damage_lines(&log);
        assert_eq!(
            damage.len(),
            3,
            "{edition}: base effect still settles three ticks: {log:?}"
        );
        for line in damage {
            assert!(line.contains("2d4("), "{edition}: base 2d4 dice: {line}");
            assert!(
                !line.contains("3d4("),
                "{edition}: the higher slot adds no dice: {line}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Z-22 regression pin: `--slot` without `--confirm-manual` is refused.
// ---------------------------------------------------------------------------

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "combat-sim-spike-growth-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn state_path(&self) -> PathBuf {
        self.dir.join("spike.state.json")
    }

    fn write_state(&self, ruleset: &str) {
        grid_state(ruleset, (10, 14))
            .save(self.state_path())
            .expect("save spike-growth state");
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_combat-sim"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .arg("--state")
            .arg(self.state_path())
            .args(args)
            .output()
            .expect("failed to run combat-sim")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_success(output: &Output, context: &str) {
    assert!(
        output.status.success(),
        "{context} failed\nstdout:\n{}\nstderr:\n{}",
        stdout(output),
        stderr(output)
    );
}

#[test]
fn z22_upcast_requires_confirm_manual() {
    for edition in ["2014", "2024"] {
        let scratch = Scratch::new(edition);
        scratch.write_state(edition);
        let before = fs::read(scratch.state_path()).expect("read state");

        let refused = scratch.run(&["cast", "Caster", "spike-growth", "10,10", "--slot", "3"]);
        assert!(!refused.status.success(), "{edition}: unconfirmed upcast");
        assert!(
            stderr(&refused).contains("--confirm-manual"),
            "{edition}: {}\n{}",
            stdout(&refused),
            stderr(&refused)
        );
        assert_eq!(
            fs::read(scratch.state_path()).expect("read state"),
            before,
            "{edition}: a refused cast has no side effects"
        );

        let confirmed = scratch.run(&[
            "cast",
            "Caster",
            "spike-growth",
            "10,10",
            "--slot",
            "3",
            "--confirm-manual",
        ]);
        assert_success(&confirmed, "confirmed upcast");
        let text = stdout(&confirmed);
        assert!(text.contains("UPCAST NOT MODELED"), "{edition}: {text}");
        assert!(
            text.contains("ZONE CREATED: spike-growth-1"),
            "{edition}: {text}"
        );
    }
}

// ---------------------------------------------------------------------------
// Data layer: both editions pin the same 5 ft on_move zone shape.
// ---------------------------------------------------------------------------

fn pack_manual(path: &str, id: &str) -> String {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let pack: serde_json::Value = serde_json::from_str(&text).expect("pack json");
    pack["content"]["abilities"]
        .as_array()
        .expect("abilities array")
        .iter()
        .find(|entry| entry["id"].as_str() == Some(id))
        .and_then(|entry| entry["manual"].as_str())
        .unwrap_or_else(|| panic!("{id} manual missing from {path}"))
        .to_string()
}

#[test]
fn data_layer_pins_both_edition_zone_shapes() {
    for (edition, source) in [
        ("2014", "SRD 5.1 Spike Growth"),
        ("2024", "SRD 5.2.1 Spike Growth"),
    ] {
        let registry = load_ruleset(edition);
        let ability = registry
            .abilities
            .get("spike-growth")
            .unwrap_or_else(|| panic!("{edition} spike-growth"));
        assert_eq!(
            ability.target.as_ref().map(|target| target.target_type),
            Some(TargetType::Zone),
            "{edition} target"
        );
        assert_eq!(
            ability.area,
            Some(combat_sim::content::schema::AreaSpec {
                radius: 20,
                shape: Some(AreaShape::Sphere),
                width_ft: None,
            }),
            "{edition} area"
        );
        assert!(ability.concentration, "{edition} concentration");
        assert_eq!(
            ability
                .duration
                .as_ref()
                .and_then(|duration| duration.minutes),
            Some(10),
            "{edition} duration"
        );
        assert!(ability.effects.is_empty(), "{edition} effects");
        assert_eq!(ability.source.as_deref(), Some(source), "{edition} source");
        assert!(ability.todo.is_empty(), "{edition} todo");

        let zone = ability.zone.as_ref().expect("zone");
        assert_eq!(
            zone.area,
            combat_sim::content::schema::AreaSpec {
                radius: 20,
                shape: Some(AreaShape::Sphere),
                width_ft: None,
            },
            "{edition} zone area"
        );
        assert_eq!(zone.tags, [ZoneTag::DifficultTerrain], "{edition} tags");
        assert!(!zone.follow_caster, "{edition} follow_caster");
        assert!(!zone.enter_on_moved_into, "{edition} enter_on_moved_into");
        assert!(zone.movement.is_none(), "{edition} no zone move");
        let triggers = &zone.triggers;
        for (label, len) in [
            ("on_appear", triggers.on_appear.len()),
            ("on_enter", triggers.on_enter.len()),
            ("on_leave", triggers.on_leave.len()),
            ("on_turn_start", triggers.on_turn_start.len()),
            ("on_turn_end", triggers.on_turn_end.len()),
        ] {
            assert_eq!(len, 0, "{edition} {label} must be empty");
        }
        assert!(
            triggers.on_turn_end_side.is_none(),
            "{edition} on_turn_end_side must be absent"
        );
        let on_move = triggers.on_move.as_ref().expect("on_move");
        assert_eq!(on_move.per_feet, 5, "{edition} on_move per_feet");
        let [Effect::Damage(damage)] = on_move.effects.as_slice() else {
            panic!("{edition} on_move must be one bare damage effect");
        };
        assert_eq!(damage.dice.as_text(), "2d4", "{edition} on_move dice");
        assert_eq!(
            damage.damage_type.as_str(),
            "piercing",
            "{edition} on_move damage type"
        );

        match edition {
            "2014" => {
                let expected = pack_manual(PACK_2014, "spike-growth");
                assert_eq!(
                    ability.manual.as_deref(),
                    Some(expected.as_str()),
                    "2014 manual must stay verbatim with the pack"
                );
            }
            _ => assert_eq!(
                ability.manual.as_deref(),
                Some(MANUAL_2024),
                "2024 manual is the environment-committed camouflage clause"
            ),
        }
    }
}
