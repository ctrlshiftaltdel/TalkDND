//! P6 tactical utility planner tests.
//!
//! These tests are deliberately synthetic and generic: no campaign, spell,
//! monster or class names. They drive `Ai` through the explicit utility
//! strategy and compare it with the legacy heuristic so improvements and
//! non-improvements are both visible.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;

use combat_sim::ai::{
    self, Ai, AiStrategy, BehaviourRole, CandidateEvaluation, CandidateKind, MovePurpose,
    UtilityTerms, UtilityWeights, MAX_MOVEMENT_CANDIDATES,
};
use combat_sim::content::schema::{AiAssignment, AiParams, AiTargeting, ConditionDef, Cover};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice;
use combat_sim::state::{ActiveCondition, AddSpec, EncounterState, NewEncounter};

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

fn encounter_state(encounter: &str, party: &[&str], adds: &[(&str, &str, u32)]) -> EncounterState {
    let options = NewEncounter {
        encounter: encounter.to_string(),
        party: party.iter().map(|name| name.to_string()).collect(),
        party_zone: None,
        adds: adds
            .iter()
            .map(|(id, zone, count)| AddSpec {
                creature: id.to_string(),
                count: *count,
                zone: Some(zone.to_string()),
            })
            .collect(),
        in_lair: false,
    };
    EncounterState::from_encounter(registry(), &options).expect("fixture encounter should build")
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn begin(state: &mut EncounterState, name: &str) {
    let actor = index(state, name);
    state.initiative = vec![actor];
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

fn install_scene(state: &mut EncounterState, scene: serde_json::Value) {
    let scene = serde_json::from_value(scene).expect("synthetic scene should deserialize");
    state.scene = Some(Arc::new(scene));
    state.rebuild_caches();
}

fn set_cell(state: &mut EncounterState, name: &str, x: i32, y: i32) {
    let index = index(state, name);
    state.combatants[index].set_cell(x, y, "open");
}

fn grid_scene(rows: &[&str]) -> serde_json::Value {
    json!({
        "id": "tactics-grid",
        "name": "Tactics Grid",
        "mode": "grid",
        "light": "bright",
        "grid": {
            "cell": 5,
            "legend": {
                ".": {},
                "#": {"wall": true},
                "h": {"cover": "half"},
                "t": {"cover": "three_quarters"}
            },
            "rows": rows,
        }
    })
}

fn objective_scene() -> serde_json::Value {
    json!({
        "id": "tactics-objective",
        "name": "Tactics Objective",
        "mode": "zones",
        "light": "bright",
        "zones": [
            {"id": "alpha"},
            {"id": "beta"},
            {"id": "gamma"}
        ],
        "edges": [
            {"a": "alpha", "b": "beta", "distance": 5},
            {"a": "alpha", "b": "gamma", "distance": 30},
            {"a": "beta", "b": "gamma", "distance": 30}
        ],
        "objects": [
            {
                "id": "gate-lever",
                "zone": "alpha",
                "name": "Gate Lever",
                "interact": {
                    "effects": [
                        {"toggle_trigger": {"trigger": "gate", "enabled": false}}
                    ]
                }
            },
            {
                "id": "manual-notes",
                "zone": "alpha",
                "name": "Notes",
                "manual": "Only a human can adjudicate this."
            }
        ],
        "triggers": [
            {
                "id": "gate",
                "on": "on_enter_area",
                "zone": "beta",
                "effects": [{"note": "gate opened"}]
            }
        ]
    })
}

fn candidate_target(candidate: &CandidateEvaluation) -> Option<&str> {
    match &candidate.kind {
        CandidateKind::Action { target, .. } => target.as_deref(),
        CandidateKind::Move { .. } | CandidateKind::Interact { .. } | CandidateKind::Wait => None,
    }
}

fn candidate_action(candidate: &CandidateEvaluation) -> Option<&str> {
    match &candidate.kind {
        CandidateKind::Action { action_id, .. } => Some(action_id.as_str()),
        _ => None,
    }
}

fn add_unaware_condition(state: &mut EncounterState, target: &str) {
    let definition: ConditionDef = serde_json::from_value(json!({
        "id": "unaware-test",
        "flags": ["unaware"]
    }))
    .expect("condition should deserialize");
    let mut content = (*state.content).clone();
    content.conditions.insert(
        "unaware-test".to_string(),
        definition,
        ContentSource::new("synthetic-test", None),
    );
    state.content = Arc::new(content);
    let index = index(state, target);
    let condition: ActiveCondition = serde_json::from_value(json!({
        "condition": "unaware-test"
    }))
    .expect("active condition should deserialize");
    state.combatants[index].conditions.push(condition);
}

fn trigger_enabled(state: &EncounterState, id: &str) -> bool {
    let scene = state.scene.as_ref().expect("scene");
    let index = scene
        .triggers
        .iter()
        .position(|trigger| trigger.id.as_deref() == Some(id))
        .expect("trigger exists");
    state.trigger_enabled(&EncounterState::trigger_key(index, &scene.triggers[index]))
}

#[test]
fn utility_terms_have_explicit_weights() {
    let terms = UtilityTerms {
        expected_damage: 1.0,
        ally_risk_reduction: 1.0,
        healing: 1.0,
        control: 1.0,
        objective_progress: 1.0,
        resource_opportunity_cost: 1.0,
        cover_positioning: 1.0,
        cooperation: 1.0,
        retreat_alert_cost: 1.0,
        behaviour_consistency: 1.0,
        movement_cost: 1.0,
    };
    let weights = UtilityWeights {
        expected_damage: 1.0,
        ally_risk_reduction: 1.0,
        healing: 1.0,
        control: 1.0,
        objective_progress: 1.0,
        resource_opportunity_cost: 1.0,
        cover_positioning: 1.0,
        cooperation: 1.0,
        retreat_alert_cost: 1.0,
        behaviour_consistency: 1.0,
        movement_cost: 1.0,
    };
    // Eight positive terms minus three costs.
    assert!((terms.score(&weights) - 5.0).abs() < 1.0e-9);
    assert_eq!(UtilityWeights::DEFAULT, UtilityWeights::DEFAULT);
}

#[test]
fn preview_separates_profile_candidates_and_legality() {
    let mut state = encounter_state("ai-fight", &["ai-avaricious"], &[]);
    begin(&mut state, "Avaricious X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("utility plan");

    assert_eq!(plan.actor, index(&state, "Avaricious X"));
    assert_eq!(plan.profile.target.targeting, AiTargeting::Nearest);
    assert_eq!(plan.profile.role, BehaviourRole::Striker);
    assert!(plan
        .rejected
        .iter()
        .any(|rejected| rejected.action_id == "ai-costly" && rejected.reason.contains("resource")));
    let selected = plan.selected().expect("a candidate should be selected");
    assert!(matches!(selected.kind, CandidateKind::Action { .. }));
    assert_eq!(candidate_action(selected), Some("ai-cantrip"));
}

#[test]
fn target_profile_prefers_lowest_hp_when_configured() {
    let mut state = encounter_state("ai-fight", &["ai-ranger"], &[("ai-brute", "beta", 1)]);
    let dummy = index(&state, "Dummy X");
    state.combatants[dummy].hp = 7;
    begin(&mut state, "Ranger X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("utility plan");
    assert_eq!(plan.profile.target.targeting, AiTargeting::LowestHp);
    let selected = plan.selected().expect("candidate");
    assert_eq!(candidate_target(selected), Some("Dummy X"));
}

#[test]
fn candidate_generation_skips_dormant_dead_and_unaware_targets() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[("ai-brute", "beta", 1)]);
    begin(&mut state, "Striker X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);

    let dummy = index(&state, "Dummy X");
    state.combatants[dummy].dormant = true;
    let plan = ai.preview_turn(&state).expect("utility plan");
    assert!(!plan
        .candidates
        .iter()
        .any(|candidate| candidate_target(candidate) == Some("Dummy X")));

    state.combatants[dummy].dormant = false;
    state.combatants[dummy].dead = true;
    let plan = ai.preview_turn(&state).expect("utility plan");
    assert!(!plan
        .candidates
        .iter()
        .any(|candidate| candidate_target(candidate) == Some("Dummy X")));

    state.combatants[dummy].dead = false;
    add_unaware_condition(&mut state, "Dummy X");
    let plan = ai.preview_turn(&state).expect("utility plan");
    assert!(!plan
        .candidates
        .iter()
        .any(|candidate| candidate_target(candidate) == Some("Dummy X")));
    assert!(plan
        .candidates
        .iter()
        .any(|candidate| candidate_target(candidate) == Some("Brute X")));
}

#[test]
fn fixed_seed_and_preview_order_are_deterministic() {
    let mut state = encounter_state("ai-fight", &["ai-ranger"], &[("ai-brute", "gamma", 1)]);
    begin(&mut state, "Ranger X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let first = ai.preview_turn(&state).expect("plan");
    let second = ai.preview_turn(&state).expect("plan");
    let describe = |plan: &ai::TacticalPlan| {
        plan.candidates
            .iter()
            .map(|candidate| (format!("{:?}", candidate.kind), candidate.score))
            .collect::<Vec<_>>()
    };
    assert_eq!(describe(&first), describe(&second));

    let mut first_state = state.clone();
    let mut second_state = state.clone();
    let first_ai = Ai::prepare_with(&first_state, AiStrategy::Utility);
    let second_ai = Ai::prepare_with(&second_state, AiStrategy::Utility);
    let mut first_rng = dice::seeded_rng(77);
    let mut second_rng = dice::seeded_rng(77);
    let mut first_log = Vec::new();
    let mut second_log = Vec::new();
    first_ai
        .take_turn(&mut first_state, &mut first_rng, &mut first_log)
        .expect("first turn");
    second_ai
        .take_turn(&mut second_state, &mut second_rng, &mut second_log)
        .expect("second turn");
    assert_eq!(
        first_log, second_log,
        "same seed and same state should produce the same turn"
    );
}

#[test]
fn hold_point_does_not_chase_beyond_leash() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[("ai-sentry", "beta", 1)]);
    let striker = index(&state, "Striker X");
    state.combatants[striker].set_zone("gamma");
    let dummy = index(&state, "Dummy X");
    state.combatants[dummy].set_zone("alpha");
    begin(&mut state, "Sentry X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("plan");
    assert_eq!(plan.profile.role, BehaviourRole::Guardian);
    assert!(!plan
        .candidates
        .iter()
        .any(|candidate| candidate_target(candidate) == Some("Striker X")));

    let mut rng = dice::seeded_rng(1);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log).expect("turn");
    assert_eq!(state.combatants[index(&state, "Sentry X")].zone, "beta");
    assert!(!log.iter().any(|line| line.contains("Sword Test")));
}

#[test]
fn retreat_uses_disengage_and_flee_zone() {
    let mut state = encounter_state(
        "ai-fight",
        &["ai-ranger", "ai-striker"],
        &[("ai-brute", "alpha", 1)],
    );
    let ranger = index(&state, "Ranger X");
    state.combatants[ranger].hp = 4;
    state.combatants[ranger].ai = Some(AiAssignment {
        template: "ai-coward".to_string(),
        params: None,
    });
    begin(&mut state, "Ranger X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("plan");
    assert_eq!(plan.profile.role, BehaviourRole::Retreat);
    assert!(plan.candidates.iter().any(|candidate| {
        matches!(
            &candidate.kind,
            CandidateKind::Move {
                purpose: MovePurpose::Retreat,
                ..
            }
        )
    }));
    assert!(plan.candidates.iter().any(|candidate| {
        candidate_action(candidate) == Some("ai-disengage")
            && matches!(
                &candidate.kind,
                CandidateKind::Action {
                    role: combat_sim::content::schema::AiRole::Defense,
                    ..
                }
            )
    }));

    let mut rng = dice::seeded_rng(3);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log).expect("turn");
    assert_eq!(state.combatants[ranger].zone, "gamma", "{log:?}");
    assert!(
        log.iter().any(|line| line.contains("Disengage Test")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("opportunity attack")),
        "{log:?}"
    );
}

#[test]
fn failed_retreat_falls_back_to_legacy() {
    let mut state = encounter_state(
        "ai-fight",
        &["ai-ranger", "ai-striker"],
        &[("ai-brute", "alpha", 1)],
    );
    let ranger = index(&state, "Ranger X");
    state.combatants[ranger].hp = 4;
    state.combatants[ranger].ai = Some(AiAssignment {
        template: "ai-coward".to_string(),
        params: None,
    });
    begin(&mut state, "Ranger X");
    // No defence candidate (bonus already spent) and no movement candidate
    // (zero speed): the fleeing branch must report failure, not a successful
    // no-op, so `take_turn` reaches the legacy fallback.
    state.combatants[ranger].bonus_action_used = true;
    state.combatants[ranger].speed_left = 0;
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let preview = ai.preview_turn(&state).expect("plan");
    assert!(!preview.candidates.iter().any(|candidate| {
        matches!(
            &candidate.kind,
            CandidateKind::Action {
                role: combat_sim::content::schema::AiRole::Defense,
                ..
            } | CandidateKind::Move {
                purpose: MovePurpose::Retreat,
                ..
            }
        )
    }));

    let mut rng = dice::seeded_rng(13);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log).expect("turn");
    assert!(
        log.iter()
            .any(|line| line.contains("using heuristic fallback")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("Disengage Test")),
        "{log:?}"
    );
    assert_eq!(state.combatants[ranger].zone, "alpha", "{log:?}");
}

#[test]
fn heal_downed_ally_scores_rescue() {
    let mut state = encounter_state("ai-fight", &["ai-healer", "ai-striker"], &[]);
    let striker = index(&state, "Striker X");
    state.combatants[striker].hp = 0;
    state.combatants[striker].death_saves.stable = true;
    begin(&mut state, "Healer X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("plan");
    let heal = plan
        .candidates
        .iter()
        .find(|candidate| candidate_action(candidate) == Some("ai-heal"))
        .expect("heal candidate");
    assert!(heal.terms.healing > 0.0);
    assert_eq!(candidate_target(heal), Some("Striker X"));

    let mut rng = dice::seeded_rng(4);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log).expect("turn");
    assert!(log.iter().any(|line| line.contains("Heal Test")), "{log:?}");
    assert!(state.combatants[striker].hp > 0);
}

#[test]
fn resource_conservation_keeps_the_limited_resource() {
    let mut state = encounter_state("ai-fight", &["ai-avaricious"], &[]);
    begin(&mut state, "Avaricious X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let mut rng = dice::seeded_rng(5);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log).expect("turn");
    assert!(
        log.iter().any(|line| line.contains("Cantrip Test")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("Costly Test")),
        "{log:?}"
    );
    let focus = state.combatants[index(&state, "Avaricious X")]
        .resources
        .get("focus")
        .expect("focus resource");
    assert_eq!(focus.current, 1);
}

#[test]
fn escort_profile_holds_with_ally_and_supports() {
    let mut state = encounter_state(
        "ai-fight",
        &["ai-healer", "ai-striker"],
        &[("ai-brute", "gamma", 1)],
    );
    let striker = index(&state, "Striker X");
    state.combatants[striker].hp = 10;
    let healer = index(&state, "Healer X");
    state.combatants[healer].set_zone("beta");
    state.combatants[striker].set_zone("beta");
    state.combatants[healer].ai = Some(AiAssignment {
        template: "ai-healer".to_string(),
        params: Some(AiParams {
            guard_zone: Some("beta".to_string()),
            leash: Some(5),
            ..AiParams::default()
        }),
    });
    begin(&mut state, "Healer X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("plan");
    assert_eq!(plan.profile.role, BehaviourRole::Escort);
    let mut rng = dice::seeded_rng(6);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log).expect("turn");
    assert_eq!(state.combatants[healer].zone, "beta");
    assert!(log.iter().any(|line| line.contains("Heal Test")), "{log:?}");
}

#[test]
fn cover_candidate_moves_into_cover() {
    let mut state = encounter_state("ai-fight", &["ai-ranger"], &[]);
    install_scene(
        &mut state,
        grid_scene(&[
            "#########",
            "#.......#",
            "#.h.....#",
            "#.......#",
            "#########",
        ]),
    );
    set_cell(&mut state, "Ranger X", 1, 2);
    set_cell(&mut state, "Dummy X", 6, 2);
    begin(&mut state, "Ranger X");
    let ranger = index(&state, "Ranger X");
    state.combatants[ranger].action_used = true;
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("plan");
    let selected = plan.selected().expect("candidate");
    assert!(matches!(
        &selected.kind,
        CandidateKind::Move {
            purpose: MovePurpose::Cover,
            ..
        }
    ));
    let mut rng = dice::seeded_rng(7);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log).expect("turn");
    let cell = state.combatants[ranger].cell().expect("grid cell");
    let scene = state.scene.as_ref().expect("scene");
    let grid = combat_sim::space::GridMap::parse(scene).expect("grid");
    let grid_cell = grid.cell_at(cell[0], cell[1]).expect("cell exists");
    assert_ne!(grid_cell.cover, Cover::None, "{log:?}");
}

#[test]
fn stop_objective_interacts_with_configured_object() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
    install_scene(&mut state, objective_scene());
    let striker = index(&state, "Striker X");
    state.combatants[striker].set_zone("alpha");
    let dummy = index(&state, "Dummy X");
    state.combatants[dummy].set_zone("gamma");
    begin(&mut state, "Striker X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("plan");
    let selected = plan.selected().expect("candidate");
    assert!(matches!(
        &selected.kind,
        CandidateKind::Interact { object_id, .. } if object_id == "gate-lever"
    ));
    assert!(
        plan.rejected
            .iter()
            .any(|rejected| rejected.action_id == "manual-notes"
                && rejected.reason.contains("manual"))
    );
    assert!(trigger_enabled(&state, "gate"));

    let mut rng = dice::seeded_rng(8);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log).expect("turn");
    assert!(
        log.iter().any(|line| line.contains("Gate Lever")),
        "{log:?}"
    );
    assert!(!trigger_enabled(&state, "gate"), "{log:?}");
}

