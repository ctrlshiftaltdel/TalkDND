# Wave B7 Design: Everyday Combat Buffs, Debuffs & Temporary HP Spells

- **Date**: 2026-12-16
- **Branch**: `feat/wave-b7-combat-buffs-debuffs`
- **Scope**: 5 dual-edition (2014 & 2024) combat spells (`false-life`, `ray-of-frost`, `chill-touch`, `bane`, `divine-favor`) backed by minimal, edition-agnostic schema and engine primitives.

## Summary of Primitives & Spells

### 1. `Effect::TempHp(TempHpEffect)` (`false-life`)
- **Schema (`tools/combat-sim/src/content/schema/effect.rs`)**: Added `Effect::TempHp(TempHpEffect)` (`temp_hp` key in `EFFECT_KEYS` and `EffectVisitor`) with `TempHpEffect { dice: ExprValue, to: TargetRef }`.
- **Engine (`engine/effects.rs`, `engine/abilities.rs`, `engine/zones.rs`, `engine/zones_end.rs`)**:
  - `apply_temp_hp_effect` evaluates and rolls `dice` via `source_context`, applies D&D's non-stacking temporary HP rule (`new_temp = current.max(rolled)`), and logs whether temp HP was gained, replaced, or kept higher.
  - `replace_main_dice` scales `Effect::TempHp` so `spell.upcast.dice_by_level` replaces `TempHpEffect.dice` cleanly.
- **Validation (`content/check.rs`, `content/check/spells.rs`)**: Validates `TempHpEffect.dice` expressions and counts `Effect::TempHp` as a main-dice effect for `upcast.dice_by_level`.
- **Data**:
  - `2014/spells.yaml` `false-life`: `temp_hp: {dice: "1d4+4", to: self}` with upcast levels 2..=9 (`1d4+9` .. `1d4+44`).
  - `2024/spells.yaml` `false-life`: `temp_hp: {dice: "2d4+4", to: self}` with upcast levels 2..=9 (`2d4+9` .. `2d4+44`).

### 2. Speed Reduction via Existing `ModifierApplies::Speed` (`ray-of-frost`)
- **Data**:
  - Added `ray-of-frost-slowed` in `LetsPlay/Rules/combat/common/conditions.yaml` with `modifiers: [{applies: speed, effect: bonus, value: -10}]`.
  - Updated `ray-of-frost` `on_hit` in both `2014/spells.yaml` and `2024/spells.yaml` to apply `ray-of-frost-slowed` with `duration: {until: start_of_source_next_turn}`.

### 3. `ModifierEffect::Immunity` on `ModifierApplies::HealingReceived` (`chill-touch`)
- **Engine (`engine/effects.rs::apply_heal_effect`, `engine/damage.rs::heal`)**:
  - Both spell healing and direct healing check collected `ModifierApplies::HealingReceived` modifiers for `ModifierEffect::Immunity`.
  - When present, healing is blocked completely (0 HP regained, never revives a 0-HP creature, logs `{name} cannot regain HP ({label})`).
- **Data**:
  - Added `chill-touch-no-heal` in `common/conditions.yaml` with `modifiers: [{applies: healing_received, effect: immunity}]`.
  - `2014/spells.yaml` `chill-touch`: applies `chill-touch-no-heal` until `start_of_source_next_turn` (undead disadvantage prose kept in `notes`).
  - `2024/spells.yaml` `chill-touch`: applies `chill-touch-no-heal` until `end_of_source_next_turn`.

### 4. `ModifierEffect::Penalty` (`bane`)
- **Schema (`content/schema/effect.rs`)**: Added `ModifierEffect::Penalty`.
- **Engine & AI (`engine/modifiers.rs`, `engine/attack.rs`, `engine/resolve.rs`, `engine/effects.rs`, `engine/damage.rs`, `engine/spatial.rs`, `ai/plan.rs`)**:
  - Rolls `value` and negates its total (`-total`) via `negate_roll_record`, formatting negative dice/flat terms cleanly in logs (e.g., `-1d4(3)[baned]`) across attack rolls, incoming attacks, saving throws, save-fail forecasts, damage rolls, AC, healing, and speed.
- **Data**:
  - Updated `baned` in `common/conditions.yaml` from manual-only to `modifiers: [{applies: attack_roll, effect: penalty, value: "1d4"}, {applies: save, effect: penalty, value: "1d4"}]`.

### 5. Condition `on_hit` Triggers (`divine-favor`)
- **Engine (`engine/triggers.rs::run_condition_triggers_for`, `engine/resolve.rs`)**:
  - Executes `ConditionDef.triggers` matching `TriggerWhen::OnHit` / `OnMiss` during attack resolution, respecting condition immunity, implied condition chains, and `once_per`, while propagating `crit`, `is_spell` (`source_tags` + `profile.tags`), `attack` facts, and `target` into `EffectContext`.
- **Data**:
  - Added `divine-favor` condition in `common/conditions.yaml` with `triggers: [{on: on_hit, when: {not: {is_spell: true}}, effects: [{damage: {dice: "1d4", type: radiant}}]}]`.
  - `2014/spells.yaml` `divine-favor`: `concentration: true`, `duration: {minutes: 1}`, applies `divine-favor` to `self`.
  - `2024/spells.yaml` `divine-favor`: `concentration: false`, `duration: {minutes: 1}`, applies `divine-favor` to `self`.

## Invariants Preserved
- Zero new crates or dependencies.
- `STATE_SCHEMA_VERSION` remains `1`; save schema remains `10`.
- No `.pack.json` files modified; `LetsPlay/AGENTS.md` untouched.
- Zero `.unwrap()` calls added to production code; all `tools/*/src/**/*.rs` files remain `<= 2,500` lines.

## Verification
- Added `tools/combat-sim/tests/structured_spells_b7.rs` covering all 5 spells across both 2014 and 2024 editions.
- Updated `tools/combat-sim/tests/manual_gate.rs` (switched note-only pin from `false-life` to `detect-magic`) and `tools/combat-sim/tests/spell_data.rs` (pinned `false-life` upcast tables for both editions).
