# Wave B13 Design: Dual-Edition Mobility, Stabilization & Combat Buff Spells

- **Date**: 2026-12-17
- **Branch**: `feat/wave-b13-mobility-buff-spells`
- **Scope**: 5 dual-edition (SRD 5.1 2014 & SRD 5.2.1 2024) mobility, stabilization, and combat buff spells (`expeditious-retreat`, `jump`, `spare-the-dying`, `enlarge-reduce`, `mirror-image`) backed by minimal, edition-agnostic schema and engine primitives.

## Summary of Primitives & Spells

### 1. Bonus-Action Dash (`expeditious-retreat`)
- **Data-only**: Reuses existing `Effect::Action(BasicAction::Dash)` + `sustained_action: {activation: bonus}` in both 2014 and 2024 (`[sorcerer, warlock, wizard]`, L1 Transmutation, Bonus Action, Self, Conc 10 min). Casting grants an immediate Dash (`+effective_speed` to `speed_left`) and applies `expeditious-retreat`; subsequent turns invoke `--sustain` as a Bonus Action with zero slot spend.

### 2. Jump Buffs (`jump`)
- **Data-only**: Helper conditions `jump-2014` and `jump-2024` in `common/conditions.yaml` (`[druid, ranger, sorcerer, wizard]`, L1 Transmutation, Touch, 1 min, non-Concentration):
  - **2014**: `activation: action`, single target, applies `jump-2014` (triple jump distance).
  - **2024**: `activation: bonus` (`casting_time.unit: bonus_action`), `upcast: {extra_targets_per_level: 1, dice_unchanged: true}`, applies `jump-2024` (spend 10 ft movement to jump up to 30 ft once per turn).

### 3. Stabilization & Cantrip Range Scaling (`spare-the-dying`)
- **Schema (`content/schema/effect.rs`, `content/schema/ability.rs`)**:
  - Added `Effect::Stabilize(StabilizeEffect)` with `exclude_creature_types: Vec<String>`.
  - Added `CantripScaling.range_by_character_level: BTreeMap<u8, i32>` (validated in `content/check/spells.rs`).
- **Engine (`engine/effects.rs`, `engine/helpers.rs`, `engine/abilities.rs`)**:
  - `apply_stabilize_effect` checks creature-type exclusions (reusing `creature_type_matches`), skips dead or `> 0 HP` creatures with a log note, and stabilizes 0-HP living creatures (`death_saves.stable = true`).
  - `effective_ability_range` resolves cantrip range tiers by character level (leaving `abilities.rs` at 0 net added lines).
- **Data**: 2014 (`[cleric]`, Touch 5 ft, `exclude_creature_types: [undead, construct]`) vs 2024 (`[cleric, druid]`, 15 ft with `range_by_character_level: {5: 30, 11: 60, 17: 120}`, no type exclusion).

### 4. Size Shift & Min-Total Damage Penalties (`enlarge-reduce`)
- **Schema (`content/schema/scene.rs`, `content/schema/effect.rs`)**:
  - Added `ConditionDef.size_delta: i8` (`+1` Enlarge, `-1` Reduce) and `CombatantState::effective_size`.
  - Added `Modifier.min_total: Option<i32>` honored in `damage_roll_modifiers`, `triggers.rs`, and `effects.rs` so Reduce's `-1d4` penalty cannot lower a positive damage roll below `1`.
- **Data**: `enlarged` (`size_delta: 1`, STR check/save Advantage, `+1d4` non-spell damage) and `reduced` (`size_delta: -1`, STR check/save Disadvantage, `-1d4` `min_total: 1` non-spell damage); dual-edition `enlarge-reduce` (2014 `[sorcerer, wizard]` vs 2024 `[bard, druid, sorcerer, wizard]`) with top-level `Choice` (`--option 1` Enlarge / `--option 2` Reduce) and CON save.

### 5. Data-Driven Illusory Duplicates (`mirror-image`)
- **Schema & State (`content/schema/scene.rs`, `content/check/walker.rs`, `state.rs`, `engine/conditions.rs`)**:
  - Added `ConditionDef.mirror_duplicates: Option<MirrorDuplicatesSpec>` with `MirrorDuplicatesMode::PreRollD20 { thresholds, ac_base }` and `MirrorDuplicatesMode::OnHitD6 { min_die }`, plus additive `ActiveCondition.charges: Option<u32>`.
- **Engine (`engine/resolve.rs`)**:
  - `attacker_immune_to_mirror_duplicates` bypasses duplicates when the attacker is `blinded` or perceives the target with `blindsight` or `truesight` within range.
  - `try_mirror_image_pre_roll` (2014 mode) rolls d20 against `thresholds[remaining - 1]` (6/8/11) and compares the attack roll against `ac_base + DEX mod`, destroying a duplicate on hit and leaving it intact on miss.
  - `try_mirror_image_on_hit` (2024 mode) rolls `remaining` d6s after a hit is confirmed, redirecting and destroying 1 duplicate on any die `>= min_die` (3+).
- **Data**: `mirror-image-2014` and `mirror-image-2024` in `common/conditions.yaml`; 2014 `[sorcerer, warlock, wizard]` vs 2024 `[bard, sorcerer, warlock, wizard]`.

## Invariants Preserved
- Zero new crates or dependencies; zero production `.unwrap()`.
- `STATE_SCHEMA_VERSION` remains `1`; save schema remains `10`.
- No `.pack.json` files or `LetsPlay/AGENTS.md` modified.
- All `tools/*/src/**/*.rs` files remain `<= 2,500` lines.