#[test]
fn movement_candidates_are_capped_on_a_large_grid() {
    let mut state = encounter_state("ai-fight", &["ai-ranger"], &[]);
    let mut rows = Vec::new();
    rows.push("###############".to_string());
    for _ in 0..13 {
        rows.push("#.............#".to_string());
    }
    rows.push("###############".to_string());
    let row_refs: Vec<&str> = rows.iter().map(String::as_str).collect();
    install_scene(&mut state, grid_scene(&row_refs));
    set_cell(&mut state, "Ranger X", 1, 1);
    set_cell(&mut state, "Dummy X", 13, 13);
    begin(&mut state, "Ranger X");
    let ranger = index(&state, "Ranger X");
    state.combatants[ranger].action_used = true;
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("plan");
    assert!(plan.movement_waypoint_count() > 0);
    assert!(plan.movement_waypoint_count() <= MAX_MOVEMENT_CANDIDATES);
}

#[test]
fn execution_revalidates_before_acting() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[("ai-brute", "beta", 1)]);
    begin(&mut state, "Striker X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("plan");
    let top = plan.candidates.first().expect("candidate");
    let top_target = candidate_target(top).expect("top target").to_string();
    let other = if top_target == "Dummy X" {
        "Brute X"
    } else {
        "Dummy X"
    };
    let top_index = index(&state, &top_target);
    state.combatants[top_index].dormant = true;
    let mut rng = dice::seeded_rng(9);
    let mut log = Vec::new();
    let acted = ai
        .execute_tactical_plan(&mut state, &plan, &mut rng, &mut log)
        .expect("execution should not panic");
    assert!(acted, "{log:?}");
    assert!(
        !log.iter().any(|line| line.contains(&top_target)),
        "the newly dormant target must not be used: {log:?}"
    );
    assert!(
        log.iter().any(|line| line.contains(other)),
        "the next candidate should be used: {log:?}"
    );
}

