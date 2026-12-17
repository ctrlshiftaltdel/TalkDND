# Wave B12 Design: Dual-Edition Restoration, Spatial-Zone & Flight/Teleport Spells

- **Date**: 2026-12-17
- **Branch**: `feat/wave-b12-utility-spatial-spells`
- **Scope**: 5 dual-edition (SRD 5.1 2014 & SRD 5.2.1 2024) restoration, spatial-zone, flight, and teleportation spells (`lesser-restoration`, `darkness`, `silence`, `fly`, `dimension-door`) backed by minimal, edition-agnostic schema and engine primitives.

## Summary of Primitives & Spells

### 1. Condition Restoration (`lesser-restoration`)
- **Data-only**: Reuses existing `Effect::Choice` + `RemoveCondition` across both editions (`[bard, cleric, druid, paladin, ranger]`, L2 Abjuration, Touch, Instantaneous):
  - **2014**: `activation: action`; 5 `--option` choices (`blinded`, `deafened`, `paralyzed`, `poisoned`, or DM `note` for ending one disease).
  - **2024**: `activation: bonus` (`casting_time.unit: bonus_action`); 4 `--option` choices (`blinded`, `deafened`, `paralyzed`, `poisoned`).

### 2. Magical Darkness (`ZoneTag::MagicalDarkness`, `darkness`)
- **Schema (`content/schema/ability.rs`)**: Added `ZoneTag::MagicalDarkness` (`magical_darkness`).
- **Engine (`engine/senses.rs`, `engine/zones.rs`)**:
  - `obscurement_at` treats `ZoneTag::MagicalDarkness` as `Obscurement::Heavy`, blocking both normal vision and ordinary `darkvision` (which only shifts `Light`, not `Obscurement`).
  - `can_see` and `vision_profile` exclude `ZoneTag::MagicalDarkness` when evaluating `truesight` (while retaining non-magical heavy obscurement such as `Fog Cloud`), and `blindsight` continues to see clearly within range.
- **Data**: L2 Evocation, Action, 60 ft, Conc 10 min, 15-ft-radius sphere with `tags: [magical_darkness]` in both 2014 and 2024 (`[sorcerer, warlock, wizard]`).

### 3. Silenced Zones (`ZoneTag::Silenced`, `ConditionDef.blocks_verbal_spells`, `silence`)
- **Schema (`content/schema/ability.rs`, `content/schema/scene.rs`)**: Added `ZoneTag::Silenced` (`silenced`) and `ConditionDef.blocks_verbal_spells: bool`.
- **Engine (`engine/zones/geometry.rs`, `engine/abilities.rs`)**:
  - Added `combatant_in_silenced_zone` and checked both `blocks_verbal_spells` conditions and `Silenced` zones in `validate_spell_cast` before spending any action or spell slot (failing closed with a clear error unless `--ignore-components` is passed).
- **Data**: Added helper condition `silenced` in `common/conditions.yaml` (`implies: [deafened]`, `blocks_verbal_spells: true`, `damage_taken` `immunity` for `[thunder]`) and L2 Illusion ritual `silence` (20-ft-radius sphere, `tags: [silenced]`, `on_appear`/`on_enter`/`on_leave`/`on_end` aura sync) in both 2014 and 2024 (`[bard, cleric, ranger]`).

### 4. Condition-Granted Flight & Hover (`ConditionDef.fly_speed_ft`, `ConditionDef.hover`, `fly`)
- **Schema (`content/schema/scene.rs`)**: Added `ConditionDef.fly_speed_ft: Option<u32>` and `ConditionDef.hover: bool`.
- **Engine (`engine/spatial.rs`, `engine/flight.rs`, `engine/conditions.rs`)**:
  - Added `condition_fly_speed` and `effective_flight_capability`, wiring condition-granted fly speed and hover into `effective_fly_speed`, `flight_check`, and `fly`.
  - Updated `handle_condition_removed` so removing a condition that granted `fly_speed_ft` or `hover` triggers `maybe_fall_after_condition` if the creature is still aloft without remaining flight support.
- **Data**: Added `flying-spell` (`fly_speed_ft: 60`, `hover: false`) and `flying-spell-hover` (`fly_speed_ft: 60`, `hover: true`) in `common/conditions.yaml`; 2014 `fly` applies `flying-spell`, 2024 `fly` applies `flying-spell-hover` (both upcast `+1` target/slot level, `[sorcerer, warlock, wizard]`).

### 5. Blind Teleport & Mishap Damage (`TeleportEffect.require_sight`, `TeleportEffect.mishap_damage`, `dimension-door`)
- **Schema & Validation (`content/schema/effect.rs`, `content/check/walker.rs`)**: Added `require_sight: bool` (default `true` for backward compatibility with `misty-step`) and `mishap_damage: Option<Box<DamageEffect>>` to `TeleportEffect`; validated `range > 0` and `mishap_damage.dice`.
- **Engine (`engine/effects.rs::apply_teleport_effect`)**: Checks line of sight (`Cover::Total`) when `require_sight` is `true`, and when a destination cell is blocked or occupied, applies `mishap_damage` to the caster and aborts the teleport cleanly (keeping the spent action/slot) if `mishap_damage` is set, or refuses with an error when `None`.
- **Data**: Added L4 Conjuration `dimension-door` (500-ft blind teleport, `require_sight: false`, `mishap_damage: {dice: "4d6", type: force}`) in both 2014 and 2024 (`[bard, sorcerer, warlock, wizard]`).

## Invariants Preserved
- Zero new crates or dependencies; zero production `.unwrap()`.
- `STATE_SCHEMA_VERSION` remains `1`; save schema remains `10`; `CharFile.version` and `LegacyHeuristic` default AI are unchanged.
- No `.pack.json` files or `LetsPlay/AGENTS.md` modified.
- All `tools/*/src/**/*.rs` files remain `<= 2,500` lines.
