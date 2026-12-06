# v1.9.0 CLI Final Acceptance Report

- **Date**: 2026-12-06
- **Version**: `v1.9.0` (`talkdnd 1.9.0` / `combat-sim 1.9.0`)
- **Rubric**: [2026-12-02 CLI Final Release Acceptance](2026-12-02-cli-final-release-acceptance.md) (`#435` — 53 EUs, 11 weighted axes, `S >= 90.00`, M3 <= `floor(0.2 * n_i)` per axis, X1–X6 gates)
- **Owner X2 Policy**: macOS tested via GitHub Actions `macos-15` CI; missing macOS manual evidence does not block release.

## 1. Weighted Scorecard (`S = 95.4738 >= 90.00`)

| Axis | Name | Weight `w_i` | `n_i` | PASS (1.0) | M3 (0.5) | M3.5 (0.5) | FAIL (0) | M3 Cap `floor(0.2 * n_i)` | Axis Score | Weighted Contribution |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| A1 | Session Boot, Ruleset & Chargen | 10 | 5 | 5 | 0 | 0 | 0 | 1 | 1.0000 | 10.0000 |
| A2 | Exploration, World Time & Travel | 8 | 5 | 4 | 1 | 0 | 0 | 1 | 0.9000 | 7.2000 |
| A3 | Social, Entities, Reveals & Guard | 10 | 6 | 5 | 1 | 0 | 0 | 1 | 0.9167 | 9.1667 |
| A4 | Combat Core | 16 | 8 | 8 | 0 | 0 | 0 | 1 | 1.0000 | 16.0000 |
| A5 | Spellcasting, Reactions, Counterspell & Long Cast | 16 | 7 | 6 | 1 | 0 | 0 | 1 | 0.9286 | 14.8571 |
| A6 | Advancement & Level-Up | 8 | 4 | 3 | 0 | 1 | 0 | 0 | 0.8750 | 7.0000 |
| A7 | Continuity, Checkpoints & Integrity | 9 | 4 | 4 | 0 | 0 | 0 | 0 | 1.0000 | 9.0000 |
| A8 | Multi-Session Long Campaign | 6 | 4 | 3 | 0 | 1 | 0 | 0 | 0.8750 | 5.2500 |
| A9 | Content Check, Isolation & FULL Packs | 7 | 5 | 5 | 0 | 0 | 0 | 1 | 1.0000 | 7.0000 |
| A10 | Automation & Player Agency | 6 | 3 | 3 | 0 | 0 | 0 | 0 | 1.0000 | 6.0000 |
| A11 | Secrecy & Knowledge Filtering | 4 | 2 | 2 | 0 | 0 | 0 | 0 | 1.0000 | 4.0000 |
| **Total** | | **100** | **53** | **48** | **3** | **2** | **0** | All within cap | | **95.4738** (`40099/420`) |

## 2. X1–X6 Release Gates