#[test]
fn utility_strategy_completes_a_synthetic_encounter() {
    let state = encounter_state("ai-fight", &["ai-striker"], &[]);
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let mut rng = dice::seeded_rng(31);
    let mut log = Vec::new();
    let outcome = combat_sim::sim::play(state, &ai, &mut rng, 20, &mut log)
        .expect("utility-driven encounter should not error");
    assert!(outcome.rounds >= 1);
    assert!(outcome.outcome.is_some() || outcome.timed_out, "{log:?}");
}

#[test]
fn quantitative_comparison_reports_improvement_and_parity() {
    // Objective completion: utility should use the configured interaction while
    // the legacy heuristic walks toward the enemy instead.
    let mut objective_state = encounter_state("ai-fight", &["ai-striker"], &[]);
    install_scene(&mut objective_state, objective_scene());
    let striker = index(&objective_state, "Striker X");
    objective_state.combatants[striker].set_zone("alpha");
    let dummy = index(&objective_state, "Dummy X");
    objective_state.combatants[dummy].set_zone("gamma");
    begin(&mut objective_state, "Striker X");

    let mut legacy_objective = objective_state.clone();
    let mut utility_objective = objective_state.clone();
    let legacy_ai = Ai::prepare_with(&legacy_objective, AiStrategy::LegacyHeuristic);
    let utility_ai = Ai::prepare_with(&utility_objective, AiStrategy::Utility);
    let mut rng = dice::seeded_rng(21);
    let mut log = Vec::new();
    legacy_ai
        .take_turn(&mut legacy_objective, &mut rng, &mut log)
        .expect("legacy turn");
    let legacy_completed = !trigger_enabled(&legacy_objective, "gate");
    let mut rng = dice::seeded_rng(21);
    utility_ai
        .take_turn(&mut utility_objective, &mut rng, &mut log)
        .expect("utility turn");
    let utility_completed = !trigger_enabled(&utility_objective, "gate");

    // Damage parity: the baseline melee turn should not get worse.
    let mut melee_state = encounter_state("ai-fight", &["ai-striker"], &[]);
    begin(&mut melee_state, "Striker X");
    let mut legacy_melee = melee_state.clone();
    let mut utility_melee = melee_state.clone();
    let legacy_ai = Ai::prepare_with(&legacy_melee, AiStrategy::LegacyHeuristic);
    let utility_ai = Ai::prepare_with(&utility_melee, AiStrategy::Utility);
    let mut rng = dice::seeded_rng(22);
    legacy_ai
        .take_turn(&mut legacy_melee, &mut rng, &mut log)
        .expect("legacy turn");
    let legacy_damage = 40 - legacy_melee.combatants[index(&legacy_melee, "Dummy X")].hp;
    let mut rng = dice::seeded_rng(22);
    utility_ai
        .take_turn(&mut utility_melee, &mut rng, &mut log)
        .expect("utility turn");
    let utility_damage = 40 - utility_melee.combatants[index(&utility_melee, "Dummy X")].hp;

    println!(
        "P6 comparison: objective legacy={legacy_completed} utility={utility_completed}; \
         melee damage legacy={legacy_damage} utility={utility_damage}"
    );
    assert!(utility_completed);
    assert!(!legacy_completed);
    assert_eq!(
        utility_damage, legacy_damage,
        "the utility planner must not regress the baseline attack turn"
    );
}

