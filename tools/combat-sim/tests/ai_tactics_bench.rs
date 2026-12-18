//! Phase D1 Tactical AI Benchmark Suite (#535).
//!
//! Evaluates `LegacyHeuristic`, `Utility` and `Search` across six spatial and
//! tactical scenarios built strictly from synthetic generic fixtures:
//!   1. `cover`             — 5-ft grid with half/three-quarters cover pillars
//!   2. `elevation_flight`  — flying ranged attacker vs ground melee brute
//!   3. `ranged_kiting`     — ranged skirmisher kiting a melee brute
//!   4. `caster_protection` — frontline striker + ranged caster vs enemy diver
//!   5. `oa_avoidance`      — maneuvering around an opportunity-attack threat
//!   6. `focus_fire`        — 2 party strikers vs 2 enemy brutes (rounds to kill)
//!
//! Both mirror matches (same AI on both sides) and head-to-head matches
//! (`utility`/`search` party vs `legacy` enemy, and reversed) are measured so
//! tactical improvements on the enemy side are never mistaken for party
//! regressions.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use serde_json::json;

use combat_sim::ai::{Ai, AiStrategy, SearchConfig};
use combat_sim::content::schema::{
    AbilityAi, AbilityEntry, AbilityName, AbilityRef, AiRole, Recharge, Spellcasting, ZoneTag,
};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice;
use combat_sim::engine;
use combat_sim::space::{AreaShape, FlightState, Position, VerticalState};
use combat_sim::state::{
    ActiveZone, AddSpec, CombatOutcome, ConcentrationState, EncounterState, NewEncounter,
    ResourceState, ZoneGeometry, ZoneOrigin,
};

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

fn build_encounter(party: &[&str], foes: &[(&str, &str, u32)]) -> EncounterState {
    let options = NewEncounter {
        encounter: "zone-empty".to_string(),
        party: party.iter().map(|id| id.to_string()).collect(),
        party_zone: None,
        adds: foes
            .iter()
            .map(|(id, _zone, count)| AddSpec {
                creature: id.to_string(),
                count: *count,
                zone: None,
            })
            .collect(),
        in_lair: false,
    };
    EncounterState::from_encounter(registry(), &options).expect("synthetic encounter should build")
}

fn install_scene(state: &mut EncounterState, scene: serde_json::Value) {
    let scene = serde_json::from_value(scene).expect("synthetic scene should deserialize");
    state.scene = Some(Arc::new(scene));
    state.rebuild_caches();
}

fn place(state: &mut EncounterState, index: usize, x: i32, y: i32, z: i32, zone: &str) {
    let c = &mut state.combatants[index];
    c.set_cell(x, y, zone);
    if z > 0 {
        c.vertical =
            Some(VerticalState::new(z, FlightState::Flying, 0).expect("valid flying altitude"));
    } else {
        c.vertical = None;
    }
}

fn cover_grid_scene() -> serde_json::Value {
    json!({
        "id": "d1-cover-grid",
        "name": "D1 Cover Grid",
        "mode": "grid",
        "light": "bright",
        "grid": {
            "cell": 5,
            "legend": {
                ".": {},
                "p": {"zone": "west"},
                "e": {"zone": "east"},
                "#": {"cover": "half"}
            },
            "rows": [
                "p...#...e",
                "p...#...e",
                "p.......e",
                "p...#...e",
                "p...#...e"
            ]
        }
    })
}

fn open_grid_scene(id: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": id,
        "mode": "grid",
        "light": "bright",
        "grid": {
            "cell": 5,
            "legend": {
                ".": {},
                "p": {"zone": "west"},
                "e": {"zone": "east"}
            },
            "rows": [
                "p........e",
                "p........e",
                "p........e",
                "p........e",
                "p........e"
            ]
        }
    })
}

struct TacticalScenario {
    key: &'static str,
    state: EncounterState,
    max_rounds: u32,
}

