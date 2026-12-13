//! B2a-4b: the AI prefers a safe cell when two candidate destinations score the
//! same (`docs/SPELLCASTING.md` §11.7; Z-49, DEC-B2-19).
//!
//! Synthetic content only: the "zone" is constructed directly in the state and
//! is harmful only through its `difficult_terrain` tag.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;

use combat_sim::ai::Ai;
use combat_sim::content::schema::ZoneTag;
use combat_sim::content::{ContentRegistry, ContentSources};
use combat_sim::dice::DiceRng;
use combat_sim::space::Position;
use combat_sim::state::{ActiveZone, EncounterState, NewEncounter, ZoneGeometry, ZoneOrigin};

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/engine")
        .join(relative)
}

fn registry() -> ContentRegistry {
    ContentSources {
        campaign: Some(fixture("manifest.yaml")),
        ..ContentSources::default()
    }
    .load()
    .expect("engine fixture campaign should load")
}

fn encounter_state() -> EncounterState {
    let options = NewEncounter {
        encounter: "ai-fight".to_string(),
        party: vec!["ai-striker".to_string()],
        party_zone: None,
        adds: Vec::new(),
        in_lair: false,
    };
    EncounterState::from_encounter(registry(), &options).expect("fixture encounter should build")
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn install_grid(state: &mut EncounterState) {
    let scene = serde_json::from_value(json!({
        "id": "hazard-grid",
        "name": "Hazard Grid",
        "mode": "grid",
        "light": "bright",
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["............"; 12]
        }
    }))
    .expect("scene");
    state.scene = Some(Arc::new(scene));
    state.rebuild_caches();
}

fn begin(state: &mut EncounterState, name: &str) {
    let actor = index(state, name);
    state.initiative = vec![actor, index(state, "Dummy X")];
    state.turn = 0;
    state.round = 1;
    state.outcome = None;
    let speed = state.combatants[actor].base_speed();
    let combatant = &mut state.combatants[actor];
    combatant.action_used = false;
    combatant.bonus_action_used = false;
    combatant.speed_left = speed;
    combatant.reaction_round = None;
    combatant.opening_used = false;
}

/// A fixed 5 ft sphere at `cell`; harmful only when tagged `difficult_terrain`.
fn install_zone(state: &mut EncounterState, cell: (i32, i32), harmful: bool) {
    state.zones.push(ActiveZone {
        id: "test-hazard-1".into(),
        ability: "test-hazard".into(),
        source: None,
        cast_level: None,
        geometry: ZoneGeometry::Area {
            shape: combat_sim::space::AreaShape::Sphere,
            size_ft: 5,
            width_ft: None,
        },
        origin: ZoneOrigin::Fixed {
            position: Position::cell(cell.0, cell.1),
            facing: None,
        },
        follow_caster: false,
        tags: if harmful {
            vec![ZoneTag::DifficultTerrain]
        } else {
            Vec::new()
        },
        dc: None,
        remaining_rounds: None,
        concentration: false,
        fired: Default::default(),
        created_round: 1,
        side: None,
        anchored: true,
        immune: Vec::new(),
        manual: None,
        damage_pool_remaining: None,
        charge_stacks: 0,
    });
}

#[derive(Debug, Default)]
struct ScriptedRng {
    values: VecDeque<u32>,
}

impl ScriptedRng {
    fn new(values: &[u32]) -> Self {
        Self {
            values: values.iter().copied().collect(),
        }
    }
}

impl DiceRng for ScriptedRng {
    fn roll_die(&mut self, sides: u32) -> u32 {
        self.values
            .pop_front()
            .unwrap_or_else(|| panic!("scripted RNG ran out while rolling d{sides}"))
    }
}

/// Runs one AI turn and returns the striker's final grid cell.
fn run(state: &mut EncounterState) -> (i32, i32) {
    begin(state, "Striker X");
    let ai = Ai::prepare(state);
    let mut rng = ScriptedRng::new(&[15, 5]);
    let mut log = Vec::new();
    ai.take_turn(state, &mut rng, &mut log)
        .expect("AI turn should resolve");
    let striker = index(state, "Striker X");
    let cell = state.combatants[striker]
        .cell()
        .expect("striker is on the grid");
    (cell[0], cell[1])
}

fn scenario(hazard_at: Option<(i32, i32, bool)>) -> EncounterState {
    let mut state = encounter_state();
    install_grid(&mut state);
    let striker = index(&state, "Striker X");
    let dummy = index(&state, "Dummy X");
    state.combatants[striker].set_cell(5, 6, "open");
    state.combatants[dummy].set_cell(7, 6, "open");
    if let Some((x, y, harmful)) = hazard_at {
        install_zone(&mut state, (x, y), harmful);
    }
    state
}

#[test]
fn z49_equal_scores_prefer_the_cell_outside_a_harmful_zone() {
    // Baseline: no zone, so the first tied candidate wins.
    let mut baseline = scenario(None);
    let chosen = run(&mut baseline);

    // A harmless zone on the winning cell keeps the pick byte-identical.
    let mut harmless = scenario(Some((chosen.0, chosen.1, false)));
    assert_eq!(
        run(&mut harmless),
        chosen,
        "a non-harmful zone must not change the destination"
    );

    // The same zone, now harmful, must move the pick off that cell.
    let mut harmful = scenario(Some((chosen.0, chosen.1, true)));
    let safe = run(&mut harmful);
    assert_ne!(
        safe, chosen,
        "a harmful zone must not win the tie at ({}, {})",
        chosen.0, chosen.1
    );
    assert!(
        !harmful
            .zones
            .iter()
            .filter(|zone| zone.tags.contains(&ZoneTag::DifficultTerrain))
            .any(|zone| matches!(
                &zone.origin,
                ZoneOrigin::Fixed { position: Position::Cell { x, y }, .. }
                    if (*x, *y) == safe
            )),
        "the chosen cell is outside the harmful zone"
    );
}

#[test]
fn z49_uniform_threat_keeps_the_baseline_destination() {
    // Cover every grid cell with one harmful zone: the threat is 1 for every
    // candidate, so the tie-break never fires and the baseline still wins.
    let mut baseline = scenario(None);
    let chosen = run(&mut baseline);

    let mut covered = scenario(None);
    for x in 0..12 {
        for y in 0..12 {
            install_zone(&mut covered, (x, y), true);
        }
    }
    assert_eq!(
        run(&mut covered),
        chosen,
        "uniform threat must keep the legacy destination"
    );
}