fn push_inline_ability(
    state: &mut EncounterState,
    actor_name: &str,
    ability_json: serde_json::Value,
) {
    let ability: combat_sim::content::schema::Ability =
        serde_json::from_value(ability_json).expect("synthetic ability should deserialize");
    let actor = index(state, actor_name);
    let creature = Arc::make_mut(&mut state.combatants[actor].creature);
    creature.actions.get_or_insert_with(Vec::new).push(
        combat_sim::content::schema::AbilityEntry::Inline(Box::new(ability)),
    );
}

fn apply_synthetic_condition(
    state: &mut EncounterState,
    target: &str,
    id: &str,
    def_json: serde_json::Value,
) {
    let definition: ConditionDef =
        serde_json::from_value(def_json).expect("synthetic condition should deserialize");
    let mut content = (*state.content).clone();
    content.conditions.insert(
        id.to_string(),
        definition,
        ContentSource::new("synthetic-test", None),
    );
    state.content = Arc::new(content);
    let idx = index(state, target);
    let condition: ActiveCondition = serde_json::from_value(json!({
        "condition": id
    }))
    .expect("active condition should deserialize");
    state.combatants[idx].conditions.push(condition);
}

#[test]
fn j2_temp_hp_non_stacking_valuation_scales_with_existing_temp_hp() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
    push_inline_ability(
        &mut state,
        "Striker X",
        json!({
            "id": "synth-temp-hp",
            "name": "Synthetic Shell",
            "activation": "bonus",
            "target": {"type": "self"},
            "ai": {"role": "buff"},
            "effects": [
                {"temp_hp": {"dice": "10"}}
            ]
        }),
    );
    begin(&mut state, "Striker X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let fresh_plan = ai.preview_turn(&state).expect("utility plan");
    let fresh_score = fresh_plan
        .candidates
        .iter()
        .find(|c| candidate_action(c) == Some("synth-temp-hp"))
        .expect("temp_hp candidate should be supported when temp_hp == 0")
        .score;
    assert!(
        fresh_score > 0.0,
        "expected positive score, got {fresh_score}"
    );

    // Already having >= 10 temp HP yields 0 effective gain under non-stacking rules.
    let striker = index(&state, "Striker X");
    state.combatants[striker].temp_hp = 10;
    let stacked_plan = ai.preview_turn(&state).expect("utility plan");
    let stacked_score = stacked_plan
        .candidates
        .iter()
        .find(|c| candidate_action(c) == Some("synth-temp-hp"))
        .map(|c| c.score)
        .unwrap_or(0.0);
    assert!(
        stacked_score < fresh_score,
        "temp_hp score should drop when existing temp_hp already covers the grant (fresh={fresh_score}, stacked={stacked_score})"
    );
}