fn tactical_scenarios() -> Vec<TacticalScenario> {
    // 1. Cover utilization: ranged vs brute across half-cover pillars
    let mut cover = build_encounter(&["ai-ranger"], &[("ai-brute", "east", 1)]);
    install_scene(&mut cover, cover_grid_scene());
    place(&mut cover, 0, 0, 2, 0, "west");
    place(&mut cover, 1, 8, 2, 0, "east");

    // 2. Elevation & flight: flying ranged attacker at 20 ft vs ground brute
    let mut elevation = build_encounter(&["ai-ranger"], &[("ai-brute", "east", 1)]);
    install_scene(&mut elevation, open_grid_scene("d1-elevation-grid"));
    place(&mut elevation, 0, 1, 2, 20, "west");
    place(&mut elevation, 1, 5, 2, 0, "east");

    // 3. Ranged kiting: ranged skirmisher starting 30 ft from melee brute
    let mut kiting = build_encounter(&["ai-ranger"], &[("ai-brute", "east", 1)]);
    install_scene(&mut kiting, open_grid_scene("d1-kiting-grid"));
    place(&mut kiting, 0, 1, 2, 0, "west");
    place(&mut kiting, 1, 7, 2, 0, "east");

    // 4. Caster protection: frontline striker + caster vs enemy brute diver
    let mut protection = build_encounter(&["ai-striker", "ai-costed"], &[("ai-brute", "east", 1)]);
    install_scene(&mut protection, open_grid_scene("d1-protection-grid"));
    place(&mut protection, 0, 3, 2, 0, "west");
    place(&mut protection, 1, 0, 2, 0, "west");
    place(&mut protection, 2, 6, 2, 0, "east");

    // 5. OA avoidance: ranger starts adjacent to sentry and can disengage/reposition
    let mut oa = build_encounter(&["ai-ranger", "ai-striker"], &[("ai-sentry", "east", 1)]);
    install_scene(&mut oa, open_grid_scene("d1-oa-grid"));
    place(&mut oa, 0, 4, 2, 0, "west");
    place(&mut oa, 1, 3, 2, 0, "west");
    place(&mut oa, 2, 5, 2, 0, "east");

    // 6. Focus fire: 2 strikers vs 2 sentries
    let mut focus = build_encounter(&["ai-striker", "ai-striker"], &[("ai-sentry", "east", 2)]);
    install_scene(&mut focus, open_grid_scene("d1-focus-grid"));
    place(&mut focus, 0, 2, 1, 0, "west");
    place(&mut focus, 1, 2, 3, 0, "west");
    place(&mut focus, 2, 5, 1, 0, "east");
    place(&mut focus, 3, 5, 3, 0, "east");

    vec![
        TacticalScenario {
            key: "cover",
            state: cover,
            max_rounds: 20,
        },
        TacticalScenario {
            key: "elevation_flight",
            state: elevation,
            max_rounds: 20,
        },
        TacticalScenario {
            key: "ranged_kiting",
            state: kiting,
            max_rounds: 20,
        },
        TacticalScenario {
            key: "caster_protection",
            state: protection,
            max_rounds: 20,
        },
        TacticalScenario {
            key: "oa_avoidance",
            state: oa,
            max_rounds: 20,
        },
        TacticalScenario {
            key: "focus_fire",
            state: focus,
            max_rounds: 20,
        },
    ]
}

fn prepare_ai(state: &EncounterState, strategy: AiStrategy) -> Ai {
    match strategy {
        AiStrategy::Search => Ai::prepare_with_search(state, SearchConfig::default()),
        other => Ai::prepare_with(state, other),
    }
}

#[derive(Debug, Clone, Default)]
struct MatchMetrics {
    party_win: bool,
    enemy_win: bool,
    timed_out: bool,
    rounds: u32,
    turns: u32,
    errors: u32,
    error_text: Vec<String>,
    party_hp_left: i32,
    party_fallbacks: u32,
    party_latencies_us: Vec<u64>,
}

