# Wave B14 Design: Dual-Edition Wards, Banishment & Barrier Spells

- **Date**: 2026-12-18
- **Branch**: `feat/wave-b14-wards-banishment-spells`
- **Scope**: 5 dual-edition (SRD 5.1 2014 & SRD 5.2.1 2024) ward, mobility, banishment, and spell-barrier spells (`feather-fall`, `spider-climb`, `warding-bond`, `banishment`, `globe-of-invulnerability`) backed by minimal, edition-agnostic schema and engine primitives.

## Summary of Primitives & Spells

### 1. Safe Fall Negation (`ConditionDef.negate_fall_damage`, `feather-fall`)
- **Schema (`content/schema/scene.rs`)**: Added `ConditionDef.negate_fall_damage: bool`.
- **Engine (`engine/flight.rs::apply_fall`)**: When a falling creature holds an active condition with `negate_fall_damage: true`, fall damage is negated (`0`), Prone is not applied on landing, safe descent is logged, and the condition ends on landing.
- **Data**: Added `feather-fall` helper condition in `common/conditions.yaml` and L1 Reaction `feather-fall` (60 ft, up to 5 unique targets, 1 min, `[bard, sorcerer, wizard]`) in both 2014 and 2024.

### 2. Condition-Granted Climb Speed (`ConditionDef.climb_speed_equals_walk`, `spider-climb`)
- **Schema (`content/schema/scene.rs`)**: Added `ConditionDef.climb_speed_equals_walk: bool`.
- **Engine (`engine/spatial.rs`, `engine/movement.rs`)**: Added `effective_climb_speed` returning `max(innate_climb, effective_speed)` when `climb_speed_equals_walk` is active, wired into elevation-change climb checks in `movement.rs`.
- **Data**: Added `spider-climb` condition in `common/conditions.yaml` and L2 Conc `spider-climb` (`[sorcerer, warlock, wizard]`): single target in 2014 vs `upcast: {extra_targets_per_level: 1, dice_unchanged: true}` in 2024.

### 3. Shared-Damage Mystic Bond (`share_damage_with_source`, `max_source_distance_ft`, `unique_per_source`, `warding-bond`)
- **Schema (`content/schema/scene.rs`)**: Added `share_damage_with_source: bool`, `max_source_distance_ft: Option<i32>`, and `unique_per_source: bool` on `ConditionDef`.
- **Engine (`engine/conditions.rs`, `engine/damage.rs`, `engine/movement.rs`, `engine/effects.rs`)**:
  - `apply_condition_internal` clears any prior `unique_per_source` bond involving either the new caster or new target when recast.
  - `apply_damage_rolls` deals equal untyped shared damage to the bond's `source` combatant (without re-entering bond sharing) and automatically ends sourced bonds whenever the caster drops to `0 HP`.
  - `enforce_max_source_distance` runs after movement and teleportation, ending bonds separated beyond `max_source_distance_ft` (60 ft).
- **Data**: Added `warding-bond` condition (`+1` AC, `+1` save, Resistance to all damage, shared damage, max 60 ft, unique per source) and L2 non-Conc `warding-bond` (`cost_gp: 50`, 2014 `[cleric]` vs 2024 `[cleric, paladin]`).

### 4. Untargetable / Removed from Battlefield (`ConditionDef.untargetable`, `banishment`)
- **Schema (`content/schema/scene.rs`)**: Added `ConditionDef.untargetable: bool`.
- **Engine (`engine/helpers.rs`, `engine/abilities/targeting.rs`)**: `ensure_targetable` rejects direct targeting of any combatant holding an `untargetable` condition, and `area_members` / `area_targets` exclude untargetable creatures from AoEs.
- **Data**: Added `banished` condition (`implies: [incapacitated]`, `untargetable: true`) and L4 Conc `banishment` (CHA save, `+1` target/slot level upcast, `[cleric, paladin, sorcerer, warlock, wizard]`; **2014 range 60 ft vs 2024 range 30 ft**).

### 5. Spell-Level Zone Barrier (`blocks_spells_up_to_level`, `blocks_spells_scale_with_slot`, `globe-of-invulnerability`)
- **Schema (`content/schema/ability.rs`)**: Added `ZoneSpec.blocks_spells_up_to_level: Option<u8>` and `ZoneSpec.blocks_spells_scale_with_slot: bool`.
- **Engine (`engine/zones/geometry.rs`, `engine/zones.rs`, `engine/abilities/resolution.rs`)**:
  - `spell_blocked_by_barrier` computes the barrier's effective max blocked level from `ZoneSpec` + `ActiveZone.cast_level` (no extra persisted field on `ActiveZone`), blocking spells whose base level is `<= max_level` when the target is inside the barrier and the caster is outside.
  - `use_resolved_ability` filters `effective_targets` through `spell_blocked_by_barrier` for all spells (single-target, multi-target, and AoE).
- **Data**: L6 Conc `globe-of-invulnerability` (Self, immobile 10-ft-radius sphere, `blocks_spells_up_to_level: 5`, `blocks_spells_scale_with_slot: true`, `[sorcerer, wizard]`) in both 2014 and 2024.

## Invariants Preserved
- Zero new crates or dependencies; zero production `.unwrap()`.
- `STATE_SCHEMA_VERSION` remains `1`; save schema remains `10`; `ActiveZone` persisted layout unchanged.
- No `.pack.json` files or `LetsPlay/AGENTS.md` modified.
- All `tools/*/src/**/*.rs` files remain `<= 2,500` lines.