#[test]
fn j2_teleport_effect_is_supported_and_escapes_melee() {
    let mut state = encounter_state("ai-fight", &["ai-ranger"], &[]);
    install_scene(
        &mut state,
        grid_scene(&[
            "###########",
            "#.........#",
            "#.........#",
            "#.........#",
            "###########",
        ]),
    );
    set_cell(&mut state, "Ranger X", 5, 2);
    set_cell(&mut state, "Dummy X", 6, 2);
    push_inline_ability(
        &mut state,
        "Ranger X",
        json!({
            "id": "synth-blink-step",
            "name": "Synthetic Step",
            "activation": "bonus",
            "target": {"type": "self"},
            "ai": {"role": "defense"},
            "effects": [
                {"teleport": {"range": 30}}
            ]
        }),
    );
    begin(&mut state, "Ranger X");
    let ranger = index(&state, "Ranger X");
    state.combatants[ranger].action_used = true;
    state.combatants[ranger].speed_left = 0;

    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("utility plan");
    assert!(
        plan.candidates
            .iter()
            .any(|c| candidate_action(c) == Some("synth-blink-step")),
        "teleport ability should be a supported candidate: rejected={:?}",
        plan.rejected
    );

    let mut rng = dice::seeded_rng(41);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log)
        .expect("teleport turn should succeed");
    let cell = state.combatants[ranger].cell().expect("grid cell");
    let dx = (cell[0] - 6).abs();
    let dy = (cell[1] - 2).abs();
    assert!(
        dx.max(dy) > 1,
        "expected teleport to move away from adjacent enemy at (6,2), landed at {cell:?}; log={log:?}"
    );
}

#[test]
fn j2_untargetable_target_is_skipped_by_utility_and_legacy() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[("ai-brute", "beta", 1)]);
    apply_synthetic_condition(
        &mut state,
        "Dummy X",
        "synth-banished",
        json!({
            "id": "synth-banished",
            "untargetable": true
        }),
    );
    begin(&mut state, "Striker X");

    let utility_ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = utility_ai.preview_turn(&state).expect("utility plan");
    assert!(
        !plan
            .candidates
            .iter()
            .any(|c| candidate_target(c) == Some("Dummy X")),
        "utility AI must skip untargetable combatant"
    );
    assert!(
        plan.candidates
            .iter()
            .any(|c| candidate_target(c) == Some("Brute X")),
        "utility AI should still target non-banished enemy"
    );

    let mut legacy_state = state.clone();
    let legacy_ai = Ai::prepare_with(&legacy_state, AiStrategy::LegacyHeuristic);
    let mut rng = dice::seeded_rng(42);
    let mut log = Vec::new();
    legacy_ai
        .take_turn(&mut legacy_state, &mut rng, &mut log)
        .expect("legacy turn");
    assert!(
        !log.iter().any(|line| line.contains("Dummy X")),
        "legacy AI must skip untargetable combatant: {log:?}"
    );
}

#[test]
fn j2_cannot_target_others_restricts_ai_to_self_actions() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
    push_inline_ability(
        &mut state,
        "Striker X",
        json!({
            "id": "synth-self-guard",
            "name": "Synthetic Self Guard",
            "activation": "action",
            "target": {"type": "self"},
            "ai": {"role": "buff"},
            "effects": [
                {"temp_hp": {"dice": "8"}}
            ]
        }),
    );
    apply_synthetic_condition(
        &mut state,
        "Striker X",
        "synth-isolated",
        json!({
            "id": "synth-isolated",
            "cannot_target_others": true
        }),
    );
    begin(&mut state, "Striker X");

    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("utility plan");
    assert!(
        !plan
            .candidates
            .iter()
            .any(|c| candidate_target(c) == Some("Dummy X")),
        "actor with cannot_target_others must not target enemies"
    );
    let selected = plan
        .selected()
        .expect("self-target action should be selected");
    assert_eq!(candidate_action(selected), Some("synth-self-guard"));
}

#[test]
fn j2_blocks_verbal_spells_skips_verbal_spell_when_silenced() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
    push_inline_ability(
        &mut state,
        "Striker X",
        json!({
            "id": "synth-verbal-blast",
            "name": "Synthetic Verbal Blast",
            "activation": "action",
            "range": 60,
            "target": {"type": "creature"},
            "ai": {"role": "damage"},
            "spell": {
                "level": 1,
                "components": {"verbal": true, "somatic": true}
            },
            "effects": [
                {"damage": {"dice": "6d6", "type": "force"}}
            ]
        }),
    );
    apply_synthetic_condition(
        &mut state,
        "Striker X",
        "synth-silenced",
        json!({
            "id": "synth-silenced",
            "blocks_verbal_spells": true
        }),
    );
    begin(&mut state, "Striker X");

    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("utility plan");
    assert!(
        !plan
            .candidates
            .iter()
            .any(|c| candidate_action(c) == Some("synth-verbal-blast")),
        "silenced actor must not select verbal spell"
    );
    assert!(
        plan.rejected
            .iter()
            .any(|r| r.action_id == "synth-verbal-blast" && r.reason.contains("silenced")),
        "expected silence rejection reason: {:?}",
        plan.rejected
    );
}

