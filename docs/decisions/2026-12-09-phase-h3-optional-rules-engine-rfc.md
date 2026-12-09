# 2026-12-09 Phase H3 RFC: Data-Driven Engine Wiring for `settings.optional_rules` & `settings.hardness`

- **Status**: **Approved by Owner (2026-12-09)** — Ready for implementation (all four §7 decision gates resolved below).
- **Date**: 2026-12-09
- **Context**: `docs/POST-V1.12-EXECUTION-PLAN.md` (Phase H2.4 evaluation & Phase H3), `docs/PROJECT-CHARTER.md` (2026-12-09 Decision Log)

## 1. Problem & Motivation

`save-meta.yaml` already persists two player-visible combat configuration blocks managed by `talkdnd settings`:
1. `settings.hardness` (`tactical` | `narrative`, with `encounter > scene > save` resolution in `tools/talkdnd/src/settings.rs`).
2. `settings.optional_rules` (`flanking`, `massive_damage`, `morale`, `spell_points`, all `false` by default).

Today, both blocks are **DM-adjudicated configuration flags only**:
- `combat-sim` never reads `save-meta.yaml` and never depends on `talkdnd` (a hard architectural invariant in `docs/PROJECT-CHARTER.md`).
- `combat-sim quick --mode` always defaults to `grid` (`grid | totm`) regardless of `settings.hardness`.
- Enabling any of the four `optional_rules` flags in `talkdnd` does not alter `combat-sim` attack advantage, damage-threshold shock rolls, NPC morale checks, or spell-point casting costs.

This RFC proposes a **strictly data-driven, additive, backward-compatible contract** to wire these flags into `combat-sim` without breaking crate boundaries, edition isolation (`2014` vs `2024`), or `STATE_SCHEMA_VERSION = 1`.

## 2. Non-Negotiable Constraints

1. **Crate Boundary**: `combat-sim` MUST NOT depend on `talkdnd`. Any shared contract either lives in `combat-sim` (`Ruleset`/`EncounterOptions`/CLI flags) or is passed explicitly by callers (`talkdnd` or the DM CLI).
2. **Edition Isolation & Data-Driven Rules**: Neither `2014` nor `2024` rule tables may be hardcoded into engine branches. Thresholds, tables, and formulas live in `LetsPlay/Rules/combat/{common,2014,2024}/rules.yaml` under an additive `rules.optional_rules` section; the engine reads only the merged rules.
3. **Zero Silent Behavioral Drift**: All four optional rules default to `false`, and `hardness` defaults to `tactical`. Existing saves, encounter states (`STATE_SCHEMA_VERSION = 1`), content pack FNV-1a hashes, and the 53-EU acceptance suite remain byte-identical when no flag is enabled.
4. **No New Third-Party Dependencies**: Pure Rust using existing workspace crates.

## 3. Proposed Architecture: Encounter-Scoped Options Snapshot

