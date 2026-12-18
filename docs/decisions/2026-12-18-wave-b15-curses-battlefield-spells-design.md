# Wave B15 Design: Dual-Edition Curses, Weapon Enchantments & Battlefield Control Spells

- **Date**: 2026-12-18
- **Branch**: `feat/wave-b15-curses-battlefield-spells`
- **Scope**: 5 dual-edition (SRD 5.1 2014 & SRD 5.2.1 2024) weapon-enchantment, curse, and battlefield control spells (`shillelagh`, `heat-metal`, `bestow-curse`, `confusion`, `resilient-sphere`) backed by minimal, edition-agnostic schema and engine primitives.

## Summary of Primitives & Spells

### 1. Condition-Driven Weapon Enchantment (`ConditionDef.weapon_enchant`, `shillelagh`)
- **Schema (`content/schema/scene.rs`)**: Added `WeaponEnchantSpec { use_spellcasting_ability, damage_die, dice_by_character_level, damage_type, weapons }` and `ConditionDef.weapon_enchant: Option<WeaponEnchantSpec>`.
- **Engine (`engine/resolve.rs::apply_weapon_enchant`)**: When a combatant makes a non-spell melee attack whose weapon ID/name matches `weapons`, overrides `to_hit` with `spellcasting_mod + prof`, replaces the base damage die with the character-level-scaled die + spellcasting modifier, and optionally overrides the damage type (e.g. `force`).
- **Data**:
  - **2014**: `range_text: "Touch"`, applies `shillelagh-2014` (`1d8`, spellcasting ability, club/quarterstaff).
  - **2024**: `range_text: "Self"`, top-level `Choice` (`--option 1` Force / `--option 2` normal damage), applies `shillelagh-2024-force` or `shillelagh-2024` with cantrip scaling `1d8/1d10/1d12/2d6` at levels `1/5/11/17`.

### 2. Repeatable Heat Damage & Debuff (`heat-metal`)
- **Data-only**: Reuses `sustained_action: {activation: bonus}`, `upcast.dice_by_level` (`2d8`..`9d8`), and `heat-metal-disadv` (`attack_roll` + `check` Disadvantage until `start_of_source_next_turn`) in both 2014 and 2024 (`[bard, druid]`).

### 3. Slot-Conditional Concentration Drop (`Ability.no_concentration_at_slot`, `bestow-curse`)
- **Schema (`content/schema/ability.rs`)**: Added `Ability.no_concentration_at_slot: Option<u8>`.
- **Engine (`engine/abilities/resolution.rs`)**: When `slot_level >= no_concentration_at_slot`, skips `begin_concentration_with_rng` and sets `effect_source.concentration = false`.
- **Data**: L3 Necromancy (`[bard, cleric, wizard]`), `no_concentration_at_slot: 5`, 4 `--option` curse modes (attack disadvantage, checks/saves disadvantage, start-of-turn WIS save reminder, and `+1d8` necrotic rider via linked `bestow-curse-rider`), with slot-scaled duration (`1m / 10m / 8h / 24h`).

### 4. Bonus-Action Lockout & Upcast Area Radius (`ConditionFlag::NoBonusActions`, `UpcastSpec.extra_radius_ft_per_level`, `confusion`)
- **Schema (`content/schema/scene.rs`, `content/schema/ability.rs`)**: Added `ConditionFlag::NoBonusActions` and `UpcastSpec.extra_radius_ft_per_level: Option<i32>`.
- **Engine (`engine/attack.rs::spend_action`, `engine/abilities/resolution.rs`)**: Rejects `Activation::Bonus` when `NoBonusActions` is active; scales `ability.area.radius` by `extra_radius_ft_per_level * (slot_level - base_slot)` when upcast.
- **Data**: 10-ft-radius sphere (`+5` ft per slot above 4th), WIS save, end-of-turn repeat WIS save; **2014** `confused-2014` (`no_reactions`) vs **2024** `confused-2024` (`no_reactions` + `no_bonus_actions`).

### 5. Two-Way Enclosure Barrier (`ConditionDef.cannot_target_others`, `resilient-sphere`)
- **Schema (`content/schema/scene.rs`)**: Added `ConditionDef.cannot_target_others: bool`.
- **Engine (`engine/helpers.rs::ensure_can_target_other`, `engine/resolve.rs`, `engine/abilities/entrypoints.rs`, `engine/abilities/resolution.rs`)**: Blocks an enclosed creature from attacking or targeting creatures outside its enclosure.
- **Data**: `resilient-sphere` condition (`untargetable: true`, `cannot_target_others: true`, `flags: [speed_halved]`); **2014** `evocation` vs **2024** `abjuration` (`[wizard]`).

## Invariants Preserved
- Zero new crates or dependencies; zero production `.unwrap()`.
- `STATE_SCHEMA_VERSION` remains `1`; save schema remains `10`.
- No `.pack.json` files or `LetsPlay/AGENTS.md` modified.
- All `tools/*/src/**/*.rs` files remain `<= 2,500` lines.