#[test]
fn j2_blocks_spells_up_to_level_skips_low_level_spell_on_warded_target() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
    push_inline_ability(
        &mut state,
        "Striker X",
        json!({
            "id": "synth-low-bolt",
            "name": "Synthetic Low Bolt",
            "activation": "action",
            "range": 60,
            "target": {"type": "creature"},
            "ai": {"role": "damage"},
            "spell": {
                "level": 3,
                "components": {"somatic": true}
            },
            "effects": [
                {"damage": {"dice": "8d6", "type": "force"}}
            ]
        }),
    );
    let barrier_ability: combat_sim::content::schema::Ability = serde_json::from_value(json!({
        "id": "synth-barrier",
        "name": "Synthetic Barrier",
        "activation": "action",
        "target": {"type": "self"},
        "zone": {
            "area": {"radius": 10},
            "blocks_spells_up_to_level": 5
        }
    }))
    .expect("barrier ability should deserialize");
    let mut content = (*state.content).clone();
    content.abilities.insert(
        "synth-barrier".to_string(),
        barrier_ability,
        ContentSource::new("synthetic-test", None),
    );
    state.content = Arc::new(content);
    install_scene(
        &mut state,
        grid_scene(&[
            "###########",
            "#.........#",
            "#.........#",
            "#.........#",
            "###########",
        ]),
    );
    set_cell(&mut state, "Striker X", 1, 2);
    set_cell(&mut state, "Dummy X", 7, 2);
    let dummy = index(&state, "Dummy X");
    let dummy_pos = state.combatants[dummy].position();
    state.zones.push(combat_sim::state::ActiveZone {
        id: "synth-barrier-1".to_string(),
        ability: "synth-barrier".to_string(),
        source: Some("Dummy X".to_string()),
        cast_level: Some(6),
        geometry: combat_sim::state::ZoneGeometry::Area {
            shape: combat_sim::space::AreaShape::Sphere,
            size_ft: 10,
            width_ft: None,
        },
        origin: combat_sim::state::ZoneOrigin::Fixed {
            position: dummy_pos,
            facing: None,
        },
        follow_caster: false,
        tags: Vec::new(),
        dc: None,
        remaining_rounds: Some(10),
        concentration: false,
        fired: Default::default(),
        created_round: 1,
        side: None,
        anchored: false,
        immune: Vec::new(),
        manual: None,
        damage_pool_remaining: None,
        charge_stacks: 0,
    });
    begin(&mut state, "Striker X");

    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("utility plan");
    assert!(
        !plan
            .candidates
            .iter()
            .any(|c| candidate_action(c) == Some("synth-low-bolt")),
        "level-3 spell must be skipped against target inside level-5 spell barrier"
    );
    let selected = plan.selected().expect("weapon fallback should be chosen");
    assert_ne!(candidate_action(selected), Some("synth-low-bolt"));
}

#[test]
fn j2_sustained_spell_reactivation_is_slot_free_while_concentrating() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
    push_inline_ability(
        &mut state,
        "Striker X",
        json!({
            "id": "synth-sustain-beam",
            "name": "Synthetic Sustain Beam",
            "activation": "action",
            "range": 60,
            "target": {"type": "creature"},
            "concentration": true,
            "ai": {"role": "damage"},
            "cost": {"resource": "slot-2", "amount": 1},
            "spell": {
                "level": 2,
                "components": {"somatic": true}
            },
            "sustained_action": {
                "activation": "bonus"
            },
            "effects": [
                {"damage": {"dice": "4d6", "type": "radiant"}}
            ]
        }),
    );
    let striker = index(&state, "Striker X");
    state.combatants[striker].resources.insert(
        "slot-2".to_string(),
        combat_sim::state::ResourceState {
            current: 0,
            max: 2,
            recharge: combat_sim::content::schema::Recharge::Long,
            short_rest_regain: None,
        },
    );
    state.concentration.insert(
        "Striker X".to_string(),
        combat_sim::state::ConcentrationState {
            ability: Some("synth-sustain-beam".to_string()),
            round: 1,
            cast_level: Some(2),
            immune_targets: Vec::new(),
        },
    );
    begin(&mut state, "Striker X");
    // Main action already spent; sustaining uses the bonus action and costs 0 slots.
    state.combatants[striker].action_used = true;

    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("utility plan");
    assert!(
        plan.candidates
            .iter()
            .any(|c| candidate_action(c) == Some("synth-sustain-beam")),
        "sustained spell should remain legal with 0 remaining slots: rejected={:?}",
        plan.rejected
    );

    let mut rng = dice::seeded_rng(43);
    let mut log = Vec::new();
    let hp_before = state.combatants[index(&state, "Dummy X")].hp;
    ai.take_turn(&mut state, &mut rng, &mut log)
        .expect("sustained turn should succeed");
    let hp_after = state.combatants[index(&state, "Dummy X")].hp;
    assert!(
        hp_after < hp_before,
        "sustained reactivation should deal damage without spending a slot: {log:?}"
    );
    assert_eq!(state.combatants[striker].resources["slot-2"].current, 0);
}