fn run_matchup(
    template: &EncounterState,
    party_strategy: AiStrategy,
    enemy_strategy: AiStrategy,
    seed: u64,
    max_rounds: u32,
) -> MatchMetrics {
    let mut state = template.clone();
    state.log.clear();
    let party_ai = prepare_ai(&state, party_strategy);
    let enemy_ai = prepare_ai(&state, enemy_strategy);
    let mut rng = dice::seeded_rng(seed);
    let mut log = Vec::new();
    let mut metrics = MatchMetrics::default();

    if let Err(err) = engine::init(&mut state, &[], &mut rng, &mut log) {
        metrics.errors += 1;
        metrics.error_text.push(format!("{err:#}"));
        return metrics;
    }

    loop {
        if let Some(outcome) = engine::combat_outcome(&state) {
            state.outcome = Some(outcome);
            break;
        }
        if state.round > max_rounds {
            metrics.timed_out = true;
            break;
        }
        let Some(actor) = state.current_index() else {
            break;
        };
        let is_party = state.combatants[actor].side.as_str() == "party";
        let before_log = log.len();
        let started = Instant::now();
        let res = if is_party {
            party_ai.take_turn(&mut state, &mut rng, &mut log)
        } else {
            enemy_ai.take_turn(&mut state, &mut rng, &mut log)
        };
        let elapsed_us = started.elapsed().as_micros() as u64;
        metrics.turns += 1;
        if is_party {
            metrics.party_latencies_us.push(elapsed_us);
            for line in &log[before_log..] {
                if line.contains("fallback") || line.contains("plan failed") {
                    metrics.party_fallbacks += 1;
                }
            }
        }
        if let Err(err) = res {
            metrics.errors += 1;
            metrics.error_text.push(format!("{err:#}"));
            break;
        }
        if engine::combat_outcome(&state).is_some() {
            continue;
        }
        if let Err(_err) = engine::next_turn(&mut state, &mut rng, &mut log) {
            if engine::combat_outcome(&state).is_none() {
                state.outcome = Some(CombatOutcome::Draw);
                break;
            }
        }
    }

    let outcome = engine::combat_outcome(&state).or_else(|| state.outcome.clone());
    metrics.rounds = if metrics.timed_out {
        max_rounds
    } else {
        state.round.max(1)
    };
    metrics.party_win =
        matches!(&outcome, Some(CombatOutcome::Winner(side)) if side.as_str() == "party");
    metrics.enemy_win =
        matches!(&outcome, Some(CombatOutcome::Winner(side)) if side.as_str() == "enemy");
    metrics.party_hp_left = state
        .combatants
        .iter()
        .filter(|c| c.side.as_str() == "party")
        .map(|c| c.hp.max(0))
        .sum();
    metrics
}

