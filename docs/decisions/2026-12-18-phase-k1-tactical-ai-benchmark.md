# 2026-12-18 Phase K1 Tactical AI Asymmetric Parity & Structured-Spell Benchmark Decision

- **Phase**: Phase K1 (`K1.1`–`K1.3`)
- **Date**: 2026-12-18
- **Environment**: macOS aarch64, `cargo test --release --package combat-sim --test ai_tactics_bench -- --ignored --nocapture --test-threads=1`
  - `phase_d1_tactical_benchmark`: 6 synthetic scenarios × 16 deterministic seeds = 96 runs/matchup (576 total runs; scoring criteria unchanged from Phase D1 / J2)
  - `phase_k1_structured_spell_benchmark`: 5 real-2014 structured-spell scenarios × 16 deterministic seeds = 80 runs/matchup (480 total runs)

## 1. Decision

1. **Keep `LegacyHeuristic` (`--ai legacy`) as the default** for `combat-sim simulate`, per `docs/EXECUTION-PLAN.md` (`K1.3`) governance policy: switching the default AI requires explicit project-owner approval.
2. **Eliminated the Phase J2 asymmetric melee gap (`legacy_vs_utility` 72/96 → 58/96, exact parity with `utility_vs_legacy` 58/96)** and **closed the `search` OA-avoidance loss (`14/16` → `16/16`)**. `search_vs_legacy` now reaches **62/96 (64.6%)**, surpassing `legacy_vs_legacy` (`60/96`, 62.5%), while `utility_vs_utility` (`57/96`, 59.4%) and `search_vs_search` (`61/96`, 63.5%) both improve over J2 (`52/96`, 54.2%).
3. **Shipped the real-2014 structured-spell tactical benchmark (`phase_k1_structured_spell_benchmark`)** covering `misty-step`, `silence`, `globe-of-invulnerability`, `false-life`, and `--sustain` (`heat-metal`) with valid `spell-slot-1`/`spell-slot-2` pools and `Spellcasting` stats, achieving `0 err / 0 to / 0 fb` and sub-millisecond `p95` latency (`140–961 µs`, well below the 20 ms budget), with `search_vs_legacy` leading at **39/80 (48.8%)** and `search_vs_search` at **38/80 (47.5%)** (both ahead of `legacy_vs_legacy` `37/80`, 46.2%).

## 2. Summary of K1.1 & K1.2 Changes

### K1.1 Asymmetric Melee Gap & Search OA Fix (`engine/actions.rs`, `ai/tactics/{planner,execute,ai_impl}.rs`)
- **Fail-closed `engine::dash_at`**: Added `pub fn dash_at(state, actor, log) -> Result<()>` validating action availability, `effective_speed > 0`, and non-incapacitated status before deducting the action and adding dash movement speed.
- **Move-then-Multiattack planning & validation (`planner.rs`, `execute.rs`)**: `generate_multiattack` now evaluates approach waypoints (`multiattack_rejection_at`) instead of only checking `current_position()`, and `validate_candidate` validates waypoint reachability + multiattack legality at the destination.
- **Hardened melee Dash gap-closing (`ai_impl.rs`)**: After an `Approach` move, melee combatants with an unused action, no guard zone, not blocked by `cannot_target_others`, and nearest horizontal enemy beyond their actual max melee `reach` (rather than a hardcoded `5 ft`) preview `engine::dash_at` + a follow-up `MovePurpose::Approach` via `validate_candidate` on a cloned state before committing `dash_at`, preventing wasted Dash actions when blocked by walls or already within 10-ft reach. (`SearchPlanner` delegates pure-movement turns to `take_utility_turn`, so search inherits this path without extra search overhead.)
- **Grid flanking & boundary-safe kiting (`execute.rs`, `planner.rs`)**: Replaced `toward_position` with `toward_positions` (supporting shorter-step fallback and oblique flank cells around cover pillars/blockers), and fixed `away_position` to search `max_steps..=1` plus oblique retreat directions inside grid bounds.
- **OA-safe bonus defense & airborne altitude preservation (`planner.rs`)**: Restricted pre-action `ranged_reposition` waypoints to offensive non-self actions (`AiRole::Damage | AiRole::Control`, `target_type != SelfTarget`) so bonus `ai-disengage` never moves before disengaging and provoking OA; skipped ground `cover_position` and `away_position` when `vertical_state().altitude_ft > 0`.
- **Regression tests (`tests/ai_tactics.rs`)**: Added 7 regression tests — `k1_melee_multiattack_approaches_and_strikes_from_range`, `k1_melee_dashes_to_close_distance_beyond_walk_speed`, `k1_bonus_disengage_does_not_move_before_disengaging`, `k1_airborne_ranged_keeps_altitude_during_reposition`, `k1_dash_at_is_fail_closed_with_zero_side_effects`, `k1_melee_does_not_waste_action_on_dash_when_blocked_by_wall`, and `k1_reach_weapon_already_within_10ft_does_not_erroneously_dash`.