#[test]
fn j2_teleport_respects_sight_and_blocking_zones() {
    // Wall along x=5 completely separates the left room (x in 1..=4) from the
    // farther right room (x in 6..=9), so cells with x >= 6 have Total cover
    // from (4,2). A BlocksMovement zone also covers (1,2) in the left room.
    let map = [
        "###########",
        "#....#....#",
        "#....#....#",
        "#....#....#",
        "###########",
    ];
    let install_barrier = |state: &mut EncounterState| {
        let barrier_ability: combat_sim::content::schema::Ability = serde_json::from_value(json!({
            "id": "synth-wall-barrier",
            "name": "Synthetic Wall Barrier",
            "activation": "action",
            "target": {"type": "zone"},
            "zone": {
                "area": {"shape": "sphere", "radius": 0},
                "tags": ["blocks_movement"]
            }
        }))
        .expect("barrier ability deserializes");
        let mut content = (*state.content).clone();
        content.abilities.insert(
            "synth-wall-barrier".to_string(),
            barrier_ability,
            ContentSource::new("synthetic-test", None),
        );
        state.content = Arc::new(content);
        state.zones.push(combat_sim::state::ActiveZone {
            id: "synth-wall-barrier-1".to_string(),
            ability: "synth-wall-barrier".to_string(),
            source: Some("Dummy X".to_string()),
            cast_level: Some(5),
            geometry: combat_sim::state::ZoneGeometry::Area {
                shape: combat_sim::space::AreaShape::Sphere,
                size_ft: 0,
                width_ft: None,
            },
            origin: combat_sim::state::ZoneOrigin::Fixed {
                position: combat_sim::space::Position::cell(1, 2),
                facing: None,
            },
            follow_caster: false,
            tags: vec![combat_sim::content::schema::ZoneTag::BlocksMovement],
            dc: None,
            remaining_rounds: Some(10),
            concentration: false,
            fired: Default::default(),
            created_round: 1,
            side: None,
            anchored: false,
            immune: Vec::new(),
            manual: None,
            damage_pool_remaining: None,
            charge_stacks: 0,
        });
    };

    // Subcase A: require_sight = true (Misty Step style) -> must stay in left room (x < 5)
    // and avoid the BlocksMovement cell (1,2).
    {
        let mut state = encounter_state("ai-fight", &["ai-ranger"], &[]);
        install_scene(&mut state, grid_scene(&map));
        set_cell(&mut state, "Ranger X", 3, 2);
        set_cell(&mut state, "Dummy X", 4, 2);
        install_barrier(&mut state);
        push_inline_ability(
            &mut state,
            "Ranger X",
            json!({
                "id": "synth-sight-step",
                "name": "Synthetic Sight Step",
                "activation": "bonus",
                "target": {"type": "self"},
                "ai": {"role": "defense"},
                "effects": [
                    {"teleport": {"range": 30, "require_sight": true}}
                ]
            }),
        );
        begin(&mut state, "Ranger X");
        let ranger = index(&state, "Ranger X");
        state.combatants[ranger].action_used = true;
        state.combatants[ranger].speed_left = 0;

        let ai = Ai::prepare_with(&state, AiStrategy::Utility);
        let mut rng = dice::seeded_rng(44);
        let mut log = Vec::new();
        ai.take_turn(&mut state, &mut rng, &mut log)
            .expect("sight-restricted teleport should not choose blocked cell behind wall");
        let cell = state.combatants[ranger].cell().expect("grid cell");
        assert!(
            cell[0] < 5,
            "require_sight=true teleport must not cross total-cover wall at x=5, landed at {cell:?}; log={log:?}"
        );
        assert_ne!(
            cell,
            [1, 2],
            "teleport must not enter BlocksMovement zone cell (1,2); log={log:?}"
        );
        assert!(
            (4 - cell[0]).max((2 - cell[1]).abs()) > 1,
            "teleport should move farther from adjacent Dummy X at (4,2), landed at {cell:?}"
        );
    }

    // Subcase B: require_sight = false (Dimension Door blind teleport) -> may jump behind wall x >= 6.
    {
        let mut state = encounter_state("ai-fight", &["ai-ranger"], &[]);
        install_scene(&mut state, grid_scene(&map));
        set_cell(&mut state, "Ranger X", 3, 2);
        set_cell(&mut state, "Dummy X", 4, 2);
        push_inline_ability(
            &mut state,
            "Ranger X",
            json!({
                "id": "synth-blind-door",
                "name": "Synthetic Blind Door",
                "activation": "bonus",
                "target": {"type": "self"},
                "ai": {"role": "defense"},
                "effects": [
                    {"teleport": {"range": 30, "require_sight": false}}
                ]
            }),
        );
        begin(&mut state, "Ranger X");
        let ranger = index(&state, "Ranger X");
        state.combatants[ranger].action_used = true;
        state.combatants[ranger].speed_left = 0;

        let ai = Ai::prepare_with(&state, AiStrategy::Utility);
        let mut rng = dice::seeded_rng(45);
        let mut log = Vec::new();
        ai.take_turn(&mut state, &mut rng, &mut log)
            .expect("blind teleport should succeed");
        let cell = state.combatants[ranger].cell().expect("grid cell");
        assert!(
            cell[0] > 5,
            "require_sight=false blind teleport can reach farther open room behind wall x=5, landed at {cell:?}; log={log:?}"
        );
    }
}

#[test]
fn k1_melee_multiattack_approaches_and_strikes_from_range() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[("ai-brute", "beta", 1)]);
    install_scene(
        &mut state,
        grid_scene(&[
            "###########",
            "#.........#",
            "#.........#",
            "#.........#",
            "###########",
        ]),
    );
    set_cell(&mut state, "Striker X", 2, 2);
    set_cell(&mut state, "Brute X", 6, 2); // 20 ft away (within 30 ft walk speed)
    let dummy = index(&state, "Dummy X");
    state.combatants[dummy].dead = true;
    state.combatants[dummy].hp = 0;

    begin(&mut state, "Brute X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let mut rng = dice::seeded_rng(51);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log)
        .expect("brute multiattack turn should succeed");

    let claw_hits = log.iter().filter(|line| line.contains("Claw Test")).count();
    assert!(
        claw_hits >= 2,
        "melee brute should move into reach and execute both multiattack claws, got {claw_hits}: {log:?}"
    );
}

#[test]
fn k1_melee_dashes_to_close_distance_beyond_walk_speed() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
    install_scene(
        &mut state,
        grid_scene(&[
            "#############",
            "#...........#",
            "#...........#",
            "#...........#",
            "#############",
        ]),
    );
    set_cell(&mut state, "Striker X", 1, 2);
    set_cell(&mut state, "Dummy X", 9, 2); // 40 ft away (exceeds 30 ft walk speed)
    begin(&mut state, "Striker X");

    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let mut rng = dice::seeded_rng(52);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log)
        .expect("melee dash approach should succeed");

    let striker_cell = state.combatants[index(&state, "Striker X")]
        .cell()
        .expect("grid cell");
    let dist_cells = (9 - striker_cell[0]).abs().max((2 - striker_cell[1]).abs());
    assert!(
        dist_cells <= 1,
        "melee striker should Dash to close a 40 ft gap to within 5 ft, ended at {striker_cell:?}; log={log:?}"
    );
    assert!(
        log.iter().any(|line| line.to_lowercase().contains("dash")),
        "expected Dash in turn log: {log:?}"
    );
}

#[test]
fn k1_bonus_disengage_does_not_move_before_disengaging() {
    let mut state = encounter_state("ai-fight", &["ai-ranger"], &[("ai-sentry", "beta", 1)]);
    install_scene(
        &mut state,
        grid_scene(&[
            "###########",
            "#.........#",
            "#.........#",
            "#.........#",
            "###########",
        ]),
    );
    set_cell(&mut state, "Ranger X", 4, 2);
    set_cell(&mut state, "Sentry X", 5, 2); // adjacent melee threat with reaction available
    let dummy = index(&state, "Dummy X");
    state.combatants[dummy].dead = true;
    state.combatants[dummy].hp = 0;

    begin(&mut state, "Ranger X");
    let ranger = index(&state, "Ranger X");
    state.combatants[ranger].action_used = true; // focus on bonus disengage + movement

    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let mut rng = dice::seeded_rng(53);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log)
        .expect("bonus disengage turn should succeed");

    assert!(
        !log.iter()
            .any(|line| line.to_lowercase().contains("opportunity attack")),
        "bonus disengage must not attach a pre-action movement waypoint that provokes OA: {log:?}"
    );
}

