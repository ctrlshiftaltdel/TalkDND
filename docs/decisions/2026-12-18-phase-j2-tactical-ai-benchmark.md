# 2026-12-18 Phase J2 Tactical AI Upgrade & Benchmark Decision

- **Phase**: Phase J2.2 (v1.23.0 candidate)
- **Date**: 2026-12-18
- **Environment**: macOS aarch64, `cargo test --release --package combat-sim --test ai_tactics_bench phase_d1_tactical_benchmark -- --ignored --nocapture` (16 deterministic seeds per scenario, 6 synthetic scenarios, 96 runs per matchup)

## 1. Decision

1. **Keep `LegacyHeuristic` (`--ai legacy`) as the default** for `combat-sim simulate` in `v1.23.0`, preserving deterministic regression baselines and zero surprise changes for existing campaigns.
2. **Ship full B5–B15 structured-spell primitive awareness across all three AI strategies (`legacy`, `utility`, `search`)**, eliminating blind spots around temporary HP, teleportation, banishment/untargetability, silence/verbal-spell blocking, spell barriers, and concentration sustain (`--sustain`).
3. **Keep `--ai utility` and `--ai search` as opt-in flags**, with `search_vs_legacy` now at **57/96 (59.4%)** (up from 54/96, 56.2% in H2.3) and zero errors, zero timeouts, and zero fallbacks across all 576 benchmark runs.

## 2. Summary of J2.2 Changes

### B5–B15 Structured-Spell Primitive Adaptation (`ai.rs`, `ai/plan.rs`, `ai/tactics/`)
- **Temporary HP (`Effect::TempHp` → `PlanEffect::TempHp`)**: Valued using D&D non-stacking gain `max(0, amount - target.temp_hp)` so AI avoids wasting temp-HP buffs when already shielded.
- **Teleport (`Effect::Teleport` → `PlanEffect::Teleport`)**: Recognized as a legal defense/escape effect; `choose_teleport_destination` selects a safe reachable destination cell away from adjacent hostiles and threads it through `EncounterState::teleport_destination`.
- **Untargetable & Isolation (`ConditionDef.untargetable`, `ConditionDef.cannot_target_others`)**: Exposed `engine::is_untargetable` and `engine::actor_cannot_target_others`; filtered out banished/phased targets in `choose_target`, `observable_enemies`, `observable_allies`, and `target_still_legal`, while still permitting self-targeted actions when isolated.
- **Silence & Spell Barriers (`blocks_verbal_spells`, `ZoneSpec.blocks_spells_up_to_level`)**: Exposed `engine::actor_is_silenced` and `engine::spell_blocked_by_barrier`; AI rejects verbal spells while silenced and skips spells whose cast level is blocked by an active barrier around the target.
- **Sustained Spell Reactivation (`--sustain`)**: Added `engine::use_planned_ability_with_sustain` and `is_sustaining` / `effective_activation` / `sustain_target_immune` helpers so concentrating casters reactivate sustained spells (e.g. bonus-action beams/spheres) without spending additional spell slots and skip targets already immune via prior save success.
- **Condition Value Coverage**: Added valuation weights in `condition_def_value` for `untargetable`, `cannot_target_others`, `blocks_verbal_spells`, `prevent_drop_to_zero`, `mirror_duplicates`, `share_damage_with_source`, and `fly_speed_ft`.

### Tactical Movement & Positioning Tuning (`ai/tactics/planner.rs`, `ai/tactics/execute.rs`)
- Fixed `toward_position` to stop adjacent (`steps.min(distance - 1)`) instead of targeting an enemy's occupied cell.
- Expanded `cover_position` search radius up to 3 cells within movement budget (with adjacent cover fallback) and added ranged kiting waypoint generation (`keep_distance` / `RangePreference::Ranged`) plus ranged `Move + Shoot` repositioning candidates (`MovePurpose::Cover | MovePurpose::Reposition`).
- Gated bare `MovePurpose::Approach` gap-closing boost on `!has_offensive_action` so melee combatants never prefer bare approach over an immediately available `Move + Attack`.

## 3. Release Benchmark Results (6 Scenarios × 16 Seeds = 96 Runs / Matchup)

### Overall Summary (Compared to H2.3 Baseline)

