# 2026-12-09 Phase H3 RFC: Multiclassing Support (`CharFile`, `classdata`, Spell Slots & Advancement Boundaries)

- **Status**: **Approved by Owner (2026-12-09)** — Ready for implementation (M1+M2 scope; all §7 decision gates resolved below).
- **Date**: 2026-12-09
- **Context**: `docs/POST-V1.12-EXECUTION-PLAN.md` (Phase H3), `docs/PROJECT-CHARTER.md` (single-class advancement boundary & 2026-11-30 protocol freeze)

## 1. Problem & Motivation

TalkDND's character model (`tools/talkdnd/src/charsheet.rs`, `classdata/`, `progress.rs`, `advancement/`) currently assumes **single-class characters**:
- `CharFile.info["class"]` stores a single class string, and `CharFile.combat["level"]` stores a single integer.
- `CharFile.spells` (`SpellLists`) stores a single `mode` (`known` | `prepared` | `spellbook`) and a single `ability` (`wis`, `int`, `cha`).
- `progress::level_up`, `charsheet::derive`, and `advancement` (`identity-preview --derive` / `submit`) derive Hit Dice, HP, proficiencies, Extra Attack, ASI/Feat opportunities, and spell slots from one `ClassDef`.

Players running campaigns past level 3 frequently request multiclassing (e.g., Fighter 2 / Wizard 3 or Paladin 6 / Warlock 2). Supporting multiclassing safely requires explicit decisions on schema evolution, 2014 vs 2024 ruleset differences, multiclass spellcasting math, and — critically — how multiclass characters interact with the frozen schema-11 D-protocol advancement boundary.

## 2. Non-Negotiable Constraints

1. **Edition Isolation (`2014` vs `2024`)**: Multiclass prerequisites, starting/gained proficiencies, spell-slot tables, and subclass unlock levels (2014 varies by class: L1/L2/L3; 2024 unified at L3) MUST be loaded from edition-specific data (`classes-2014.yaml` / `classes-2024.yaml`), never hardcoded by class name.
2. **Backward Compatibility**: All existing single-class schema-10 and schema-11 saves MUST continue to load, render, fight, and level up without forced migration.
3. **Advancement Protocol Freeze Integrity**: Per the 2026-11-30 / 2026-12-05 owner decisions, cross-platform POSIX advancement expansion stays frozen, and the Linux ext4 schema-11 D-protocol (`advancement submit` / `recover`) MUST NOT silently weaken its `before/after` provenance guarantees.
4. **No Hardcoded Class Names in `combat-sim`**: `combat-sim` continues to consume flat `Creature` blocks (`level`, `resources`, `abilities`, `extra_attacks`, `features`). Multiclass aggregation happens in `talkdnd` when deriving the combat block.

## 3. Proposed Data Model (Additive `CharFile` Extension)

Add an optional, ordered `classes` vector to `CharFile` (`Saves/<slot>/sheets/<id>.yaml`):

```yaml
# Additive field on CharFile (omitted for legacy single-class sheets)
classes:
  - id: fighter
    level: 2
    subclass: null
    primary: true      # First class taken at character level 1 (full starting proficiencies)
  - id: wizard
    level: 3
    subclass: evocation
    primary: false     # Subsequent class (uses multiclass_proficiencies from classdata)
```

- **Single-Class Fallback**: When `classes` is absent or empty, `CharFile` behaves identically to today (reading `info["class"]` and `combat["level"]`).
- **Invariant Checks**:
  - `sum(c.level for c in classes) == combat.level` (total character level, capped at 20).
  - Exactly one entry has `primary: true` (the level-1 class).
  - No duplicate class `id` entries.
  - Proficiency bonus (`prof`) and cantrip scaling (`cantrip_scaling`) always use **total character level**, whereas ASI/Feat opportunities and class features use **per-class level**.

## 4. Ruleset & Mechanics Design (Data-Driven)

### 4.1 Prerequisites & Multiclass Proficiencies (`classdata`)
Extend `ClassDef` in `tools/talkdnd/src/classdata/` (and the corresponding `classes-{2014,2024}.yaml` data) with two additive fields:
- `multiclass_prereq`: structured expression (e.g., `all: [{ability: str, min: 13}, {ability: cha, min: 13}]` or `any: [{ability: str, min: 13}, {ability: dex, min: 13}]`).
  - Both the **existing class(es)** and the **new class** must satisfy their prerequisites before taking level 1 in a new class (RAW in both 2014 and 2024).
  - Optional `--ignore-prereq --dm-confirm "<reason>"` flag for DM-approved table exceptions, audited in the session log.
- `multiclass_proficiencies`: `{ armor: [...], weapons: [...], tools: [...], skills_choose: N }`, distinct from level-1 starting proficiencies.

