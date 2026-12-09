# 2026-12-09 Phase D1 Tactical AI Benchmark & Default Strategy Decision

- **Issue**: #535 (Phase D1)
- **Date**: 2026-12-09
- **Environment**: macOS aarch64, `cargo test --release --package combat-sim --test ai_tactics_bench phase_d1_tactical_benchmark -- --ignored --nocapture` (16 deterministic seeds per scenario, 6 synthetic scenarios, 96 runs per matchup)

## 1. Decision

1. **Keep `LegacyHeuristic` (`--ai legacy`) as the default** for `combat-sim simulate` in `v1.12.0`.
2. **Expose `--ai legacy|utility|search` on `combat-sim simulate`** so DMs, playtesters, and benchmark scripts can opt into `search` (recommended for 3D/flying/elevation encounters) or `utility` without touching save schemas.
3. **Do not flip the global default to `utility` or `search` yet**, because head-to-head benchmarking revealed concrete regressions in `utility` (1-ply passivity) and minor focus-fire/OA gaps in `search` against `legacy` on flat grids.

## 2. Benchmark Results (6 Scenarios × 16 Seeds = 96 Runs / Matchup)

Scenarios (`tools/combat-sim/tests/ai_tactics_bench.rs`):
- `cover`: ranged skirmisher vs melee brute across half-cover pillars
- `elevation_flight`: flying ranged attacker (`altitude_ft = 20`) vs ground melee brute
- `ranged_kiting`: ranged skirmisher starting 30 ft from melee brute
- `caster_protection`: frontline striker + ranged caster vs enemy diver
- `oa_avoidance`: ranger starting adjacent to enemy sentry + frontline striker
- `focus_fire`: 2 party strikers vs 2 enemy sentries

### Overall Summary

| Matchup (Party vs Enemy) | Total Party Wins | Win Rate | Turn Latency p50 | Turn Latency p95 | Notes |
| --- | --- | --- | --- | --- | --- |
| `legacy_vs_legacy` | 44 / 96 | 45.8% | 2 µs | 270 µs | 16/16 errors on `elevation_flight` |
| `utility_vs_utility` | 33 / 96 | 34.4% | 35 µs | 65 µs | 0 errors, 2 timeouts (`oa_avoidance`), 0 fallbacks |
| `search_vs_search` | 61 / 96 | 63.5% | 85 µs | 309 µs | 0 errors, 0 timeouts, 0 fallbacks |
| `utility_vs_legacy` | 15 / 96 | 15.6% | 39 µs | 72 µs | 16/16 enemy-side errors on `elevation_flight` |
| `search_vs_legacy` | 37 / 96 | 38.5% | 80 µs | 392 µs | 16/16 enemy-side errors on `elevation_flight` |
| `legacy_vs_utility` | 70 / 96 | 72.9% | 117 µs | 167 µs | 16/16 party-side errors on `elevation_flight` |

### Per-Scenario Breakdown (Party Wins / 16, Errors, Average Rounds)

| Scenario | `legacy_vs_legacy` | `utility_vs_utility` | `search_vs_search` | `utility_vs_legacy` | `search_vs_legacy` | `legacy_vs_utility` |
| --- | --- | --- | --- | --- | --- | --- |
| `cover` | 1/16 (err 0, 3.94r) | 2/16 (err 0, 5.38r) | 2/16 (err 0, 5.38r) | 1/16 (err 0, 4.75r) | 1/16 (err 0, 4.75r) | 16/16 (err 0, 8.06r) |
| `elevation_flight` | 0/16 (err 16) | **16/16 (err 0, 6.94r)** | **16/16 (err 0, 6.94r)** | 0/16 (err 16, legacy foe) | 0/16 (err 16, legacy foe) | 0/16 (err 16, legacy party) |
| `ranged_kiting` | 2/16 (err 0, 4.06r) | 1/16 (err 0, 4.38r) | 1/16 (err 0, 4.38r) | 1/16 (err 0, 4.06r) | 1/16 (err 0, 4.06r) | 8/16 (err 0, 6.69r) |
| `caster_protection` | 12/16 (err 0, 4.31r) | 0/16 (err 0, 6.44r) | **14/16 (err 0, 4.31r)** | 1/16 (err 0, 5.31r) | 12/16 (err 0, 4.31r) | 14/16 (err 0, 4.31r) |
| `oa_avoidance` | 16/16 (err 0, 2.88r) | 9/16 (to 2, 9.00r) | **16/16 (err 0, 4.44r)** | 8/16 (err 0, 8.06r) | 14/16 (err 0, 4.69r) | 16/16 (err 0, 2.94r) |
| `focus_fire` | 13/16 (err 0, 7.31r) | 5/16 (err 0, 8.62r) | 12/16 (err 0, 4.69r) | 4/16 (err 0, 6.56r) | 9/16 (err 0, 5.38r) | 16/16 (err 0, 5.12r) |

## 3. Root Causes & Findings

1. **Performance Gate Passed with Massive Headroom**:
   - All three strategies execute in **microseconds** (`utility` p95 `65 µs`, `search` p95 `309 µs` — over 60× faster than the 20 ms/turn gate). Precision AI computation adds zero noticeable latency to interactive play.
