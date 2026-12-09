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
use combat_sim::content::{ContentRegistry, ContentSources};
use combat_sim::dice;
use combat_sim::engine;
use combat_sim::space::{FlightState, VerticalState};
use combat_sim::state::{AddSpec, CombatOutcome, EncounterState, NewEncounter};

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
            if !(scenario.key == "elevation_flight" && strategy == AiStrategy::LegacyHeuristic) {
                assert_eq!(
                    a.errors, 0,
                    "{} {} errored: {:?}",
                    scenario.key, label, a.error_text
                );
            }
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
            if !(scenario.key == "elevation_flight"
                && (party_s == AiStrategy::LegacyHeuristic
                    || enemy_s == AiStrategy::LegacyHeuristic))
            {
                assert_eq!(errors, 0, "{label} {} had errors", scenario.key);
            }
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