### K1.2 Real-2014 Structured-Spell Benchmark (`tests/ai_tactics_bench.rs`)
- Added `all_five_structured_spell_scenarios_run_cleanly_and_deterministically` (non-ignored CI smoke test with explicit per-scenario behavioral assertions) and `phase_k1_structured_spell_benchmark` (`#[ignore]` release benchmark) loading real abilities and conditions from `tests/fixtures/rulesets/real-2014.yaml` without altering any spell YAML, with `spell-slot-1`/`spell-slot-2` resource keys and `Spellcasting { ability: Int, attack: Some(6), dc: Some(14) }`:
  1. `misty_step_escape`: ranged caster adjacent to melee brute with real `misty-step` (`spell-slot-2: 2/2`, in-memory clone tagged `AiRole::Defense`).
  2. `silence_avoidance`: caster inside a real `silence` (`ZoneTag::Silenced`) zone with `fire-bolt` / `magic-missile` (`spell-slot-1: 2/2`) and bow fallback.
  3. `globe_barrier_bypass`: striker-caster with `magic-missile` / `scorching-ray` (`spell-slot-1: 2/2`, `spell-slot-2: 2/2`) + melee weapon vs enemy inside real `globe-of-invulnerability` (`blocks_spells_up_to_level: 5`).
  4. `temp_hp_non_stacking`: striker-caster with real `false-life` (`1d4+4`, `spell-slot-1: 2/2`) while already holding `temp_hp = 8`.
  5. `sustained_reactivation`: ranged caster concentrating on real `heat-metal` (`sustained_action: bonus`) with `spell-slot-2` at `0/2`.

## 3. Release Benchmark Results

### 3.1 `phase_d1_tactical_benchmark` (6 Scenarios × 16 Seeds = 96 Runs / Matchup)

| Matchup (Party vs Enemy) | J2.2 Party Wins | K1 Party Wins | Win Rate | Turn Latency p50 | Turn Latency p95 | Errors / Timeouts / Fallbacks |
| --- | --- | --- | --- | --- | --- | --- |
| `legacy_vs_legacy` | 60 / 96 (62.5%) | 60 / 96 | 62.5% | 44 µs | 1,348 µs | 0 / 0 / 0 |
| `utility_vs_utility` | 52 / 96 (54.2%) | **57 / 96** | **59.4%** | 69 µs | 229 µs | 0 / 0 / 0 |
| `search_vs_search` | 52 / 96 (54.2%) | **61 / 96** | **63.5%** | 272 µs | 815 µs | 0 / 0 / 0 |
| `utility_vs_legacy` | 58 / 96 (60.4%) | 58 / 96 | 60.4% | 71 µs | 133 µs | 0 / 0 / 0 |
| `search_vs_legacy` | 57 / 96 (59.4%) | **62 / 96** | **64.6%** | 288 µs | 626 µs | 0 / 0 / 0 |
| `legacy_vs_utility` | 72 / 96 (75.0%) | **58 / 96** | **60.4%** | 3 µs | 1,234 µs | 0 / 0 / 0 |

#### Per-Scenario Breakdown (Party Wins / 16, Average Rounds)

| Scenario | `legacy_vs_legacy` | `utility_vs_utility` | `search_vs_search` | `utility_vs_legacy` | `search_vs_legacy` | `legacy_vs_utility` |
| --- | --- | --- | --- | --- | --- | --- |
| `cover` | 1/16 (3.94r) | 1/16 (4.69r) | 2/16 (4.81r) | 2/16 (4.38r) | 3/16 (4.44r) | **1/16 (4.50r)** *(was 9/16)* |
| `elevation_flight` | 16/16 (6.94r) | 16/16 (6.94r) | 16/16 (6.94r) | 16/16 (6.94r) | 16/16 (6.94r) | 16/16 (6.94r) |
| `ranged_kiting` | 2/16 (4.06r) | 0/16 (4.06r) | 2/16 (4.06r) | 0/16 (4.06r) | 2/16 (4.06r) | **2/16 (4.06r)** *(was 6/16)* |
| `caster_protection` | 12/16 (4.31r) | 12/16 (4.31r) | 12/16 (4.31r) | 12/16 (4.31r) | 12/16 (4.31r) | **12/16 (4.31r)** *(was 14/16)* |
| `oa_avoidance` | 16/16 (2.88r) | 16/16 (2.94r) | **16/16 (3.00r)** *(was 14/16)* | 16/16 (2.88r) | **16/16 (3.00r)** *(was 14/16)* | 16/16 (2.94r) |
| `focus_fire` | 13/16 (7.31r) | 12/16 (6.38r) | 13/16 (4.75r) | 12/16 (6.88r) | 13/16 (6.00r) | 11/16 (6.31r) |

