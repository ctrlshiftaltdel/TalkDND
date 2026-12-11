# Batch 3 B5a: Structured L6–9 Conditional-Threshold & Regeneration Spells Design

- **Date**: 2026-12-11
- **Tracking Issue**: #562 (`v1.16.0` backlog)
- **Scope**: Five high-level SRD spells across both 2014 (SRD 5.1) and 2024 (SRD 5.2.1) editions — `harm` (6), `divine-word` (7), `regenerate` (7), `power-word-stun` (8), and `power-word-kill` (9) — plus the minimal data-driven engine primitives they share.

## 1. Engine & Schema Primitives (Edition-Agnostic)

All edition differences remain strictly in YAML data under `LetsPlay/Rules/combat/{2014,2024}/spells.yaml`. The engine gains five reusable primitives:

1. **`Predicate::TargetHpAtMost(i32)` + `Effect::If { when, then, otherwise }`**: Evaluates current target HP before branching to `then` or `otherwise` effect lists. Enables HP-threshold spells (`Power Word Stun`, `Power Word Kill`, `Divine Word`) without hardcoded spell IDs.
2. **`Effect::Kill { to, reason }`**: Drops the target to 0 HP and kills it outright (skipping death saves for PCs via 3 death save failures; triggering `on_death` and `dead_monster_condition` for monsters).
3. **`DamageEffect.min_hp: Option<i32>`**: Floors post-damage HP to `min_hp` (without healing a target already below `min_hp`), validated non-negative in `content check`. Used by 2014 `Harm` (`min_hp: 1`); omitted in 2024 `Harm`.
4. **`DamageEffect.reduce_max_hp: bool` + `CombatantState.max_hp_reduction: i32`**: On a full damage hit (and explicitly cleared on half-damage saves in `apply_save_effect`), reduces the target's effective max HP (`max_hp - max_hp_reduction`, clamped to min 1) by necrotic damage dealt. Cleared on Long Rest; `skip_serializing_if = "is_zero_i32"` preserves `STATE_SCHEMA_VERSION = 1` byte-compatibility with legacy saves.
5. **`ConditionDef.triggers: Vec<Trigger>`**: Runs condition-owned `start_of_turn` / `end_of_turn` triggers. `start_of_turn` runs in `start_turn` *before* death saves so `regenerating` (`heal: 1` at start of turn) wakes a 0-HP dying creature to 1 HP before death saves roll, matching RAW.

## 2. Helper Conditions (`LetsPlay/Rules/combat/common/conditions.yaml`)

- **`power-word-stun-slowed`**: `flags: [speed_zero]`, `duration_default: {until: start_of_source_next_turn}`. Used by 2024 `Power Word Stun` when target HP > 150.
- **`regenerating`**: `triggers: [{on: start_of_turn, effects: [{heal: {dice: "1", to: self}}]}]`. Used by `Regenerate` in both editions.

## 3. Spell Matrix & Edition Differences (Data-Only)

| Spell | Lvl | 2014 (SRD 5.1) | 2024 (SRD 5.2.1) | DM-Adjudicated Boundary |
| --- | --- | --- | --- | --- |
| `harm` | 6 | CON half 14d6 necrotic; `min_hp: 1`; fail reduces max HP | CON half 14d6 necrotic (can drop to 0); fail reduces max HP (min 1) | 1-hour expiry / disease removal (2014) |
| `divine-word` | 7 | Bonus action, 30 ft, CHA save, 5 HP tiers (`<=20` kill, `<=30`, `<=40`, `<=50`, `>50`) | Same 5 HP tiers | Planar banishment (celestial/elemental/fey/fiend); hearing check (2014) |
| `regenerate` | 7 | 1 min cast (guarded in combat), `4d8+15` heal + `regenerating` (60 min) | Same (`a prayer wheel` material) | Severed limb regrowth after 2 minutes |
| `power-word-stun` | 8 | `<=150` stunned (EOT CON save); `>150` no effect | `<=150` stunned (EOT CON save); `>150` `power-word-stun-slowed` until caster's next turn | None |
| `power-word-kill` | 9 | `<=100` instant kill; `>100` no effect | `<=100` instant kill; `>100` `12d12` psychic | None |

None of the five spells carry an upcast table (`upcast: None`).

## 4. Verification

- Contract tests: `tools/combat-sim/tests/structured_spells_b5a.rs` (B5a-01..B5a-07) and updated `tools/combat-sim/tests/spell_data.rs` (2014: 94 spells, 2024: 95 spells).
- Removed the 5 legacy placeholder entries from `LetsPlay/Rules/combat/2014/srd/srd-spells.yaml`.
- Full workspace gates (`fmt`, `clippy -D warnings`, `test --workspace`, `check-leaks`, `check-letsplay`, dual-edition `content check` = 0 errors).
