# Wave B9 Design: Dual-Edition Battlefield Control & Protection Spells

- **Date**: 2026-12-17
- **Branch**: `feat/wave-b9-control-protection`
- **Scope**: 5 dual-edition (SRD 5.1 2014 & SRD 5.2.1 2024) battlefield control and protection spells (`entangle`, `grease`, `barkskin`, `beacon-of-hope`, `death-ward`) backed by minimal, edition-agnostic schema and engine primitives.

## Summary of Primitives & Spells

### 1. Zone `exclude_caster: bool` (`entangle`)
- **Schema (`tools/combat-sim/src/content/schema/ability.rs`)**: Added `exclude_caster: bool` (`#[serde(default, skip_serializing_if = "is_false")]`) to `ZoneSpec`.
- **Engine (`engine/zones/triggers.rs::is_hostile_excluded`)**: When `exclude_caster` is true, zone membership/trigger checks (`on_appear`, `on_enter`, `on_turn_start`, `on_turn_end`, `on_leave`) skip `zone.source`, while `difficult_terrain` remains active for all creatures.
- **Data**:
  - `2014/spells.yaml` `entangle`: L1 Conjuration, Action, 90 ft, Concentration up to 1 min, 20-ft cube (`difficult_terrain`), `escape: {condition: restrained, ability: str, activation: action}`, `on_appear` STR save -> `restrained`, `classes: [druid]`, `exclude_caster: false`.
  - `2024/spells.yaml` `entangle`: same zone with `exclude_caster: true` and `classes: [druid, ranger]`.

### 2. Multi-Trigger Prone Zone (`grease`)
- **Data**:
  - `2014/spells.yaml` & `2024/spells.yaml` `grease`: L1 Conjuration, Action, 60 ft, non-Concentration, 1 min, 10-ft cube (`difficult_terrain`), `on_appear` / `on_enter` / `on_turn_end` DEX save -> `prone`; 2014 `classes: [wizard]` vs 2024 `classes: [sorcerer, wizard]`.

### 3. AC Floor (`ModifierEffect::Minimum`) (`barkskin`)
- **Schema (`content/schema/effect.rs`)**: Added `ModifierEffect::Minimum`.
- **Validation (`content/check.rs::modifiers`)**: Ensures `ModifierEffect::Minimum` is only used with `ModifierApplies::Ac` and carries a numeric `value`.
- **Engine (`engine/attack.rs::effective_ac`)**: Evaluates all `ModifierEffect::Minimum` modifiers and raises AC to `max(computed_ac, floor)`, recording the delta term in the AC breakdown.
- **Data**:
  - Added `barkskin-16` (`{applies: ac, effect: minimum, value: 16}`) and `barkskin-17` (`{applies: ac, effect: minimum, value: 17}`) in `LetsPlay/Rules/combat/common/conditions.yaml`.
  - `2014/spells.yaml` `barkskin`: Action, Concentration, Up to 1 hour, applies `barkskin-16`.
  - `2024/spells.yaml` `barkskin`: Bonus Action, non-Concentration, 1 hour, applies `barkskin-17`.

### 4. Death Save Modifiers & Maximized Healing (`ModifierApplies::DeathSave`, `ModifierEffect::Maximize`) (`beacon-of-hope`)
- **Schema (`content/schema/effect.rs`)**: Added `ModifierApplies::DeathSave` and `ModifierEffect::Maximize`.
- **Dice (`dice.rs`)**: Added `DiceExpr::roll_max(&self) -> RollRecord` evaluating every die at its maximum face value.
- **Engine (`engine/flight.rs::death_save_at`, `engine/effects.rs::apply_heal_effect`, `engine/damage.rs::heal`)**:
  - `death_save_at` collects `ModifierApplies::DeathSave` (Advantage/Disadvantage/Bonus/Penalty, combined with exhaustion disadvantage) and logs sources on the roll.
  - Both spell healing (`apply_heal_effect`) and direct healing (`engine::heal`) check `ModifierApplies::HealingReceived` for `ModifierEffect::Maximize`, taking maximum die values and logging `maximized[<label>]`.
- **Data**:
  - Added `beacon-of-hope` condition in `common/conditions.yaml` granting WIS save advantage, death save advantage, and maximized healing received.
  - Added `beacon-of-hope` (L3 Abjuration, Action, 30 ft, Concentration up to 1 min, up to 10 unique allies) to both editions.

### 5. Prevent Drop to 0 HP & Instant-Death Negation (`ConditionDef::prevent_drop_to_zero`) (`death-ward`)
- **Schema (`content/schema/scene.rs`)**: Added `prevent_drop_to_zero: bool` (`#[serde(default, skip_serializing_if = "is_false")]`) to `ConditionDef`.
- **Engine (`engine/conditions.rs::consume_prevent_drop_to_zero`, `engine/damage.rs::apply_damage_rolls`, `engine/effects.rs::apply_kill_effect`)**:
  - When damage reduces a creature from `hp > 0` to `hp <= 0`, `consume_prevent_drop_to_zero` clamps `hp = 1`, removes the condition instance, logs the save, and skips unconscious/dying/death transitions.
  - When `KillEffect` targets a creature holding a `prevent_drop_to_zero` condition, the kill is negated, the condition instance is removed, and the negation is logged.
- **Data**:
  - Added `death-ward` condition (`prevent_drop_to_zero: true`) in `common/conditions.yaml`.
  - Added `death-ward` (L4 Abjuration, Action, Touch, non-Concentration, 8 hours) to both editions.

## Invariants Preserved
- Zero new crates or dependencies.
- `STATE_SCHEMA_VERSION` remains `1`; save schema remains `10`.
- No `.pack.json` files modified; `LetsPlay/AGENTS.md` untouched.
- Zero `.unwrap()` calls added to production code; all `tools/*/src/**/*.rs` files remain `<= 2,500` lines.

## Verification
- Added `tools/combat-sim/tests/structured_spells_b9.rs` covering all 5 spells and engine primitives across both 2014 and 2024 editions.
- Updated `tools/combat-sim/tests/spell_data.rs` to pin SRD metadata and edition differences for all 5 spells.