2. **3D Spatial & Flight Defect in `LegacyHeuristic`**:
   - In `elevation_flight`, `LegacyHeuristic` checks 2D `space.distance` rather than 3D `can_reach_bodies`, causing ground melee combatants to attempt melee attacks against targets 20 ft in the air and fail with `out of reach (25 ft; reach 5)`.
   - Additionally, on 2014 spatial-enabled grids (`vertical: Some(...)`), `LegacyHeuristic::advance` estimates cost with 5-ft Chebyshev `GridSpace::dijkstra` while `engine::spatial_move_to_at` enforces 2014 alternating 5/10 diagonals via `MovementPlanner`, causing over-budget move errors.
   - Both `Utility` and `Search` handle 3D flight and spatial movement with **0 errors and 0 fallbacks**.
3. **Why `Utility` Cannot Become Default Yet**:
   - `utility_vs_legacy` won only 15/96 (15.6%) while `legacy_vs_utility` won 70/96 (72.9%). In 1-ply greedy scoring (`caster_protection`, `oa_avoidance`, `focus_fire`), `Utility` over-prioritizes repositioning/defense relative to immediate lethal damage, stretching combat length (e.g. `oa_avoidance` 9.00 rounds with 2 timeouts vs 2.88 rounds for `legacy`).
4. **Why `Search` Is Nearly Ready**:
   - `Search` fixes `Utility`'s passivity (`caster_protection` 14/16, `oa_avoidance` 16/16, `focus_fire` 12/16 in mirror; 0 errors, 0 timeouts, 0 fallbacks; `p95 = 309 µs`), and is recommended via `--ai search` for 3D/tactical simulations. Once `Utility` base weights are tuned so `search_vs_legacy` matches or beats `legacy` on `focus_fire` (currently 9/16 vs 13/16) and `oa_avoidance` (14/16 vs 16/16), `Search` can become the default in a subsequent release.

## 4. Phase H2.3 Update (2026-12-09, commit `47e9d65`)

### Changes
1. **3D Spatial Reach & Movement Consistency in `LegacyHeuristic`**:
   - Exposed `engine::spatial_query_enabled`, `spatial_body_distance`, `spatial_can_reach`, `spatial_distance_from_position`, `spatial_can_reach_from_position`, `spatial_route_query`, and `spatial_route_cost`.
   - Updated `LegacyHeuristic` (`ai/plan.rs`, `ai.rs`) and `Utility`/`Search` (`ai/tactics/planner.rs`, `ai/tactics/execute.rs`) to validate 3D reach and spatial movement budgets consistently with `spatial_move_to_at`.
   - Removed the `elevation_flight` error exemption from `tools/combat-sim/tests/ai_tactics_bench.rs`; all 6 scenarios × 6 matchups now assert `errors == 0`.
2. **`Utility` Scoring Weight Tuning (`ai/tactics/planner.rs`)**:
   - Reduced over-weighting of non-retreat / non-objective `Move` candidates (`objective_progress`, `ally_support_value`) and added an opportunity-attack penalty on non-disengaged moves.
   - Added a data-driven focus-fire / lethal-finish bonus in `terms_for_outcome` (`ally_risk_reduction`).

### Post-H2.3 Release Benchmark Results (6 Scenarios × 16 Seeds = 96 Runs / Matchup)

| Matchup (Party vs Enemy) | Total Party Wins | Win Rate | Turn Latency p50 | Turn Latency p95 | Notes |
| --- | --- | --- | --- | --- | --- |
| `utility_vs_utility` | 61 / 96 | 63.5% | 38 µs | 173 µs | 0 errors, 0 timeouts, 0 fallbacks (was 33/96, 34.4%, 2 timeouts) |
| `search_vs_search` | 60 / 96 | 62.5% | 85 µs | 405 µs | 0 errors, 0 timeouts, 0 fallbacks (`caster_protection` 14/16, `oa_avoidance` 14/16, `focus_fire` 13/16) |
| `utility_vs_legacy` | 58 / 96 | 60.4% | 41 µs | 109 µs | 0 errors, 0 timeouts (was 15/96, 15.6%, 16 errors; `oa_avoidance` 16/16, `focus_fire` 12/16) |
| `search_vs_legacy` | 54 / 96 | 56.2% | 88 µs | 339 µs | 0 errors, 0 timeouts (was 37/96, 38.5%, 16 errors; `oa_avoidance` 14/16, `focus_fire` 10/16) |
| `legacy_vs_utility` | 72 / 96 | 75.0% | 126 µs | 1072 µs | 0 errors (was 70/96, 16 errors; `elevation_flight` 16/16) |

### Decision Re-Evaluation
- `LegacyHeuristic` now completes all 3D flight and 2014 spatial-grid encounters with **0 errors**, and `Utility` passivity/timeouts are eliminated (`utility_vs_legacy` rose from 15.6% → 60.4%, `search_vs_legacy` from 38.5% → 56.2%, 0 timeouts across all matchups).
- Because `legacy_vs_utility` still wins 72/96 (75.0%, notably `cover` 9/16 and `ranged_kiting` 6/16), keep `--ai legacy` as the default for now while `--ai utility` and `--ai search` remain opt-in flags with verified zero-error 3D behavior.

