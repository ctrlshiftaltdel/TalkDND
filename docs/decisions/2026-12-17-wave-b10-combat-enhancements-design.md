# Wave B10 Design: Dual-Edition Combat Enhancements & Retaliation Spells

- **Date**: 2026-12-17
- **Branch**: `feat/wave-b10-combat-enhancements`
- **Scope**: 5 dual-edition (SRD 5.1 2014 & SRD 5.2.1 2024) combat enhancement and retaliation spells (`fire-shield`, `freedom-of-movement`, `magic-weapon`, `ray-of-enfeeblement`, `haste`) backed by minimal, edition-agnostic schema and engine primitives.

## Summary of Primitives & Spells

### 1. Defender `OnHitTaken` Condition Triggers (`fire-shield`)
- **Engine (`engine/resolve.rs`, `engine/triggers.rs`)**: Wired `run_condition_triggers_for` to execute `TriggerWhen::OnHitTaken` triggers on the defender's active conditions after an incoming attack hits (with `crit: false`, `predicate_context.attacker = Some(attacker)`, `predicate_context.target = Some(defender)`, and `EffectContext.target = Some(attacker)`), reusing existing `Predicate::AttackKind(Melee)` and `Predicate::AttackerWithin(5)`.
- **Data**:
  - Added `fire-shield-warm` (Cold resistance + `2d8` Fire melee retaliation within 5 ft) and `fire-shield-chill` (Fire resistance + `2d8` Cold melee retaliation within 5 ft) in `LetsPlay/Rules/combat/common/conditions.yaml`.
  - Added `fire-shield` (L4 Evocation, Action, Self, 10 min, non-Concentration, top-level `Choice` `--option 1` Warm / `--option 2` Chill; 2014 `[wizard]` vs 2024 `[druid, sorcerer, wizard]`) to both editions.

### 2. Difficult-Terrain Immunity (`freedom-of-movement`)
- **Schema (`content/schema/scene.rs`)**: Added `ignore_difficult_terrain: bool` (`#[serde(default, skip_serializing_if = "is_false")]`) to `ConditionDef`.
- **Engine (`engine/helpers.rs`, `engine/movement.rs`)**: Added `ignores_difficult_terrain` (checking active conditions and implied chains) and wired it into both `spatial_movement_map` and legacy `move_to_at` (using un-doubled `step.edge_distance` and skipping zone difficult-terrain penalties).
- **Data**:
  - Added `freedom-of-movement` condition (`immune_conditions: [paralyzed, restrained]`, `ignore_difficult_terrain: true`) in `common/conditions.yaml`.
  - Added `freedom-of-movement` (L4 Abjuration, Action, Touch, 1 hr, non-Concentration; 2014 single-target vs 2024 `upcast: {extra_targets_per_level: 1, dice_unchanged: true}`) to both editions.

### 3. Slot-Tiered Buffs via `Predicate::CastLevelAtLeast` (`magic-weapon`)
- **Schema (`content/schema/effect.rs`)**: Added `Predicate::CastLevelAtLeast(u8)` (`cast_level_at_least`).
- **Engine (`engine/predicates.rs`)**: Evaluates `context.slot_level.unwrap_or(0) >= i32::from(*minimum)`.
- **Data**:
  - Added `magic-weapon-1`, `magic-weapon-2`, and `magic-weapon-3` in `common/conditions.yaml` granting `+1`/`+2`/`+3` to non-spell `attack_roll` and `damage_roll`.
  - Added `magic-weapon` (L2 Transmutation, Bonus Action, Touch, 1 hr, `upcast: {dice_unchanged: true}`) using nested `Effect::If` with `cast_level_at_least`: 2014 Concentration + `[paladin, wizard]` + `>= 6` (+3) / `>= 4` (+2) / else (+1); 2024 non-Concentration + `[paladin, ranger, sorcerer, wizard]` + `>= 6` (+3) / `>= 3` (+2) / else (+1).

### 4. Damage Halving & Ability-Filtered Damage Modifiers (`ray-of-enfeeblement`)
- **Schema (`content/schema/effect.rs`)**: Added `ModifierEffect::Half`.
- **Engine (`engine/modifiers.rs`, `engine/triggers.rs`, `engine/effects.rs`)**: Upgraded `damage_roll_bonus` to `damage_roll_modifiers`, threading `attack_ability` into `PredicateContext.ability` so `filter: {ability: [str]}` works on `ModifierApplies::DamageRoll`, clamping damage roll totals at `>= 0` after penalties, and halving damage roll totals (`total / 2`) with `halved[<label>]` logging when `ModifierEffect::Half` matches.
- **Data**:
  - Added `enfeebled-2014` (`damage_roll` `half` on non-spell STR attacks), `enfeebled-2024-pass` (`ends_on: [own_attack]`, next-attack disadvantage), and `enfeebled-2024` (`-1d8` on all damage rolls + disadvantage on STR attacks, saves, and checks) in `common/conditions.yaml`.
  - `2014/spells.yaml` `ray-of-enfeeblement`: ranged spell attack -> `enfeebled-2014` (`save_ends: {ability: con, at: end_of_turn}`).
  - `2024/spells.yaml` `ray-of-enfeeblement`: CON save -> fail applies `enfeebled-2024` (`save_ends: con`), pass applies `enfeebled-2024-pass` (`until: start_of_source_next_turn`).

### 5. Speed Doubling & End-of-Condition Follow-Up (`haste`)
- **Schema (`content/schema/scene.rs`)**: Added `speed_doubled: bool` and `on_remove_condition: Option<String>` to `ConditionDef`.
- **Validation (`content/check.rs`)**: Validates `on_remove_condition` references a known condition ID.
- **Engine (`engine/spatial.rs`, `engine/conditions.rs`, `engine/concentration.rs`, `engine/turns.rs`, `engine/dispel.rs`)**:
  - Wired `has_speed_doubled` into `effective_speed_with_halving` (`speed *= 2`).
  - Added `handle_condition_removed` applying `on_remove_condition` when a condition ends on a living creature (`hp > 0`), invoked on concentration break, duration expiry, dispel, and explicit removal.
- **Data**:
  - Added `hasted` (`speed_doubled: true`, `on_remove_condition: haste-lethargic`, `+2` AC, DEX save advantage) and `haste-lethargic` (`implies: [incapacitated]`, `flags: [speed_zero]`, `duration_default: {until: end_of_target_next_turn}`) in `common/conditions.yaml`.
  - Added `haste` (L3 Transmutation, Action, 30 ft, Concentration 1 min, `[sorcerer, wizard]`) to both editions.

## Invariants Preserved
- Zero new crates or dependencies.
- `STATE_SCHEMA_VERSION` remains `1`; save schema remains `10`.
- No `.pack.json` files modified; `LetsPlay/AGENTS.md` untouched.
- Zero `.unwrap()` calls added to production code; all `tools/*/src/**/*.rs` files remain `<= 2,500` lines.