| Gate | Requirement | Status | Evidence |
|---|---|---|---|
| X1 | `S >= 90.00`, `FAIL = 0`, M3 <= 20% per axis | **PASS** | `S = 95.4738`, `FAIL = 0`, all 11 axes satisfy `M3 <= floor(0.2 * n_i)` |
| X2 | Cross-platform verification (Windows local + Linux/macOS CI) | **PASS** | Windows x86_64 local 53-EU e2e PASS; GitHub Actions `ubuntu-latest`, `windows-latest`, `macos-15` CI gates (per owner policy, macOS CI suffices) |
| X3 | Integrity & continuity (fresh-process `start`, `checkpoint restore`, `check`) | **PASS** | `A7-01..A7-04` PASS |
| X4 | Secrecy & player agency (`guard`, `dm_only`, `player_choice`/`reaction` auto refusal) | **PASS** | `A3-05`, `A8-01..02`, `A10-02`, `A11-01..02` PASS |
| X5 | Published `v1.9.0` release assets & SHA-256 verification | **PASS** | [Release `v1.9.0`](https://github.com/ctrlshiftaltdel/TalkDND/releases/tag/v1.9.0) (workflow run `47595641871`: Linux/Windows/macOS all succeeded, 6 assets published); `talkdnd-letsplay-v1.9.0-windows-x86_64.zip` SHA-256 verified (`01db9db3a2a4c5c8823f652955823858171cf302a37e878b547dc1c2bff61f05`) |
| X6 | Published `v1.9.0` Windows zip 53-EU re-run (`--version == 1.9.0`) | **PASS** | Extracted published zip reports `talkdnd 1.9.0` / `combat-sim 1.9.0`; 53-EU re-run exited 0 (`total=53, fails=0, S=95.4738`) |

## 3. Per-EU Evidence (Local `v1.9.0` Release Binaries, Windows x86_64)

| EU | Axis | Rating | Observed Result |
|---|---|---|---|
| A1-01 | A1 | PASS | Empty `start` exit 1; `new --ruleset 5e-srd --scope 0` exit 0 |
| A1-02 | A1 | PASS | 2014 Fighter 1 `chargen` -> `validate` -> `sheet` -> `confirm` |
| A1-03 | A1 | PASS | 2024 Wizard 1 `chargen` + `prepare` hint + `spells sync` |
| A1-04 | A1 | PASS | `options` ok; missing-pack `5e-full` `start` exit 1; `library packs` ok |
| A1-05 | A1 | PASS | Legacy `--ruleset 2014` migrates to `5e-srd` schema 10 |
| A2-01 | A2 | PASS | `scene` + `known` |
| A2-02 | A2 | PASS | `time enable` / `set` / `advance` / `show` |
| A2-03 | A2 | PASS | `check yier perception --dc 12` seeded roll logged |
| A2-04 | A2 | PASS | `oracle yes-no` |
| A2-05 | A2 | M3 | `travel plan/commit` (2014 difficult terrain + 2024 mountain clamp + `--good-road` + v2 digest); weather/foraging DM M3 |
| A3-01 | A3 | PASS | Social `check yier persuasion --dc 15` logged |
| A3-02 | A3 | PASS | `entity add --attitude` + `relation add` (entity & `char:yier`) + `relation context` |
| A3-03 | A3 | PASS | `reveal add` + `known` |
| A3-04 | A3 | PASS | `knowledge search` + `knowledge cite` |
| A3-05 | A3 | PASS | `secret add` + `guard` clean (0) / hit (1) |
| A3-06 | A3 | M3 | 2024 `check --npc/--attitude` ok + 2014 refused (exit 1); group checks/downtime DM M3 |
| A4-01 | A4 | PASS | `combat-sim quick` / `init` / `status` |
| A4-02 | A4 | PASS | `move` + leaving reach triggers opportunity attack |
| A4-03 | A4 | PASS | `attack` hit/roll + second attack action budget refused (exit 1) |
| A4-04 | A4 | PASS | 2014 `grapple` contest |
| A4-05 | A4 | PASS | 2014 `shove --mode knock-down` contest |
| A4-06 | A4 | PASS | 2024 `grapple` CLI live save |
| A4-07 | A4 | PASS | 2024 `shove` CLI live save |
| A4-08 | A4 | PASS | `condition add` / `damage` / `death-save roll` (`rolls.log`) / `rest long` |
| A5-01 | A5 | PASS | `cast lila magic-missile` single target + `spell-slot-1` |
| A5-02 | A5 | PASS | `cast lila magic-missile` multi-target split |
| A5-03 | A5 | PASS | `reaction <id> take` + duplicate `take` refused (exit 1) |
| A5-04 | A5 | PASS | `ready --on attacked` + trigger |
| A5-05 | A5 | PASS | Cross-process `status` -> `reaction <id> take` -> repeat refused |
| A5-06 | A5 | M3 | Batch 1 structured spells (`burning-hands` `--confirm-manual`) + Counterspell active; narrative/summon/polymorph spells M3 |
| A5-07 | A5 | PASS | `time casting start` -> `enter` -> 5x `long-cast continue` -> `long-cast finish --confirm-manual` -> `leave` |
| A6-01 | A6 | PASS | `xp add 300` + `xp show` |
| A6-02 | A6 | PASS | `level-up yier` -> level 2 |
| A6-03 | A6 | PASS | New encounter loads leveled Yier `maxHP` |
| A6-04 | A6 | M3.5 | Windows `advancement submit` refuses cleanly; M3.5 audited hand-edit + `integrity accept` |
| A7-01 | A7 | PASS | `checkpoint` text + `list` |
| A7-02 | A7 | PASS | `checkpoint snapshot` + `snapshot diff` |
| A7-03 | A7 | PASS | `checkpoint restore --yes` + `check` OK |
| A7-04 | A7 | PASS | Fresh-process `start --no-pdf2md` + integrity OK |
| A8-01 | A8 | PASS | `memory add` / `list` player view hides `manual` entries |
| A8-02 | A8 | PASS | `time event add/list/done` + `--dm-only` isolation |
| A8-03 | A8 | M3.5 | `--scope 0` refuses `original add` (exit 1); `level-up --milestone` ok; chapter track M3.5 |
| A8-04 | A8 | PASS | Multi-session `char`/`start` state consistent at level 3 |
| A9-01 | A9 | PASS | 2014 SRD `content check` exit 0 |
| A9-02 | A9 | PASS | 2024 SRD `content check` exit 0 |
| A9-03 | A9 | PASS | `knowledge search fireball --scope srd` across editions |
| A9-04 | A9 | PASS | `5e-full` & `5.5e-full` unlocked `start` (0) + `content check` (0); missing-pack fail-closed (1) |
| A9-05 | A9 | PASS | Strict 2014/2024 edition isolation (`--good-road` & `difficult` refused cross-edition, exit 2) |
| A10-01 | A10 | PASS | `settings automation set/show` persistence |
| A10-02 | A10 | PASS | `player_choice` / `reaction` `auto` refused (exit 1) |
| A10-03 | A10 | PASS | `settings automation reset` + cross-process persistence |
| A11-01 | A11 | PASS | `guard` catches secret term (exit 1) |
| A11-02 | A11 | PASS | `dm_only` hidden across `memory` / `events` / `entity` / `relation` / `knowledge` |
