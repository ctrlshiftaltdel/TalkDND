# Wave B11 Design: Dual-Edition Tactical Utility & Protection Spells

- **Date**: 2026-12-17
- **Branch**: `feat/wave-b11-tactical-utility`
- **Scope**: 5 dual-edition (SRD 5.1 2014 & SRD 5.2.1 2024) tactical utility and protection spells (`misty-step`, `protection-from-evil-and-good`, `hunters-mark`, `enhance-ability`, `pass-without-trace`) backed by minimal, edition-agnostic schema and engine primitives.

## Summary of Primitives & Spells

### 1. Teleportation (`Effect::Teleport`, `misty-step`)
- **Schema (`tools/combat-sim/src/content/schema/effect.rs`)**: Added `Effect::Teleport(TeleportEffect)` (`teleport: {range, to}`).
- **Engine (`state.rs`, `engine/abilities.rs`, `engine/effects.rs`, `engine/helpers.rs`)**:
  - `prepare_ability_use` resolves a cell (`x,y`) or zone destination via `resolve_area_center` when `effects_have_teleport` is true, passing it through transient `EncounterState::teleport_destination`.
  - `apply_teleport_effect` validates range, bounds, obstacles, and occupancy, moves the creature directly without spending movement or provoking opportunity attacks, and fires `zones::fire_move`.
- **Data**: Upgraded `misty-step` in both `2014/spells.yaml` and `2024/spells.yaml` from a manual note stub to `teleport: {range: 30, to: self}`.

### 2. Creature-Type-Filtered Protection (`protection-from-evil-and-good`)
- **Schema (`content/schema/effect.rs`, `content/schema/scene.rs`)**: Added `Predicate::AttackerCreatureType(Vec<String>)` (`attacker_creature_type`) and `ConditionDef.immune_conditions_from_types: Vec<TypedConditionImmunity>`.
- **Validation (`content/check.rs`)**: Validates every condition ID in `immune_conditions_from_types`.
- **Engine (`engine/predicates.rs`, `engine/conditions.rs`)**: Added `creature_type_matches` (matching exact or prefix creature types such as `fiend (demon)`), evaluated `AttackerCreatureType`, and added `condition_granted_typed_immunity` in `apply_condition_internal` to reject `charmed`/`frightened` applied by protected creature types.
- **Data**: Added `protection-from-evil-and-good` helper condition in `common/conditions.yaml` and structured entries in both editions (2014 `[cleric, paladin, warlock, wizard]` vs 2024 `[cleric, druid, paladin, warlock, wizard]`).

### 3. Self-Linked Quarry Mark & Skill Check Modifiers (`hunters-mark`)
- **Schema (`content/schema/effect.rs`)**: Added `ModifierFilter.skill: Option<Vec<String>>` and `DamageEffect.inherit_attack_type: bool`.
- **Engine (`engine/effects.rs`, `engine/modifiers.rs`, `engine/predicates.rs`)**:
  - Fixed `Effect::ApplyCondition` with `to: self, link: true` to link the condition to `context.target` (the quarry) rather than self, enabling `Predicate::LinkedIsTarget` on self-held hunter's-mark conditions.
  - Threaded `PredicateContext.skill` into `modifier_filter_matches` and upgraded `check_modifiers` to collect `Bonus`/`Penalty` terms alongside `Advantage`/`Disadvantage` across all check callers (`actions.rs`, `movement.rs`, `flight.rs`, `saves.rs`, `effects.rs`).
- **Data**: Added `hunters-mark-2014` (`1d6` `weapon` damage on non-spell hits vs linked quarry + Perception/Survival advantage) and `hunters-mark-2024` (`1d6` `force` damage on any attack hit vs linked quarry + Perception/Survival advantage), with `sustained_action: {activation: bonus}` for mark transfer and `cast_level_at_least` duration scaling (1 hr / 8 hr / 24 hr).

### 4. Multi-Option Ability Enhancement (`enhance-ability`)
- **Data**: Added `enhance-ability-{str,dex,con,int,wis,cha}` in `common/conditions.yaml` and dual-edition `enhance-ability` (`extra_targets_per_level: 1`):
  - 2014 (`[bard, cleric, druid, sorcerer]`): 6 `--option` choices including Bear's Endurance (CON check advantage + `2d6` Temp HP).
  - 2024 (`[bard, cleric, druid, ranger, sorcerer, wizard]`): 5 `--option` choices (STR/DEX/INT/WIS/CHA, no CON/Temp HP).

### 5. Ally-Scoped Stealth Aura (`pass-without-trace`)
- **Schema (`content/schema/ability.rs`)**: Added `ZoneSpec.ally_only: bool`.
- **Engine (`engine/zones/triggers.rs::is_hostile_excluded`)**: Excludes non-allies when `ally_only: true`.
- **Data**: Added `pass-without-trace` condition (`+10` `check` bonus filtered to `skill: [stealth]`) and 30-ft `follow_caster: true, ally_only: true` aura (`sphere` in 2014, `emanation` in 2024) in both editions (`[druid, ranger]`).

## Invariants Preserved
- Zero new crates or dependencies; zero production `.unwrap()`.
- `STATE_SCHEMA_VERSION` remains `1`; save schema remains `10`.
- No `.pack.json` files modified; `LetsPlay/AGENTS.md` untouched.
- All `tools/*/src/**/*.rs` files remain `<= 2,500` lines.
