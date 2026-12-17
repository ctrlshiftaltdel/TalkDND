# Wave B8 Design: Structured Combat Buffs & Control Spells

- **Date**: 2026-12-17
- **Branch**: `feat/wave-b8-combat-buffs-control`
- **Scope**: 5 dual-edition (SRD 5.1 2014 & SRD 5.2.1 2024) combat buff and control spells (`blur`, `invisibility`, `longstrider`, `blindness-deafness`, `heroism`) backed by minimal, edition-agnostic schema and engine primitives.

## Summary of Primitives & Spells

### 1. Vision-Aware Incoming Disadvantage (`blur`)
- **Schema (`tools/combat-sim/src/content/schema/effect.rs`)**: Added `Predicate::AttackerHasBlindsightOrTruesight(Flag)` (`attacker_has_blindsight_or_truesight`).
- **Engine (`engine/predicates.rs`)**: Evaluates `AttackerHasBlindsightOrTruesight` by reusing `senses::parse_senses`, `senses::sense_distance`, and `senses::senses_in_range` for Blindsight and Truesight across both live attack resolution (`resolve.rs`) and AI attack forecasts (`attack.rs`).
- **Data**:
  - Added `blurred` helper condition in `LetsPlay/Rules/combat/common/conditions.yaml` with `modifiers: [{applies: incoming_attack, effect: disadvantage, when: {not: {attacker_has_blindsight_or_truesight: true}}}]`.
  - Added `blur` (L2 Illusion, V, Concentration, 1 min, Self) to both `2014/spells.yaml` and `2024/spells.yaml`.

### 2. Self/Ally Cast `EndsOn::OwnSpell` Ordering (`invisibility`)
- **Engine (`engine/abilities.rs`, `engine/helpers.rs`)**: Added `effects_have_attack` so non-attack spells fire `EndsOn::OwnSpell` before applying their own effects (preventing self-cast `invisibility` or `sanctuary` from immediately ending the condition they just applied), while attack spells continue to fire `EndsOn::OwnSpell` after resolving attacks so an unseen caster retains attack advantage on that cast.
- **Data**:
  - Added `invisibility` (L2 Illusion, V/S/M, Concentration, 1 hr, Touch, `+1` target per slot level above 2nd) to both editions:
    - `2014/spells.yaml`: `ends_on: [own_attack, own_spell]`.
    - `2024/spells.yaml`: `ends_on: [own_attack, own_spell, deals_damage]`.

### 3. Speed Buff via `ModifierApplies::Speed` (`longstrider`)
- **Data**:
  - Added `longstrider` helper condition in `LetsPlay/Rules/combat/common/conditions.yaml` with `modifiers: [{applies: speed, effect: bonus, value: 10}]`, reusing Wave B7's `ModifierApplies::Speed`.
  - Added `longstrider` (L1 Transmutation, V/S/M, non-Concentration, 1 hr, Touch, `+1` target per slot level above 1st) to both `2014/spells.yaml` and `2024/spells.yaml`.

### 4. Choice + End-of-Turn Save-Ends Control (`blindness-deafness`)
- **Data**:
  - Added `blindness-deafness` (L2 Necromancy, V, non-Concentration, 1 min, CON save vs `{spell_dc}`, `Choice` `--option 1` `blinded` / `--option 2` `deafened` with `save_ends: {ability: con, dc: "{spell_dc}", at: end_of_turn}`, `+1` target per slot level above 2nd) to both editions:
    - `2014/spells.yaml`: range `30` ft (`range_text: "30 feet"`).
    - `2024/spells.yaml`: range `120` ft (`range_text: "120 feet"`).

### 5. Condition-Granted Immunities & Source Spellcasting Triggers (`heroism`)
- **Schema (`content/schema/scene.rs`)**: Added `immune_conditions: Vec<String>` (`#[serde(default, skip_serializing_if = "Vec::is_empty")]`) to `ConditionDef`.
- **Validation (`content/check.rs`)**: Validates every condition ID listed in `ConditionDef.immune_conditions` exists in the content registry.
- **Engine (`engine/conditions.rs`, `engine/modifiers.rs`, `engine/triggers.rs`, `engine/attack.rs`, `engine/helpers.rs`)**:
  - Added `condition_granted_immunity` checking active conditions (and implied condition chains); `apply_condition_internal` rejects/no-ops applying an immune condition with a clear log line (`{target} is immune to {condition} ({granting})`), and `collect_modifiers` / `run_condition_triggers_for` suppress modifiers/triggers of conditions to which the holder is currently immune.
  - Added `condition_source: Option<usize>` on `EffectSource`, populated from `ActiveCondition.source` in `run_condition_triggers` and `run_condition_triggers_for`; `helpers::source_context` resolves `{spell_mod}` / `{spell_attack}` / `{spell_dc}` from the condition source combatant when present, while `apply_temp_hp_effect` enforces `rolled.max(0)` and non-stacking Temp HP.
- **Data**:
  - Added `heroism` helper condition in `common/conditions.yaml` with `immune_conditions: [frightened]` and a `start_of_turn` trigger granting `temp_hp: {dice: "{spell_mod}", to: self}`.
  - Added `heroism` (L1 Enchantment, V/S, Concentration, 1 min, Touch, `+1` target per slot level above 1st) to both `2014/spells.yaml` (documenting 2014's end-of-spell temp HP loss in `manual`) and `2024/spells.yaml`.

## Invariants Preserved
- Zero new crates or dependencies.
- `STATE_SCHEMA_VERSION` remains `1`; save schema remains `10`.
- No `.pack.json` files modified; `LetsPlay/AGENTS.md` untouched.
- Zero `.unwrap()` calls added to production code; all `tools/*/src/**/*.rs` files remain `<= 2,500` lines.

## Verification
- Added `tools/combat-sim/tests/structured_spells_b8.rs` covering all 5 spells across both 2014 and 2024 editions.
- Updated `tools/combat-sim/tests/spell_data.rs` to pin metadata, edition differences, and upcast tables for all 5 new spells in both editions.
