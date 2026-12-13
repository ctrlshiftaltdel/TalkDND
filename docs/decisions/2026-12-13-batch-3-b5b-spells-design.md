# Batch 3 B5b: Structured L6–9 Multi-Target, Charge-Zone & Sustained Spells Design

- **Date**: 2026-12-13
- **Scope**: The remaining four high-level SRD spells queued in `docs/decisions/2026-12-10-batch-3-l6-9-spells-design.md` §7 across both 2014 (SRD 5.1) and 2024 (SRD 5.2.1) editions — `chain-lightning` (6), `delayed-blast-fireball` (7), `sunbeam` (6), and `eyebite` (6) — plus three minimal edition-agnostic engine primitives.

## 1. Engine & Schema Primitives (Edition-Agnostic)

All edition differences remain strictly in YAML data under `LetsPlay/Rules/combat/{2014,2024}/spells.yaml`. The engine gains three reusable primitives:

1. **Multi-target leaping & target-count upcasting (`TargetSpec.{unique_targets, secondary_range_ft}`, `UpcastSpec.extra_targets_per_level`)**:
   - `unique_targets: true` forbids repeating a combatant in `targets` before spending actions or slots.
   - `secondary_range_ft: Some(r)` checks `targets[0]` against `ability.range` (plus cover) from the actor, and checks `targets[1..]` against `r` from `targets[0]` (ignoring `ability.range`/cover from the actor).
   - `extra_targets_per_level: Some(n)` adds `n * (slot - base_level)` creature targets when upcast above `spell.level`.
2. **Charge-accumulating zones & end-of-zone detonation (`ZoneTriggers.on_end`, `ZoneSpec.charge_dice_per_turn`, `ActiveZone.charge_stacks`)**:
   - `charge_caster_zones` increments `charge_stacks` at the end of the caster's turn for active zones declaring `charge_dice_per_turn`.
   - `on_end` fires on pre-removal zone members when a zone ends via `zone remove`, concentration break, or duration expiry, adding `charge_stacks * charge_dice_per_turn` onto the main damage dice. Zones are removed from `state.zones` before `on_end` and concentration cleanup run, preventing double detonation.
3. **Sustained concentration actions & save-success immunity (`Ability.sustained_action`, `ConcentrationState.immune_targets`, `cast --sustain`)**:
   - `cast ... --sustain` validates active concentration on that ability, spends only `sustained_action.activation` (no spell slot, no turn-cast slot limit, no Counterspell trigger, no new zone), and preserves `slot_level` and `concentration: true` so newly applied conditions remain linked to the active concentration.
   - When `immune_on_save_success: true`, any target that succeeds on a saving throw (including Legendary Resistance) is recorded in `ConcentrationState.immune_targets` and rejected on subsequent `--sustain` calls for that casting.

## 2. Helper Conditions (`LetsPlay/Rules/combat/common/conditions.yaml`)

- **`eyebite-asleep`**: `implies: [unconscious]`, `ends_on: [damage_taken]`.
- **`eyebite-panicked`**: `implies: [frightened]`.
- **`eyebite-sickened`**: `modifiers: [{applies: attack_roll, effect: disadvantage}, {applies: check, effect: disadvantage}]`.

## 3. Spell Matrix & Edition Differences (Data-Only)

| Spell | Lvl | 2014 (SRD 5.1) | 2024 (SRD 5.2.1) | DM-Adjudicated Boundary |
| --- | --- | --- | --- | --- |
| `chain-lightning` | 6 | 150 ft primary + 3 within 30 ft; DEX half 10d8 lightning; `+1` target/slot | Same (`three silver pins` material) | Unattended objects |
| `delayed-blast-fireball` | 7 | 20-ft sphere bead, `+1d6`/turn, `on_end` DEX half (ignore cover) 12d6 fire; upcast 8/9: 13d6/14d6 | Same (`up to 1 minute`, lowercase material) | Touch/throw bead (DEX save, 40 ft); igniting unattended flammables |
| `sunbeam` | 6 | `[druid, sorcerer, wizard]`; 60×5 ft line CON half 6d8 radiant + `blinded` until caster's next turn; `--sustain` | Adds `cleric` to class list | Sunlight mote (30-ft bright / 30-ft dim); 2014 undead/ooze save disadvantage |
| `eyebite` | 6 | 60 ft WIS save; `--option 1` asleep, `2` panicked, `3` `eyebite-sickened` (EOT WIS `save_ends`); `--sustain` | `--option 3` applies `poisoned` (no EOT save) | Shaking asleep target awake; Panicked Dash & 60-ft sight-break movement |

## 4. Verification

- Contract tests: `tools/combat-sim/tests/structured_spells_b5b.rs` (`b5b_01`..`b5b_09`), `tools/combat-sim/tests/spell_data.rs` (2014: 98 spells, 2024: 99 spells), `tools/combat-sim/tests/area_regression.rs`, `tools/combat-sim/tests/service_api.rs`, `tools/combat-sim/tests/no_content_names.rs`.
- Removed the 4 legacy placeholder entries from `LetsPlay/Rules/combat/2014/srd/srd-spells.yaml`.
- Full workspace gates (`fmt`, `clippy -D warnings`, `TMPDIR=/tmp cargo test --workspace`, `check-leaks`, `check-letsplay`, dual-edition `content check` = 0 errors, `pdf2md` pytest).