Rather than making `combat-sim` parse `save-meta.yaml` directly (which would couple the standalone engine to `talkdnd`'s save-manifest schema), encounter options flow through an explicit, additive snapshot:

```yaml
# Additive field on CombatState (serde default, skip_serializing_if = "is_default")
encounter_options:
  flanking: false
  massive_damage: false
  morale: false
  spell_points: false
```

- **CLI Entry**: `combat-sim start` / `combat-sim quick` accept optional flags `--flanking`, `--massive-damage`, `--morale`, `--spell-points` (or `--options-from <path>` reading a tiny versioned `combat-options.yaml` exported by `talkdnd` on `settings` / `start`).
- **`settings.hardness` → `quick --mode`**:
  - Option A (minimal): `talkdnd start` digest and `combat-sim` helper prompts explicitly surface `--mode totm` when effective `hardness == narrative`; `combat-sim quick` keeps `--mode grid` as its deterministic CLI default unless `--mode totm` or `--options-from` is passed.
  - Option B (automatic): `combat-sim quick` reads an optional `combat/options.yaml` sidecar maintained by `talkdnd settings hardness|optional-rules` when `--mode` is omitted, defaulting to `totm` under `narrative` and `grid` under `tactical`.
- **State Immutability**: Once an encounter starts, its `encounter_options` snapshot is frozen inside `<enc>.state.json` (just like the rules snapshot) so mid-encounter `settings` edits do not silently corrupt in-progress combat.

## 4. Subsystem Design Proposals

### 4.1 Flanking (`flanking: bool`)
- **Scope**: Grid mode only (`mode == grid`); ignored with a one-line log note in ToTM (`mode == totm`).
- **Mechanics (Data-Driven)**:
  - `rules.optional_rules.flanking`: `{ mode: "advantage" | "flat_bonus", bonus: 0, require_opposite_sides: true, disallow_incapacitated: true }`.
  - Default DMG 2014 variant grants melee attack **advantage** when an awake, non-incapacitated ally threatens the target from the opposite side/corner of the target's footprint using the existing `space.rs` footprint & reach kernel.
  - Optional `flat_bonus: +2` variant (common table houserule) is expressible purely in `rules.yaml` without engine forks.
- **Engine Seam**: `resolve_attack` / `ai::forecast` queries `space::is_flanked(state, attacker, target)` when `state.encounter_options.flanking` is true and logs `[flanking]` as the modifier reason.

### 4.2 Massive Damage (`massive_damage: bool`)
- **Scope**: Both Grid and ToTM.
- **Mechanics (Data-Driven)**:
  - `rules.optional_rules.massive_damage`: `{ threshold_ratio: 0.5, save_ability: "con", save_dc: 15, table: [...] }`.
  - Whenever a single damage instance deals `>= floor(max_hp * threshold_ratio)` and leaves the creature above 0 HP, the engine rolls the configured saving throw (`CON DC 15` by default).
  - On failure, rolls `d10` via the unified OS-entropy RNG against the data-driven `table` (e.g., drop to 0 HP, stunned until end of next turn, cannot take reactions / disadvantage on attacks, or `Note` for narrative shock) and applies supported conditions automatically while logging any manual/narrative effect.
- **Safety**: Instant-death-by-overflow (`remaining >= max_hp`) continues to run first unchanged.

### 4.3 Morale (`morale: bool`)
- **Scope**: NPC/hostile combatants only; PCs are never forced to flee by morale (preserving the charter's `player_choice` invariant).
- **Mechanics (Data-Driven)**:
  - `rules.optional_rules.morale`: `{ save_ability: "wis", save_dc: 10, triggers: ["first_bloodied", "half_side_down", "leader_down"] }`.
  - When a trigger fires for a side or solo creature, the engine rolls a Wisdom check/save against DC 10 (using the leader's WIS if present, else the creature's WIS) and records a `morale-broken` advisory state/condition or emits a structured `[MORALE]` log line for the DM/AI to initiate retreat/surrender.
  - **AI Integration**: `LegacyHeuristic`/`Utility`/`Search` treat `morale-broken` creatures as preferring Disengage/Dash away from hostiles rather than fighting to the death.

### 4.4 Spell Points (`spell_points: bool`)
- **Scope**: Highest cross-crate impact (`talkdnd` sheet/party sync + `combat-sim` cast planner).
- **Mechanics (Data-Driven)**:
  - `rules.optional_rules.spell_points`: `{ cost_by_level: {1: 2, 2: 3, 3: 5, 4: 6, 5: 7, 6: 9, 7: 10, 8: 11, 9: 13}, max_single_cast_per_level_6_to_9: 1 }`, plus a level-to-pool table in `classdata` / `rules.yaml`.
  - Full/half/third casters substitute `spell-points` resource for `spell-slot-1..9` (Pact Magic warlock slots remain separate per DMG rules; 6th–9th level slots track a per-long-rest `spell-points-high-N` 1/rest gate).
  - `combat-sim cast --slot N` checks `state.encounter_options.spell_points` and deducts `cost_by_level[N]` from `spell-points` instead of `spell-slot-N`.
- **Complexity Note**: Unlike `flanking`/`massive_damage`/`morale` (which are localized to `combat-sim`), `spell_points` touches `charsheet::derive`, `party-state.yaml` resource generation, `advancement` derivation, and `combat-sim` casting. Recommend phasing it behind the first three rules.

## 5. Schema, Integrity & Rollback Impact

- **Save Schema**: Stays at `10` (or `11` on admitted Linux ext4 saves); no save migration required.
- **`STATE_SCHEMA_VERSION`**: Stays at `1` (`encounter_options` is additive with `#[serde(default, skip_serializing_if = "EncounterOptions::is_default")]`).
- **Content Packs**: Tracked SRD `.pack.json` files and their FNV-1a hashes are untouched; `rules.optional_rules` lives in `LetsPlay/Rules/combat/common/rules.yaml` (and optional edition overrides).
- **Rollback**: Disabling flags or reverting the feature commits leaves all existing saves and states readable with zero data loss.

## 6. Proposed Phased Implementation (Post-Approval)

1. **Stage 1 (Options Seam + Flanking + Massive Damage)**: Add `EncounterOptions`, `rules.optional_rules` schema + `content check`, flanking in `space.rs`/`attack.rs`, and massive damage trigger in damage settlement.
2. **Stage 2 (Morale + Hardness Integration)**: Add morale triggers/logging + AI retreat behavior, plus the chosen `hardness` → `quick --mode` wiring (Option A or B).
3. **Stage 3 (Spell Points — Optional)**: Separate implementation PR after `talkdnd` resource derivation and `combat-sim` cast-plan contract tests are signed off.

## 7. Owner Decision Gates (Resolved 2026-12-09)

1. **`settings.hardness` → `combat-sim` coupling**: **Approved Option B** — `talkdnd settings` maintains a lightweight `combat/options.yaml` sidecar (included in `checkpoint` / `integrity`), automatically read by `combat-sim` when `--mode` or optional-rule flags are omitted while preserving explicit CLI override.
2. **Flanking default rule**: **Approved Option B** — default `mode: flat_bonus, bonus: 2` (+2 flat melee attack bonus) in `common/rules.yaml`, while still supporting `mode: advantage` via `rules.yaml` configuration.
3. **Morale enforcement**: **Approved Hybrid (Minions/Regular NPCs = Option A, Bosses = Option B)** — regular NPCs/hostiles apply `morale-broken` automatically (driving AI retreat/surrender), while Boss monsters (e.g., creatures with `legendary_resistance`, `legendary_actions`, or explicit boss/morale-immune metadata) emit a `[MORALE]` DM-advisory prompt only and are never forced to flee.
4. **Spell Points priority**: **Approved Option A** — include `spell_points` in the same post-`v1.13.0` delivery wave alongside `flanking`, `massive_damage`, and `morale` (covering `charsheet::derive`, `party-state.yaml`, and `combat-sim` cast planning).