### 4.2 Hit Points & Mixed Hit Dice
- **HP on Level-Up**: Uses the **newly incremented class's** hit die (`d6`/`d8`/`d10`/`d12`) + CON modifier (average or rolled, recorded in `tail_md` with the class tag, e.g., `Lv 4 (wizard 2): +6 HP`).
- **Hit Dice Pools**:
  - Single-class characters keep the existing `hit-dice` resource unchanged.
  - Multiclass characters with distinct hit-die sizes track typed pools (`hit-dice-d10`, `hit-dice-d6`, etc.) in `party-state.yaml`, and `char rest short --hd <N> [--die d10]` allows choosing which die pool to spend.
  - Long-rest recovery uses total Hit Dice count (2014: `max(1, total / 2)` across pools; 2024: all spent pools).

### 4.3 Multiclass Spellcasting & Pact Magic Separation
- **Per-Class Spell Lists**: Extend `CharFile.spells` (or add `spells_by_class: BTreeMap<String, SpellLists>`) so each casting class keeps its own `mode`, `ability`, `prepared`/`known`/`book` lists, and per-class spell attack/DC (`combat` block notes or per-spell casting override).
- **Combined Spell Slots**:
  - Each `ClassDef` declares `caster_weight`: `full` (`1`), `half` (`1/2`, rounded down in 2014 / rounded up in 2024 per SRD 5.2.1), `third` (`1/3`, subclass-granted), or `pact` (excluded from combined table).
  - Combined effective caster level `ECL` indexes the standard 1–20 multiclass slot table in `rules.yaml` to produce `spell-slot-1..9`.
  - **Pact Magic (`pact`)**: Kept in separate `pact-slot-N` (or `spell-slot-L` with `recharge: short`) resources; usable with any known/prepared spell per RAW, never merged into `ECL`.
- **Preparation/Learning Boundary**: Each class prepares/learns spells **individually** as if single-classed at its own class level (e.g., Wizard 3 / Cleric 2 has 3rd-level combined slots for upcasting, but only prepares up to 2nd-level Wizard spells and 1st-level Cleric spells).

### 4.4 Extra Attack & Stacking Rules
- Per RAW, non-Fighter Extra Attack features do not stack; `combat-sim` already reads the **maximum** `extra_attacks` across creature/passive features (no engine change needed).
- Unarmored Defense: RAW grants only the first Unarmored Defense acquired; `charsheet::derive` preserves the first recorded formula and warns on conflict rather than stacking.

## 5. Interaction with Schema-11 Advancement & D-Protocol

Because `tools/talkdnd/src/advancement*` and `docs/PROJECT-CHARTER.md` explicitly scope the current schema-11 D-protocol (`advancement identity-preview --derive` / `submit`) to **single-class advancement**:
- **Recommended Phase-1 Boundary (Safe Default)**:
  - `talkdnd progress level-up <name> --class <new_or_existing_class>` handles multiclass level-ups on schema-10 saves (and M3.5 audited hand-edits on Windows/macOS).
  - On schema-11 saves, `advancement identity-preview` / `submit` **fails closed** with a clear message when `classes.len() > 1` (refusing automated D-protocol commit until a dedicated schema-12 multiclass derivation contract is verified).
- **Alternative (High Cost)**: Extend schema-11/12 D-protocol derivation (`advancement/derive.rs`) to track per-class ASI provenance, mixed HP chains, and multi-ability spell blocks. Not recommended for initial delivery.

## 6. Phased Rollout Plan (Post-Approval)

| Stage | Scope | Schema / Compatibility Impact |
| --- | --- | --- |
| **M1** | `CharFile.classes` additive model + `classdata` prerequisites/proficiencies + `talkdnd progress level-up --class <id>` + mixed Hit Dice | Backward-compatible (single-class sheets unchanged); schema-11 D-protocol fails closed on multiclass |
| **M2** | `spells_by_class` + edition-specific `ECL` multiclass spell slot derivation + Pact Magic separation + `talkdnd char spells --class <id>` | Additive `CharFile` block; `combat-sim` stays flat and class-agnostic |
| **M3** | Optional: Schema-12 multiclass D-protocol derivation (separate RFC/evidence gate) | Deferred unless owner prioritizes Linux ext4 automated multiclass submit |

## 7. Owner Decision Gates (Resolved 2026-12-09)

1. **Edition Rule Fidelity**: All edition-specific multiclass rules (ability prerequisites, multiclass proficiencies, subclass unlock levels, and half-caster combined caster-level rounding: 2014 rounds down, 2024 SRD 5.2.1 rounds up) strictly follow the save's selected ruleset (`5e-*` / `5.5e-*`) via `classes-{2014,2024}.yaml` with no separate rule toggle.
2. **Prerequisite Override**: **Approved** — enforce RAW ability prerequisites by default, and allow explicit DM table-houserule override via `--ignore-prereq --dm-confirm "<reason>"` (audited in the session log).
3. **Compatibility / Schema Policy**: **Approved per-card `CharFile.version = 2`** — single-class cards remain `version = 1` (zero forced save migration); multiclass cards write `version = 2` so older binaries fail closed cleanly with filename and version number.
4. **Schema-11 Linux ext4 D-Protocol Boundary**: **Approved fail-closed** — M1+M2 multiclass level-ups use `talkdnd level-up --class <id>` (and M3.5 audited hand-edit where applicable), while schema-11 `advancement identity-preview --derive` / `submit` fails closed on multiclass characters (`classes.len() > 1`) until a dedicated schema-12 contract is verified.