### 3.2 `phase_k1_structured_spell_benchmark` (5 Scenarios × 16 Seeds = 80 Runs / Matchup)

| Matchup (Party vs Enemy) | Party Wins | Win Rate | Turn Latency p50 | Turn Latency p95 | Errors / Timeouts / Fallbacks |
| --- | --- | --- | --- | --- | --- |
| `legacy_vs_legacy` | 37 / 80 | 46.2% | 8 µs | 218 µs | 0 / 0 / 0 |
| `utility_vs_utility` | 37 / 80 | 46.2% | 68 µs | 140 µs | 0 / 0 / 0 |
| `search_vs_search` | **38 / 80** | **47.5%** | 234 µs | 961 µs | 0 / 0 / 0 |
| `utility_vs_legacy` | 36 / 80 | 45.0% | 80 µs | 148 µs | 0 / 0 / 0 |
| `search_vs_legacy` | **39 / 80** | **48.8%** | 289 µs | 519 µs | 0 / 0 / 0 |
| `legacy_vs_utility` | 37 / 80 | 46.2% | 10 µs | 291 µs | 0 / 0 / 0 |

#### Per-Scenario Breakdown (Party Wins / 16, Average Rounds)

| Scenario | `legacy_vs_legacy` | `utility_vs_utility` | `search_vs_search` | `utility_vs_legacy` | `search_vs_legacy` | `legacy_vs_utility` |
| --- | --- | --- | --- | --- | --- | --- |
| `misty_step_escape` | 1/16 (2.62r) | 2/16 (4.25r) | 2/16 (3.56r) | 1/16 (3.38r) | 2/16 (3.56r) | 1/16 (2.62r) |
| `silence_avoidance` | 16/16 (5.38r) | 16/16 (4.25r) | 14/16 (3.88r) | 16/16 (5.38r) | 16/16 (5.38r) | 16/16 (2.50r) |
| `globe_barrier_bypass` | 16/16 (11.62r) | 15/16 (2.94r) | 15/16 (2.38r) | 15/16 (3.06r) | 15/16 (2.88r) | 16/16 (3.06r) |
| `temp_hp_non_stacking` | 3/16 (7.19r) | 3/16 (7.06r) | 6/16 (6.88r) | 3/16 (7.06r) | 6/16 (6.88r) | 3/16 (7.19r) |
| `sustained_reactivation` | 1/16 (3.88r) | 1/16 (3.75r) | 1/16 (3.94r) | 1/16 (3.75r) | 0/16 (3.69r) | 1/16 (3.88r) |

## 4. Assessment

- **Asymmetric melee parity achieved**: Enabling move-then-multiattack and melee Dash closing cut `legacy_vs_utility` on `cover` from `9/16` to `1/16` and on `ranged_kiting` from `6/16` to `2/16`, bringing `legacy_vs_utility` (`58/96`, 60.4%) into exact parity with `utility_vs_legacy` (`58/96`, 60.4%).
- **Search OA avoidance fixed**: Preventing pre-action movement waypoints on self-targeted bonus defense actions raised both `search_vs_search` and `search_vs_legacy` on `oa_avoidance` from `14/16` to `16/16`.
- **Real structured-spell tactical awareness verified**: With real `spell-slot-1`/`spell-slot-2` pools and `Spellcasting` stats active, `search_vs_legacy` (`39/80`, 48.8%) and `search_vs_search` (`38/80`, 47.5%) both outperform `legacy_vs_legacy` (`37/80`, 46.2%), and on `globe_barrier_bypass` tactical planners finish in `2.38–3.06` rounds versus `11.62` rounds for `legacy_vs_legacy`.
- **Default AI policy**: `LegacyHeuristic` remains the default per `docs/EXECUTION-PLAN.md` (`K1.3`); `--ai utility` and `--ai search` remain opt-in flags with sub-millisecond `p95` latency and zero errors/timeouts/fallbacks across all 1,056 release benchmark runs.