#[test]
fn k1_airborne_ranged_keeps_altitude_during_reposition() {
    let mut state = encounter_state("ai-fight", &["ai-ranger"], &[("ai-brute", "beta", 1)]);
    install_scene(
        &mut state,
        grid_scene(&[
            "###########",
            "#..h......#",
            "#.........#",
            "#.........#",
            "###########",
        ]),
    );
    set_cell(&mut state, "Ranger X", 2, 2);
    set_cell(&mut state, "Brute X", 6, 2);
    let dummy = index(&state, "Dummy X");
    state.combatants[dummy].dead = true;
    state.combatants[dummy].hp = 0;

    let ranger = index(&state, "Ranger X");
    state.combatants[ranger].vertical = Some(
        combat_sim::space::VerticalState::new(20, combat_sim::space::FlightState::Flying, 0)
            .expect("valid flying altitude"),
    );

    begin(&mut state, "Ranger X");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let mut rng = dice::seeded_rng(54);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log)
        .expect("airborne ranged turn should succeed");

    assert_eq!(
        state.combatants[ranger].vertical_state().altitude_ft,
        20,
        "airborne ranged unit must not drop to ground cover/reposition waypoint: {log:?}"
    );
}

#[test]
fn k1_dash_at_is_fail_closed_with_zero_side_effects() {
    // 1. action_used == true -> Err, action_used & speed_left unchanged.
    {
        let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
        begin(&mut state, "Striker X");
        let striker = index(&state, "Striker X");
        state.combatants[striker].action_used = true;
        let speed_before = state.combatants[striker].speed_left;
        let mut log = Vec::new();
        let err = combat_sim::engine::dash_at(&mut state, striker, &mut log)
            .expect_err("dash_at must fail when action is already used");
        assert!(
            err.to_string().contains("action"),
            "unexpected error: {err}"
        );
        assert!(state.combatants[striker].action_used);
        assert_eq!(state.combatants[striker].speed_left, speed_before);
    }

    // 2. effective_speed <= 0 (speed_zero condition) -> Err, action_used & speed_left unchanged.
    {
        let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
        apply_synthetic_condition(
            &mut state,
            "Striker X",
            "synth-rooted",
            json!({
                "id": "synth-rooted",
                "flags": ["speed_zero"]
            }),
        );
        begin(&mut state, "Striker X");
        let striker = index(&state, "Striker X");
        let speed_before = state.combatants[striker].speed_left;
        let mut log = Vec::new();
        let err = combat_sim::engine::dash_at(&mut state, striker, &mut log)
            .expect_err("dash_at must fail when effective_speed <= 0");
        assert!(
            err.to_string().contains("0 speed"),
            "unexpected error: {err}"
        );
        assert!(!state.combatants[striker].action_used);
        assert_eq!(state.combatants[striker].speed_left, speed_before);
    }

    // 3. Incapacitated -> Err, action_used & speed_left unchanged.
    {
        let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
        apply_synthetic_condition(
            &mut state,
            "Striker X",
            "synth-incap",
            json!({
                "id": "synth-incap",
                "flags": ["incapacitated"]
            }),
        );
        begin(&mut state, "Striker X");
        let striker = index(&state, "Striker X");
        let speed_before = state.combatants[striker].speed_left;
        let mut log = Vec::new();
        let err = combat_sim::engine::dash_at(&mut state, striker, &mut log)
            .expect_err("dash_at must fail when incapacitated");
        assert!(
            err.to_string().to_lowercase().contains("incapacitated")
                || err.to_string().to_lowercase().contains("cannot act"),
            "unexpected error: {err}"
        );
        assert!(!state.combatants[striker].action_used);
        assert_eq!(state.combatants[striker].speed_left, speed_before);
    }
}

#[test]
fn k1_melee_does_not_waste_action_on_dash_when_blocked_by_wall() {
    // Wall along x=5 completely seals the left room from the right room.
    // Striker X starts at (1,2) and walks up to (4,2) next to the wall, where
    // no further Approach move exists; Utility must not burn its Action on Dash.
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
    install_scene(
        &mut state,
        grid_scene(&[
            "###########",
            "#....#....#",
            "#....#....#",
            "#....#....#",
            "###########",
        ]),
    );
    set_cell(&mut state, "Striker X", 1, 2);
    set_cell(&mut state, "Dummy X", 8, 2);
    begin(&mut state, "Striker X");

    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let mut rng = dice::seeded_rng(55);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log)
        .expect("blocked melee turn should succeed without panicking");

    let striker = index(&state, "Striker X");
    assert!(
        !log.iter().any(|line| line.to_lowercase().contains("dash")),
        "blocked melee actor must not burn Action on Dash when no follow-up approach exists: {log:?}"
    );
    assert!(
        !state.combatants[striker].action_used,
        "Action must remain unspent when Dash has no executable follow-up approach: {log:?}"
    );
}

#[test]
fn k1_reach_weapon_already_within_10ft_does_not_erroneously_dash() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
    install_scene(
        &mut state,
        grid_scene(&[
            "#############",
            "#...........#",
            "#...........#",
            "#...........#",
            "#############",
        ]),
    );
    set_cell(&mut state, "Striker X", 1, 2);
    set_cell(&mut state, "Dummy X", 9, 2); // 40 ft away; 30 ft walk reaches (7,2) = 10 ft away!
    let striker = index(&state, "Striker X");
    {
        let creature = Arc::make_mut(&mut state.combatants[striker].creature);
        if let Some(attacks) = creature.attacks.as_mut() {
            for atk in attacks.iter_mut() {
                atk.reach = Some(10);
            }
        }
    }
    begin(&mut state, "Striker X");

    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let mut rng = dice::seeded_rng(56);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log)
        .expect("10-ft reach turn should succeed");

    assert!(
        !log.iter().any(|line| line.to_lowercase().contains("dash")),
        "10-ft reach polearm already within 10 ft after walk must not trigger Dash: {log:?}"
    );
}

#[test]
fn grid_objective_is_validated_at_planned_destination() {
    let mut state = encounter_state("ai-fight", &["ai-striker"], &[]);
    let mut scene = grid_scene(&["############", "#..L.....B.#", "############"]);
    scene["grid"]["legend"]["L"] = json!({"zone":"alpha"});
    scene["grid"]["legend"]["."] = json!({"zone":"open"});
    scene["objects"] = objective_scene()["objects"].clone();
    scene["triggers"] = objective_scene()["triggers"].clone();
    scene["grid"]["legend"]["B"] = json!({"zone":"beta"});
    install_scene(&mut state, scene);
    set_cell(&mut state, "Striker X", 1, 1);
    set_cell(&mut state, "Dummy X", 10, 1);
    begin(&mut state, "Striker X");
    let ai = Ai::prepare(&state);
    let plan = ai.preview_turn(&state).unwrap();
    assert!(
        matches!(&plan.selected().expect("candidate").kind, CandidateKind::Interact {object_id,..} if object_id=="gate-lever")
    );
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut dice::seeded_rng(8), &mut log)
        .unwrap();
    assert!(!trigger_enabled(&state, "gate"));
}
