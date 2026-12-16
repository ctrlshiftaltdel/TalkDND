# Wave B6: Multi-Projectile & Multi-Ray/Beam Scaling, Acid Arrow, Shocking Grasp Duration & YAML Deduplication

- **Date**: 2026-12-15
- **Scope**: Automate five dual-edition SRD spells across 2014 (SRD 5.1) and 2024 (SRD 5.2.1) — `magic-missile` (upcast dart scaling), `scorching-ray` (multi-ray + upcast), `eldritch-blast` (cantrip multi-beam scaling), `acid-arrow` (half-on-miss + delayed slot-scaled tick + upcast), and `shocking-grasp` (exact `start_of_target_next_turn` expiry) — plus `spells.yaml` deduplication and `content/check/spells.rs` module split.

## 1. Engine & Schema Primitives (Edition-Agnostic)

All edition differences remain strictly in YAML data under `LetsPlay/Rules/combat/{2014,2024}/`. The engine gains four reusable, edition-agnostic primitives:

1. **Upcast `split_repeated_damage` (`extra_targets_for_cast` + `use_resolved_ability`)**:
   - `split_repeated_damage` abilities combine with `spell.upcast: {dice_unchanged: true, extra_targets_per_level: 1}` so effective repeat count scales as `damage.repeat + extra_targets_for_cast(...)` (3 darts at slot 1 up to 11 at slot 9).
   - `extra_targets_for_cast` checks explicit `--slot`, then resolved `spell-slot-N` cost overrides (Pact Magic), then `ability.slot_level`.
   - Single-target casts direct all `effective_repeat` repeats at that target; multi-target casts require `targets.len() == effective_repeat` (duplicate targets allowed), group repeats per unique target, and trigger `OnTargetedSpell` defensive reactions (e.g. `Shield`) once per unique target before damage.
2. **Multi-Attack Projectiles (`TargetSpec.split_repeated_attack`, `CantripScaling.attacks_by_character_level`)**:
   - `Ability::split_attack()` enforces `target.type = creature`, `target.count >= 1`, a single `Effect::Attack`, and mutual exclusion with `split_repeated_damage`.
   - `content/check/spells.rs` (extracted from `content/check.rs` to keep all `tools/*/src/**/*.rs` files well under 2,500 lines) rejects combining `dice_by_character_level` and `attacks_by_character_level`, requires keys `>= 1` and attack counts `>= 1`, requires `split_repeated_attack: true` for `attacks_by_character_level`, and warns when tiers 5, 11, or 17 are absent.
   - `effective_attack_count` resolves cantrip beam counts by character level (fallback to `target.count`) and leveled ray counts via `base_count + extra_targets_for_cast(...)`. Target count validation (`1` or `effective_attack_count`) runs before spending action/slot. Mid-salvo target death skips remaining attacks against that dead target cleanly with a log line instead of aborting after slot expenditure.
3. **Attack `half_on_miss` & Condition `cast_level` Forwarding (`AttackEffect.half_on_miss`, `run_condition_triggers`)**:
   - `AttackEffect.half_on_miss` (wired into `AttackProfile`) applies `profile.damage` with `damage_scale = 0.5` (floored per part in `apply_attack_damage_parts`) and `crit = false` on a miss, without firing `on_hit`.
   - `run_condition_triggers` forwards `ActiveCondition.cast_level` into both `PredicateContext.slot_level` and `EffectSource.slot_level`, and `expr::validate_template` substitutes `1` for `{slot_level}` so `{slot_level}d4` validates statically.
4. **`DurationUntil::StartOfTargetNextTurn` (`start_of_target_next_turn`)**:
   - Wired through `DurationUntil`, `ActiveDuration::describe`, `engine/conditions.rs`, `engine/turns.rs` (`expire_start_phases` and `expire_subject_conditions`), and CLI `UntilArg`.

## 2. Data Changes (`LetsPlay/Rules/combat/{2014,2024}/`)

- **Deduplication**: Removed the duplicate 4-spell block (`chain-lightning`, `delayed-blast-fireball`, `sunbeam`, `eyebite`) pasted before `call-lightning` in both `2014/spells.yaml` and `2024/spells.yaml`.
- **Condition**: Added `acid-arrow-burning` (`end_of_turn` trigger dealing `{slot_level}d4` acid damage) in both `2014/conditions.yaml` and `2024/conditions.yaml`.
- **Spells (both editions, all `todo` entries cleared)**:
  - `magic-missile`: `upcast: {dice_unchanged: true, extra_targets_per_level: 1}`.
  - `scorching-ray`: `target: {type: creature, side: enemy, count: 3, split_repeated_attack: true}` + `upcast: {dice_unchanged: true, extra_targets_per_level: 1}`.
  - `eldritch-blast`: `target: {type: creature, side: enemy, count: 1, split_repeated_attack: true}` + `cantrip_scaling.attacks_by_character_level: {5: 2, 11: 3, 17: 4}`.
  - `acid-arrow`: `half_on_miss: true`, `on_hit: apply_condition(acid-arrow-burning, until: end_of_target_next_turn)`, `upcast.dice_by_level` for slots 3–9 (`5d4`..`11d4`).
  - `shocking-grasp`: `duration: {until: start_of_target_next_turn}`.

## 3. Invariants & Verification

- `STATE_SCHEMA_VERSION` stays `1`, save schema stays `10`, zero new crate dependencies, `LetsPlay/AGENTS.md` stays at 150 lines, and every `tools/*/src/**/*.rs` file stays `<= 2,500` lines.
- Contract tests: `tools/combat-sim/tests/structured_spells_b6.rs` (`b6_01`..`b6_07`) and updated `tools/combat-sim/tests/spell_data.rs`.
- Full workspace gates: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `TMPDIR=/tmp cargo test --workspace`, `check-leaks`, `check-letsplay`.