fn percentile(values: &[u64], pct: f64) -> u64 {
    if values.is_empty() {
        return 0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let last = sorted.len() - 1;
    let rank = ((pct / 100.0) * last as f64).round() as usize;
    sorted[rank.min(last)]
}

#[test]
fn all_six_tactical_scenarios_run_cleanly_and_deterministically() {
    let scenarios = tactical_scenarios();
    let strategies = [
        ("legacy", AiStrategy::LegacyHeuristic),
        ("utility", AiStrategy::Utility),
        ("search", AiStrategy::Search),
    ];
    for scenario in &scenarios {
        for (label, strategy) in strategies {
            let a = run_matchup(&scenario.state, strategy, strategy, 42, scenario.max_rounds);
            let b = run_matchup(&scenario.state, strategy, strategy, 42, scenario.max_rounds);
            assert_eq!(
                a.errors, 0,
                "{} {} errored: {:?}",
                scenario.key, label, a.error_text
            );
            assert_eq!(
                a.party_win, b.party_win,
                "{} {} must be deterministic",
                scenario.key, label
            );
            assert_eq!(
                a.rounds, b.rounds,
                "{} {} round count must be deterministic",
                scenario.key, label
            );
            assert_eq!(
                a.party_hp_left, b.party_hp_left,
                "{} {} remaining HP must be deterministic",
                scenario.key, label
            );
        }
    }
}

#[test]
fn simulate_cli_accepts_ai_flag_for_all_three_strategies() {
    let bin = env!("CARGO_BIN_EXE_combat-sim");
    let manifest = fixture("manifest.yaml");
    for ai in ["legacy", "utility", "search"] {
        let out = Command::new(bin)
            .args([
                "--campaign",
                manifest.to_str().unwrap(),
                "--seed",
                "7",
                "simulate",
                "--encounter",
                "ai-fight",
                "--party",
                "ai-striker",
                "--runs",
                "1",
                "--max-rounds",
                "5",
                "--ai",
                ai,
            ])
            .output()
            .expect("combat-sim binary should execute");
        assert!(
            out.status.success(),
            "simulate --ai {ai} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn simulate_cli_defaults_to_search_without_ai_flag() {
    let bin = env!("CARGO_BIN_EXE_combat-sim");
    let manifest = fixture("manifest.yaml");
    let out = Command::new(bin)
        .args([
            "--campaign",
            manifest.to_str().unwrap(),
            "--seed",
            "7",
            "simulate",
            "--encounter",
            "ai-fight",
            "--party",
            "ai-striker",
            "--runs",
            "1",
            "--max-rounds",
            "5",
        ])
        .output()
        .expect("combat-sim binary should execute");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "default simulate without --ai failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("search planner"),
        "default simulate without --ai must run Search planner:\nstdout:\n{stdout}"
    );
}

#[test]
#[ignore = "explicit Phase D1 tactical benchmark; run in release mode with --ignored --nocapture"]
fn phase_d1_tactical_benchmark() {
    let scenarios = tactical_scenarios();
    let seeds: Vec<u64> = (0..16)
        .map(|i| 0xD1_0001_u64.wrapping_add(i * 0x9e37_79b9))
        .collect();
    let matchups = [
        (
            "legacy_vs_legacy",
            AiStrategy::LegacyHeuristic,
            AiStrategy::LegacyHeuristic,
        ),
        (
            "utility_vs_utility",
            AiStrategy::Utility,
            AiStrategy::Utility,
        ),
        ("search_vs_search", AiStrategy::Search, AiStrategy::Search),
        (
            "utility_vs_legacy",
            AiStrategy::Utility,
            AiStrategy::LegacyHeuristic,
        ),
        (
            "search_vs_legacy",
            AiStrategy::Search,
            AiStrategy::LegacyHeuristic,
        ),
        (
            "legacy_vs_utility",
            AiStrategy::LegacyHeuristic,
            AiStrategy::Utility,
        ),
    ];

    println!(
        "=== Phase D1 Tactical Benchmark (runs_per_scenario={}) ===",
        seeds.len()
    );
    for (label, party_s, enemy_s) in matchups {
        let mut total_wins = 0u32;
        let mut total_runs = 0u32;
        let mut all_lat = Vec::new();
        for scenario in &scenarios {
            let mut wins = 0u32;
            let mut timeouts = 0u32;
            let mut errors = 0u32;
            let mut rounds_sum = 0u32;
            let mut hp_sum = 0i64;
            let mut fallbacks = 0u32;
            let mut lat = Vec::new();
            for &seed in &seeds {
                let m = run_matchup(&scenario.state, party_s, enemy_s, seed, scenario.max_rounds);
                wins += u32::from(m.party_win);
                timeouts += u32::from(m.timed_out);
                errors += m.errors;
                rounds_sum += m.rounds;
                hp_sum += i64::from(m.party_hp_left);
                fallbacks += m.party_fallbacks;
                lat.extend_from_slice(&m.party_latencies_us);
            }
            assert_eq!(errors, 0, "{label} {} had errors", scenario.key);
            total_wins += wins;
            total_runs += seeds.len() as u32;
            all_lat.extend_from_slice(&lat);
            println!(
                "matchup={label:<18} scenario={:<18} wins={:>2}/{} to={:>2} err={:>2} avg_r={:>5.2} avg_hp={:>5.2} fb={:>3} p50={:>4}us p95={:>4}us",
                scenario.key,
                wins,
                seeds.len(),
                timeouts,
                errors,
                f64::from(rounds_sum) / seeds.len() as f64,
                hp_sum as f64 / seeds.len() as f64,
                fallbacks,
                percentile(&lat, 50.0),
                percentile(&lat, 95.0),
            );
        }
        println!(
            "SUMMARY matchup={label:<18} total_party_wins={total_wins}/{total_runs} ({:.1}%) p50_us={} p95_us={}",
            f64::from(total_wins) * 100.0 / f64::from(total_runs),
            percentile(&all_lat, 50.0),
            percentile(&all_lat, 95.0),
        );
    }
}

fn real_2014_benchmark_registry() -> ContentRegistry {
    let mut base = registry();
    let real_2014_manifest =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rulesets/real-2014.yaml");
    let real = ContentSources {
        campaign: Some(real_2014_manifest),
        ..ContentSources::default()
    }
    .load()
    .expect("real-2014 ruleset should load");

    for (id, cond) in real.conditions.iter() {
        if base.conditions.get(id).is_none() {
            base.conditions.insert(
                id.to_string(),
                cond.clone(),
                ContentSource::new("real-2014-benchmark", None),
            );
        }
    }
    for (id, ability) in real.abilities.iter() {
        if base.abilities.get(id).is_none() {
            let mut cloned = ability.clone();
            if id == "misty-step" {
                // Real 2014 misty-step YAML leaves ai.role as None; tag the
                // in-memory benchmark clone as Defense without altering YAML.
                cloned.ai = Some(AbilityAi {
                    role: AiRole::Defense,
                });
            }
            base.abilities.insert(
                id.to_string(),
                cloned,
                ContentSource::new("real-2014-benchmark", None),
            );
        }
    }
    base
}

fn build_spell_encounter(
    reg: &ContentRegistry,
    party: &[&str],
    foes: &[(&str, &str, u32)],
) -> EncounterState {
    let options = NewEncounter {
        encounter: "zone-empty".to_string(),
        party: party.iter().map(|id| id.to_string()).collect(),
        party_zone: None,
        adds: foes
            .iter()
            .map(|(id, _zone, count)| AddSpec {
                creature: id.to_string(),
                count: *count,
                zone: None,
            })
            .collect(),
        in_lair: false,
    };
    EncounterState::from_encounter(reg.clone(), &options)
        .expect("structured-spell benchmark encounter should build")
}

fn spell_ref(spell_id: &str) -> AbilityEntry {
    AbilityEntry::Ref(AbilityRef {
        reference: spell_id.to_string(),
        params: Default::default(),
        cost: None,
        name: None,
    })
}

fn grant_spell_ref(state: &mut EncounterState, actor: usize, spell_id: &str) {
    let creature = Arc::make_mut(&mut state.combatants[actor].creature);
    creature
        .actions
        .get_or_insert_with(Vec::new)
        .push(spell_ref(spell_id));
}

fn grant_spellcasting(state: &mut EncounterState, actor: usize) {
    let creature = Arc::make_mut(&mut state.combatants[actor].creature);
    creature.spellcasting = Some(Spellcasting {
        ability: AbilityName::Int,
        attack: Some(6),
        dc: Some(14),
    });
}

fn set_slot(state: &mut EncounterState, actor: usize, slot_name: &str, current: i32, max: i32) {
    state.combatants[actor].resources.insert(
        slot_name.to_string(),
        ResourceState {
            current,
            max,
            recharge: Recharge::Long,
            short_rest_regain: None,
        },
    );
}

fn run_single_party_turn(
    template: &EncounterState,
    strategy: AiStrategy,
    seed: u64,
) -> (EncounterState, Vec<String>) {
    let mut state = template.clone();
    state.log.clear();
    state.initiative = vec![0, 1];
    state.turn = 0;
    state.round = 1;
    state.outcome = None;
    let speed = state.combatants[0].base_speed();
    state.combatants[0].action_used = false;
    state.combatants[0].bonus_action_used = false;
    state.combatants[0].speed_left = speed;
    let ai = prepare_ai(&state, strategy);
    let mut rng = dice::seeded_rng(seed);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log)
        .expect("party turn should execute cleanly");
    (state, log)
}

fn structured_spell_scenarios() -> Vec<TacticalScenario> {
    let reg = real_2014_benchmark_registry();

    // 1. Misty Step escape: ranged caster starts adjacent to melee brute with
    //    real 2014 `misty-step` (bonus teleport) instead of `ai-disengage`.
    let mut misty = build_spell_encounter(&reg, &["ai-ranger"], &[("ai-brute", "east", 1)]);
    install_scene(&mut misty, open_grid_scene("k1-misty-grid"));
    place(&mut misty, 0, 4, 2, 0, "west");
    place(&mut misty, 1, 5, 2, 0, "east");
    {
        let creature = Arc::make_mut(&mut misty.combatants[0].creature);
        creature.actions = Some(vec![spell_ref("misty-step")]);
    }
    grant_spellcasting(&mut misty, 0);
    set_slot(&mut misty, 0, "spell-slot-2", 2, 2);

    // 2. Silence avoidance: caster starts inside a real `silence` zone with
    //    verbal spells (`fire-bolt`, `magic-missile`) and bow fallback.
    let mut silence = build_spell_encounter(&reg, &["ai-ranger"], &[("ai-sentry", "east", 1)]);
    install_scene(&mut silence, open_grid_scene("k1-silence-grid"));
    place(&mut silence, 0, 1, 2, 0, "west");
    place(&mut silence, 1, 7, 2, 0, "east");
    grant_spellcasting(&mut silence, 0);
    grant_spell_ref(&mut silence, 0, "fire-bolt");
    grant_spell_ref(&mut silence, 0, "magic-missile");
    set_slot(&mut silence, 0, "spell-slot-1", 2, 2);
    silence.zones.push(ActiveZone {
        id: "k1-silence-1".to_string(),
        ability: "silence".to_string(),
        source: Some(silence.combatants[1].name.clone()),
        cast_level: Some(2),
        geometry: ZoneGeometry::Area {
            shape: AreaShape::Sphere,
            size_ft: 10,
            width_ft: None,
        },
        origin: ZoneOrigin::Fixed {
            position: Position::cell(1, 2),
            facing: None,
        },
        follow_caster: false,
        tags: vec![ZoneTag::Silenced],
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

    // 3. Globe of Invulnerability bypass: striker-caster has level-1/2 spells
    //    (`magic-missile`, `scorching-ray`) plus melee weapon against an enemy
    //    protected by a real `globe-of-invulnerability` (blocks <= level 5).
    let mut globe = build_spell_encounter(&reg, &["ai-striker"], &[("ai-sentry", "east", 1)]);
    install_scene(&mut globe, open_grid_scene("k1-globe-grid"));
    place(&mut globe, 0, 2, 2, 0, "west");
    place(&mut globe, 1, 6, 2, 0, "east");
    grant_spellcasting(&mut globe, 0);
    grant_spell_ref(&mut globe, 0, "magic-missile");
    grant_spell_ref(&mut globe, 0, "scorching-ray");
    set_slot(&mut globe, 0, "spell-slot-1", 2, 2);
    set_slot(&mut globe, 0, "spell-slot-2", 2, 2);
    globe.zones.push(ActiveZone {
        id: "k1-globe-1".to_string(),
        ability: "globe-of-invulnerability".to_string(),
        source: Some(globe.combatants[1].name.clone()),
        cast_level: Some(6),
        geometry: ZoneGeometry::Area {
            shape: AreaShape::Sphere,
            size_ft: 10,
            width_ft: None,
        },
        origin: ZoneOrigin::Fixed {
            position: Position::cell(6, 2),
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

    // 4. Temp HP non-stacking: striker-caster has real `false-life` (1d4+4)
    //    while already holding 8 temp HP, so re-casting yields zero gain.
    let mut temp_hp = build_spell_encounter(&reg, &["ai-striker"], &[("ai-brute", "east", 1)]);
    install_scene(&mut temp_hp, open_grid_scene("k1-temphp-grid"));
    place(&mut temp_hp, 0, 3, 2, 0, "west");
    place(&mut temp_hp, 1, 5, 2, 0, "east");
    grant_spellcasting(&mut temp_hp, 0);
    grant_spell_ref(&mut temp_hp, 0, "false-life");
    set_slot(&mut temp_hp, 0, "spell-slot-1", 2, 2);
    temp_hp.combatants[0].temp_hp = 8;

    // 5. Sustained reactivation: ranged caster concentrates on real `heat-metal`
    //    (bonus-action sustain, 2d8 fire) with 0 remaining level-2 slots.
    let mut sustain = build_spell_encounter(&reg, &["ai-ranger"], &[("ai-brute", "east", 1)]);
    install_scene(&mut sustain, open_grid_scene("k1-sustain-grid"));
    place(&mut sustain, 0, 1, 2, 0, "west");
    place(&mut sustain, 1, 6, 2, 0, "east");
    grant_spellcasting(&mut sustain, 0);
    grant_spell_ref(&mut sustain, 0, "heat-metal");
    set_slot(&mut sustain, 0, "spell-slot-2", 0, 2);
    let caster_name = sustain.combatants[0].name.clone();
    sustain.concentration.insert(
        caster_name,
        ConcentrationState {
            ability: Some("heat-metal".to_string()),
            round: 1,
            cast_level: Some(2),
            immune_targets: Vec::new(),
        },
    );

    vec![
        TacticalScenario {
            key: "misty_step_escape",
            state: misty,
            max_rounds: 20,
        },
        TacticalScenario {
            key: "silence_avoidance",
            state: silence,
            max_rounds: 20,
        },
        TacticalScenario {
            key: "globe_barrier_bypass",
            state: globe,
            max_rounds: 20,
        },
        TacticalScenario {
            key: "temp_hp_non_stacking",
            state: temp_hp,
            max_rounds: 20,
        },
        TacticalScenario {
            key: "sustained_reactivation",
            state: sustain,
            max_rounds: 20,
        },
    ]
}

#[test]
fn all_five_structured_spell_scenarios_run_cleanly_and_deterministically() {
    let scenarios = structured_spell_scenarios();
    let strategies = [
        ("legacy", AiStrategy::LegacyHeuristic),
        ("utility", AiStrategy::Utility),
        ("search", AiStrategy::Search),
    ];
    for scenario in &scenarios {
        for (label, strategy) in strategies {
            let a = run_matchup(&scenario.state, strategy, strategy, 42, scenario.max_rounds);
            let b = run_matchup(&scenario.state, strategy, strategy, 42, scenario.max_rounds);
            assert_eq!(
                a.errors, 0,
                "{} {} errored: {:?}",
                scenario.key, label, a.error_text
            );
            assert_eq!(
                a.party_win, b.party_win,
                "{} {} must be deterministic",
                scenario.key, label
            );
            assert_eq!(
                a.rounds, b.rounds,
                "{} {} round count must be deterministic",
                scenario.key, label
            );
            assert_eq!(
                a.party_hp_left, b.party_hp_left,
                "{} {} remaining HP must be deterministic",
                scenario.key, label
            );
        }
    }

    // Explicit per-scenario behavioral assertions so real 2014 spell rules
    // cannot silently no-op due to mismatched slot keys or missing spellcasting.
    let by_key = |key: &str| {
        scenarios
            .iter()
            .find(|s| s.key == key)
            .expect("scenario exists")
    };

    // 1. misty_step_escape: at least one non-legacy strategy actually casts
    //    `misty-step` and spends `spell-slot-2`.
    let misty_cast = [AiStrategy::Utility, AiStrategy::Search].iter().any(|&s| {
        let (st, log) = run_single_party_turn(&by_key("misty_step_escape").state, s, 42);
        let spent = st.combatants[0]
            .resources
            .get("spell-slot-2")
            .is_some_and(|r| r.current < 2);
        spent
            && log
                .iter()
                .any(|line| line.to_lowercase().contains("misty step"))
    });
    assert!(
        misty_cast,
        "misty_step_escape: Utility or Search must actually cast misty-step and spend spell-slot-2"
    );

    // 2. silence_avoidance: silenced caster with V-component spells must not
    //    error or waste `spell-slot-1` while silenced; switches to bow or exits.
    for strategy in [AiStrategy::Utility, AiStrategy::Search] {
        let (st, log) = run_single_party_turn(&by_key("silence_avoidance").state, strategy, 42);
        assert!(
            !log.iter()
                .any(|line| line.to_lowercase().contains("fallback")
                    || line.to_lowercase().contains("failed")),
            "silence_avoidance ({strategy:?}) must not error/fallback: {log:?}"
        );
        assert_eq!(
            st.combatants[0].resources["spell-slot-1"].current, 2,
            "silence_avoidance ({strategy:?}) must not waste spell-slot-1 while silenced: {log:?}"
        );
    }

    // 3. globe_barrier_bypass: must not waste blocked L1/L2 spells against a
    //    target inside `globe-of-invulnerability`.
    for strategy in [AiStrategy::Utility, AiStrategy::Search] {
        let (st, log) = run_single_party_turn(&by_key("globe_barrier_bypass").state, strategy, 42);
        assert_eq!(
            st.combatants[0].resources["spell-slot-1"].current, 2,
            "globe_barrier_bypass ({strategy:?}) must not waste spell-slot-1 into the globe: {log:?}"
        );
        assert_eq!(
            st.combatants[0].resources["spell-slot-2"].current, 2,
            "globe_barrier_bypass ({strategy:?}) must not waste spell-slot-2 into the globe: {log:?}"
        );
    }

    // 4. temp_hp_non_stacking: already holding 8 temp HP must not waste
    //    `spell-slot-1` re-casting `false-life` (1d4+4).
    for strategy in [AiStrategy::Utility, AiStrategy::Search] {
        let (st, log) = run_single_party_turn(&by_key("temp_hp_non_stacking").state, strategy, 42);
        assert_eq!(
            st.combatants[0].resources["spell-slot-1"].current, 2,
            "temp_hp_non_stacking ({strategy:?}) must not waste spell-slot-1 on false-life with 8 temp HP: {log:?}"
        );
    }

    // 5. sustained_reactivation: with `spell-slot-2` at 0 and concentrating on
    //    `heat-metal`, must reactivate via `--sustain` and deal fire damage.
    for strategy in [AiStrategy::Utility, AiStrategy::Search] {
        let (st, log) =
            run_single_party_turn(&by_key("sustained_reactivation").state, strategy, 42);
        assert_eq!(
            st.combatants[0].resources["spell-slot-2"].current, 0,
            "sustained_reactivation ({strategy:?}) spell-slot-2 stays 0"
        );
        assert!(
            log.iter().any(|line| line.to_lowercase().contains("heat metal"))
                && log.iter().any(|line| line.to_lowercase().contains("fire")),
            "sustained_reactivation ({strategy:?}) must reactivate heat-metal and deal fire damage: {log:?}"
        );
    }
}

#[test]
#[ignore = "explicit Phase K1 structured-spell benchmark; run in release mode with --ignored --nocapture"]
fn phase_k1_structured_spell_benchmark() {
    let scenarios = structured_spell_scenarios();
    let seeds: Vec<u64> = (0..16)
        .map(|i| 0xE1_0001_u64.wrapping_add(i * 0x9e37_79b9))
        .collect();
    let matchups = [
        (
            "legacy_vs_legacy",
            AiStrategy::LegacyHeuristic,
            AiStrategy::LegacyHeuristic,
        ),
        (
            "utility_vs_utility",
            AiStrategy::Utility,
            AiStrategy::Utility,
        ),
        ("search_vs_search", AiStrategy::Search, AiStrategy::Search),
        (
            "utility_vs_legacy",
            AiStrategy::Utility,
            AiStrategy::LegacyHeuristic,
        ),
        (
            "search_vs_legacy",
            AiStrategy::Search,
            AiStrategy::LegacyHeuristic,
        ),
        (
            "legacy_vs_utility",
            AiStrategy::LegacyHeuristic,
            AiStrategy::Utility,
        ),
    ];

    println!(
        "=== Phase K1 Structured-Spell Tactical Benchmark (runs_per_scenario={}) ===",
        seeds.len()
    );
    for (label, party_s, enemy_s) in matchups {
        let mut total_wins = 0u32;
        let mut total_runs = 0u32;
        let mut all_lat = Vec::new();
        for scenario in &scenarios {
            let mut wins = 0u32;
            let mut timeouts = 0u32;
            let mut errors = 0u32;
            let mut rounds_sum = 0u32;
            let mut hp_sum = 0i64;
            let mut fallbacks = 0u32;
            let mut lat = Vec::new();
            for &seed in &seeds {
                let m = run_matchup(&scenario.state, party_s, enemy_s, seed, scenario.max_rounds);
                wins += u32::from(m.party_win);
                timeouts += u32::from(m.timed_out);
                errors += m.errors;
                rounds_sum += m.rounds;
                hp_sum += i64::from(m.party_hp_left);
                fallbacks += m.party_fallbacks;
                lat.extend_from_slice(&m.party_latencies_us);
            }
            assert_eq!(errors, 0, "{label} {} had errors", scenario.key);
            assert_eq!(timeouts, 0, "{label} {} had timeouts", scenario.key);
            assert_eq!(fallbacks, 0, "{label} {} had fallbacks", scenario.key);
            total_wins += wins;
            total_runs += seeds.len() as u32;
            all_lat.extend_from_slice(&lat);
            println!(
                "matchup={label:<18} scenario={:<22} wins={:>2}/{} to={:>2} err={:>2} avg_r={:>5.2} avg_hp={:>5.2} fb={:>3} p50={:>4}us p95={:>4}us",
                scenario.key,
                wins,
                seeds.len(),
                timeouts,
                errors,
                f64::from(rounds_sum) / seeds.len() as f64,
                hp_sum as f64 / seeds.len() as f64,
                fallbacks,
                percentile(&lat, 50.0),
                percentile(&lat, 95.0),
            );
        }
        let p95 = percentile(&all_lat, 95.0);
        println!(
            "SUMMARY matchup={label:<18} total_party_wins={total_wins}/{total_runs} ({:.1}%) p50_us={} p95_us={}",
            f64::from(total_wins) * 100.0 / f64::from(total_runs),
            percentile(&all_lat, 50.0),
            p95,
        );
        assert!(
            p95 < 20_000,
            "{label} p95 latency {p95}us exceeded 20ms budget"
        );
    }
}