| Matchup (Party vs Enemy) | H2.3 Party Wins | J2.2 Party Wins | Win Rate | Turn Latency p50 | Turn Latency p95 | Errors / Timeouts / Fallbacks |
| --- | --- | --- | --- | --- | --- | --- |
| `legacy_vs_legacy` | — | 60 / 96 | 62.5% | 43 µs | 1,328 µs | 0 / 0 / 0 |
| `utility_vs_utility` | 61 / 96 (63.5%) | 52 / 96 | 54.2% | 56 µs | 249 µs | 0 / 0 / 0 |
| `search_vs_search` | 60 / 96 (62.5%) | 52 / 96 | 54.2% | 128 µs | 593 µs | 0 / 0 / 0 |
| `utility_vs_legacy` | 58 / 96 (60.4%) | 58 / 96 | 60.4% | 58 µs | 145 µs | 0 / 0 / 0 |
| `search_vs_legacy` | 54 / 96 (56.2%) | **57 / 96** | **59.4%** | 132 µs | 443 µs | 0 / 0 / 0 |
| `legacy_vs_utility` | 72 / 96 (75.0%) | 72 / 96 | 75.0% | 155 µs | 1,379 µs | 0 / 0 / 0 |

### Per-Scenario Breakdown (Party Wins / 16, Average Rounds)

| Scenario | `legacy_vs_legacy` | `utility_vs_utility` | `search_vs_search` | `utility_vs_legacy` | `search_vs_legacy` | `legacy_vs_utility` |
| --- | --- | --- | --- | --- | --- | --- |
| `cover` | 1/16 (3.94r) | 2/16 (5.38r) | 2/16 (5.38r) | 1/16 (4.75r) | 1/16 (4.75r) | 9/16 (6.56r) |
| `elevation_flight` | 16/16 (6.94r) | 8/16 (7.31r) | 8/16 (7.31r) | 16/16 (6.94r) | 16/16 (6.94r) | 16/16 (6.94r) |
| `ranged_kiting` | 2/16 (4.06r) | 1/16 (4.38r) | 1/16 (4.38r) | 1/16 (4.06r) | 1/16 (4.06r) | 6/16 (6.31r) |
| `caster_protection` | 12/16 (4.31r) | 14/16 (4.31r) | 14/16 (4.31r) | 12/16 (4.31r) | 12/16 (4.31r) | 14/16 (4.31r) |
| `oa_avoidance` | 16/16 (2.88r) | 16/16 (3.81r) | 14/16 (4.69r) | 16/16 (3.81r) | 14/16 (4.69r) | 16/16 (2.94r) |
| `focus_fire` | 13/16 (7.31r) | 11/16 (6.69r) | 13/16 (4.75r) | 12/16 (6.88r) | **13/16 (6.00r)** | 11/16 (6.62r) |

## 4. Analysis & Why `LegacyHeuristic` Stays Default

- **Zero Failures & Sub-Millisecond Latency**: Every strategy completed all 96 runs with 0 errors, 0 timeouts, and 0 heuristic fallbacks. `utility` p95 is `145–249 µs` and `search` p95 is `443–593 µs`, well below the 20 ms/turn interactive budget.
- **Improved `search_vs_legacy` Focus Fire**: `search_vs_legacy` improved from 54/96 (56.2%) to 57/96 (59.4%), with `focus_fire` rising from 10/16 to 13/16 (matching `legacy_vs_legacy`).
- **Balanced Mirror in `elevation_flight`**: Fixing `toward_position` so enemy ground brutes stop adjacent instead of targeting occupied cells made enemy brutes in `utility_vs_utility` and `search_vs_search` contest `elevation_flight` more effectively (party wins went from 16/16 to a balanced 8/16).
- **Remaining Asymmetric Gap**: On `cover` and `ranged_kiting`, `legacy_vs_utility` still wins 9/16 and 6/16 respectively (overall 72/96, 75.0%) because the synthetic brute fixture (`speed = 30`, no cover-bypassing ranged threat) is disadvantaged when `utility` defends rather than closing immediately. Therefore `LegacyHeuristic` remains the default until asymmetric ranged-vs-melee parity is reached, while `--ai utility` and `--ai search` are production-ready opt-ins.
