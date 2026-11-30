# 决定记录归档索引

本目录保存 `docs/PROJECT-CHARTER.md` 的活 Decision Log 在 2026-11-18 及更早的历史记录，
以及原 Change history 表。归档只搬运，不改写原文；每条标题与正文保持一致。

- 活 Decision Log：`docs/PROJECT-CHARTER.md`，保留 2026-11-25 起仍生效或仍在推进的决定。
- 当前有效条款：章程的 Architecture decisions、Open decisions 与其他章节；本索引只负责历史追溯。
- 变更历史表：[CHANGE-HISTORY.md](CHANGE-HISTORY.md)。

## 旧锚点到新位置的映射

旧锚点指原 `docs/PROJECT-CHARTER.md` 中该标题生成的锚点。归档后标题不变，锚点随之位于下表的新文件。
外部书签若指向 `PROJECT-CHARTER.md#<锚点>`，按相同标题在本表找到新文件即可。

| 日期 | 原标题（原文） | 归档位置 |
| --- | --- | --- |
| 2026-11-18 | 2026-11-18 — Advancement transition gate and shared lock crate (TASK-0149) | [2026-11.md#2026-11-18--advancement-transition-gate-and-shared-lock-crate-task-0149](2026-11.md#2026-11-18--advancement-transition-gate-and-shared-lock-crate-task-0149) |
| 2026-11-16 | 2026-11-16 — Advancement cooperative lock v1: four owner decisions and the library (TASK-0143) | [2026-11.md#2026-11-16--advancement-cooperative-lock-v1-four-owner-decisions-and-the-library-task-0143](2026-11.md#2026-11-16--advancement-cooperative-lock-v1-four-owner-decisions-and-the-library-task-0143) |
| 2026-11-15 | 2026-11-15 — Advancement identity direction Q (TASK-0137, design only) | [2026-11.md#2026-11-15--advancement-identity-direction-q-task-0137-design-only](2026-11.md#2026-11-15--advancement-identity-direction-q-task-0137-design-only) |
| 2026-11-11 | 2026-11-11 — Advancement storage and recovery direction (TASK-0135, design only) | [2026-11.md#2026-11-11--advancement-storage-and-recovery-direction-task-0135-design-only](2026-11.md#2026-11-11--advancement-storage-and-recovery-direction-task-0135-design-only) |
| 2026-11-10 | 2026-11-10 — Single-class advancement direction (TASK-0130, design only) | [2026-11.md#2026-11-10--single-class-advancement-direction-task-0130-design-only](2026-11.md#2026-11-10--single-class-advancement-direction-task-0130-design-only) |
| 2026-11-10 | 2026-11-10 — Advancement migration, recovery and encounter boundaries (TASK-0130, design only) | [2026-11.md#2026-11-10--advancement-migration-recovery-and-encounter-boundaries-task-0130-design-only](2026-11.md#2026-11-10--advancement-migration-recovery-and-encounter-boundaries-task-0130-design-only) |
| 2026-11-01 | 2026-11-01 — v1.6.0 release (TASK-0128) | [2026-11.md#2026-11-01--v160-release-task-0128](2026-11.md#2026-11-01--v160-release-task-0128) |
| 2026-11-01 | 2026-11-01 — v1.6 T5 法术数据与施法文档落地（TASK-0127） | [2026-11.md#2026-11-01--v16-t5-法术数据与施法文档落地task-0127](2026-11.md#2026-11-01--v16-t5-法术数据与施法文档落地task-0127) |
| 2026-11-01 | 2026-11-01 — v1.6 T4 施法结算落地（TASK-0126） | [2026-11.md#2026-11-01--v16-t4-施法结算落地task-0126](2026-11.md#2026-11-01--v16-t4-施法结算落地task-0126) |
| 2026-10-31 | 2026-10-31 — v1.6 T3 列表 CLI 与角色卡 refs 落地（TASK-0124） | [2026-10.md#2026-10-31--v16-t3-列表-cli-与角色卡-refs-落地task-0124](2026-10.md#2026-10-31--v16-t3-列表-cli-与角色卡-refs-落地task-0124) |
| 2026-10-28 | 2026-10-28 — v1.6 施法核心的所有者决定 D-1..D-12（TASK-0121） | [2026-10.md#2026-10-28--v16-施法核心的所有者决定-d-1d-12task-0121](2026-10.md#2026-10-28--v16-施法核心的所有者决定-d-1d-12task-0121) |
| 2026-10-28 | 2026-10-28 — v1.6 T2 法术列表与存档 schema 10 落地（TASK-0123） | [2026-10.md#2026-10-28--v16-t2-法术列表与存档-schema-10-落地task-0123](2026-10.md#2026-10-28--v16-t2-法术列表与存档-schema-10-落地task-0123) |
| 2026-10-28 | 2026-10-28 — v1.5d senses and obscurement (TASK-0118) | [2026-10.md#2026-10-28--v15d-senses-and-obscurement-task-0118](2026-10.md#2026-10-28--v15d-senses-and-obscurement-task-0118) |
| 2026-10-28 | 2026-10-28 — v1.5c Ready action (TASK-0117) | [2026-10.md#2026-10-28--v15c-ready-action-task-0117](2026-10.md#2026-10-28--v15c-ready-action-task-0117) |
| 2026-10-28 | 2026-10-28 — v1.5b combat conditions (TASK-0116) | [2026-10.md#2026-10-28--v15b-combat-conditions-task-0116](2026-10.md#2026-10-28--v15b-combat-conditions-task-0116) |
| 2026-10-28 | 2026-10-28 — v1.5a core combat actions (TASK-0115) | [2026-10.md#2026-10-28--v15a-core-combat-actions-task-0115](2026-10.md#2026-10-28--v15a-core-combat-actions-task-0115) |
| 2026-10-28 | 2026-10-28 — v1.5.0 release (TASK-0119) | [2026-10.md#2026-10-28--v150-release-task-0119](2026-10.md#2026-10-28--v150-release-task-0119) |
| 2026-10-28 | 2026-10-28 — v1.4.0 release (TASK-0114) | [2026-10.md#2026-10-28--v140-release-task-0114](2026-10.md#2026-10-28--v140-release-task-0114) |
| 2026-10-28 | 2026-10-28 — Unified spatial rules in the engine and CLI (TASK-0090, P5) | [2026-10.md#2026-10-28--unified-spatial-rules-in-the-engine-and-cli-task-0090-p5](2026-10.md#2026-10-28--unified-spatial-rules-in-the-engine-and-cli-task-0090-p5) |
| 2026-10-28 | 2026-10-28 — Read-only agent knowledge API (TASK-0113, v1.4) | [2026-10.md#2026-10-28--read-only-agent-knowledge-api-task-0113-v14](2026-10.md#2026-10-28--read-only-agent-knowledge-api-task-0113-v14) |
| 2026-10-28 | 2026-10-28 — Per-save automation switches (TASK-0111, v1.3) | [2026-10.md#2026-10-28--per-save-automation-switches-task-0111-v13](2026-10.md#2026-10-28--per-save-automation-switches-task-0111-v13) |
| 2026-10-27 | 2026-10-27 — v1.3.0 release (TASK-0112) | [2026-10.md#2026-10-27--v130-release-task-0112](2026-10.md#2026-10-27--v130-release-task-0112) |
| 2026-10-27 | 2026-10-27 — v1.2.0 release (TASK-0110) | [2026-10.md#2026-10-27--v120-release-task-0110](2026-10.md#2026-10-27--v120-release-task-0110) |
| 2026-10-27 | 2026-10-27 — v1.1.0 content platform (TASK-0097) | [2026-10.md#2026-10-27--v110-content-platform-task-0097](2026-10.md#2026-10-27--v110-content-platform-task-0097) |
| 2026-10-27 | 2026-10-27 — Validator ignores local books and caches (TASK-0101) | [2026-10.md#2026-10-27--validator-ignores-local-books-and-caches-task-0101](2026-10.md#2026-10-27--validator-ignores-local-books-and-caches-task-0101) |
| 2026-10-27 | 2026-10-27 — Full-book pack builder and release packaging (TASK-0102) | [2026-10.md#2026-10-27--full-book-pack-builder-and-release-packaging-task-0102](2026-10.md#2026-10-27--full-book-pack-builder-and-release-packaging-task-0102) |
| 2026-10-27 | 2026-10-27 — Four player-visible rulesets (TASK-0107) | [2026-10.md#2026-10-27--four-player-visible-rulesets-task-0107](2026-10.md#2026-10-27--four-player-visible-rulesets-task-0107) |
| 2026-10-27 | 2026-10-27 — AgentOrch 1.6.3 update and HD-10 resolution (TASK-0109) | [2026-10.md#2026-10-27--agentorch-163-update-and-hd-10-resolution-task-0109](2026-10.md#2026-10-27--agentorch-163-update-and-hd-10-resolution-task-0109) |
| 2026-10-27 | 2026-10-27 — AgentOrch 1.6 upgrade with an official baseline (TASK-0100) | [2026-10.md#2026-10-27--agentorch-16-upgrade-with-an-official-baseline-task-0100](2026-10.md#2026-10-27--agentorch-16-upgrade-with-an-official-baseline-task-0100) |
| 2026-10-26 | 2026-10-26 — v1.0.3 quality patch (TASK-0083) | [2026-10.md#2026-10-26--v103-quality-patch-task-0083](2026-10.md#2026-10-26--v103-quality-patch-task-0083) |
| 2026-10-25 | 2026-10-25 — v1.0.2 quality patch (TASK-0076) | [2026-10.md#2026-10-25--v102-quality-patch-task-0076](2026-10.md#2026-10-25--v102-quality-patch-task-0076) |
| 2026-10-25 | 2026-10-25 — v1.0.1 quality patch (TASK-0073) | [2026-10.md#2026-10-25--v101-quality-patch-task-0073](2026-10.md#2026-10-25--v101-quality-patch-task-0073) |
| 2026-10-25 | 2026-10-25 — World time command surface and event visibility (TASK-0063) | [2026-10.md#2026-10-25--world-time-command-surface-and-event-visibility-task-0063](2026-10.md#2026-10-25--world-time-command-surface-and-event-visibility-task-0063) |
| 2026-10-25 | 2026-10-25 — TalkDND 1.0.0 (first stable release) | [2026-10.md#2026-10-25--talkdnd-100-first-stable-release](2026-10.md#2026-10-25--talkdnd-100-first-stable-release) |
| 2026-10-25 | 2026-10-25 — Restore rollback preserves runtime locks and refuses an unbackupable save (TASK-0078) | [2026-10.md#2026-10-25--restore-rollback-preserves-runtime-locks-and-refuses-an-unbackupable-save-task-0078](2026-10.md#2026-10-25--restore-rollback-preserves-runtime-locks-and-refuses-an-unbackupable-save-task-0078) |
| 2026-10-25 | 2026-10-25 — Restore and migration manifest writes join the integrity lock (TASK-0077) | [2026-10.md#2026-10-25--restore-and-migration-manifest-writes-join-the-integrity-lock-task-0077](2026-10.md#2026-10-25--restore-and-migration-manifest-writes-join-the-integrity-lock-task-0077) |
| 2026-10-25 | 2026-10-25 — Pre-release quality audit: contract §3.4 cross-reference warnings and restore failure reporting (TASK-0071) | [2026-10.md#2026-10-25--pre-release-quality-audit-contract-34-cross-reference-warnings-and-restore-failure-reporting-task-0071](2026-10.md#2026-10-25--pre-release-quality-audit-contract-34-cross-reference-warnings-and-restore-failure-reporting-task-0071) |
| 2026-10-25 | 2026-10-25 — Post-commit restore failures name the stage, checkpoint and backup (TASK-0079) | [2026-10.md#2026-10-25--post-commit-restore-failures-name-the-stage-checkpoint-and-backup-task-0079](2026-10.md#2026-10-25--post-commit-restore-failures-name-the-stage-checkpoint-and-backup-task-0079) |
| 2026-10-25 | 2026-10-25 — Integrity manifest writes are serialized per save (TASK-0075) | [2026-10.md#2026-10-25--integrity-manifest-writes-are-serialized-per-save-task-0075](2026-10.md#2026-10-25--integrity-manifest-writes-are-serialized-per-save-task-0075) |
| 2026-10-25 | 2026-10-25 — Improvisation oracle and the dm-plan template (TASK-0064) | [2026-10.md#2026-10-25--improvisation-oracle-and-the-dm-plan-template-task-0064](2026-10.md#2026-10-25--improvisation-oracle-and-the-dm-plan-template-task-0064) |
| 2026-10-25 | 2026-10-25 — A same-second restore does not reuse its backup directory (TASK-0081) | [2026-10.md#2026-10-25--a-same-second-restore-does-not-reuse-its-backup-directory-task-0081](2026-10.md#2026-10-25--a-same-second-restore-does-not-reuse-its-backup-directory-task-0081) |
| 2026-10-24 | 2026-10-24 — Tool proficiency checks (TASK-0068) | [2026-10.md#2026-10-24--tool-proficiency-checks-task-0068](2026-10.md#2026-10-24--tool-proficiency-checks-task-0068) |
| 2026-10-24 | 2026-10-24 — Secret marker scan, explicit import and start warning (TASK-0069) | [2026-10.md#2026-10-24--secret-marker-scan-explicit-import-and-start-warning-task-0069](2026-10.md#2026-10-24--secret-marker-scan-explicit-import-and-start-warning-task-0069) |
| 2026-10-24 | 2026-10-24 — Play-time page fixes and split-volume consolidation (v0.11.0) | [2026-10.md#2026-10-24--play-time-page-fixes-and-split-volume-consolidation-v0110](2026-10.md#2026-10-24--play-time-page-fixes-and-split-volume-consolidation-v0110) |
| 2026-10-24 | 2026-10-24 — Live combat state is authoritative and integrity-tracked (TASK-0066) | [2026-10.md#2026-10-24--live-combat-state-is-authoritative-and-integrity-tracked-task-0066](2026-10.md#2026-10-24--live-combat-state-is-authoritative-and-integrity-tracked-task-0066) |
| 2026-10-24 | 2026-10-24 — Campaign-continuity contract clarification (TASK-0056 review) | [2026-10.md#2026-10-24--campaign-continuity-contract-clarification-task-0056-review](2026-10.md#2026-10-24--campaign-continuity-contract-clarification-task-0056-review) |
| 2026-10-24 | 2026-10-24 — Campaign continuity program P00–P08 | [2026-10.md#2026-10-24--campaign-continuity-program-p00p08](2026-10.md#2026-10-24--campaign-continuity-program-p00p08) |
| 2026-10-24 | 2026-10-24 — Adding combatants mid-encounter (TASK-0067) | [2026-10.md#2026-10-24--adding-combatants-mid-encounter-task-0067](2026-10.md#2026-10-24--adding-combatants-mid-encounter-task-0067) |
| 2026-10-23 | 2026-10-23 — One folder per book, one paged Markdown edition (v0.10.0) | [2026-10.md#2026-10-23--one-folder-per-book-one-paged-markdown-edition-v0100](2026-10.md#2026-10-23--one-folder-per-book-one-paged-markdown-edition-v0100) |
| 2026-10-23 | 2026-10-23 — Information discipline, secret guard and dice display (v0.8.0) | [2026-10.md#2026-10-23--information-discipline-secret-guard-and-dice-display-v080](2026-10.md#2026-10-23--information-discipline-secret-guard-and-dice-display-v080) |
| 2026-10-23 | 2026-10-23 — Companions are party members (v0.9.0) | [2026-10.md#2026-10-23--companions-are-party-members-v090](2026-10.md#2026-10-23--companions-are-party-members-v090) |
| 2026-10-22 | 2026-10-22 — Per-save adventure deviation and original-content ledger | [2026-10.md#2026-10-22--per-save-adventure-deviation-and-original-content-ledger](2026-10.md#2026-10-22--per-save-adventure-deviation-and-original-content-ledger) |
| 2026-10-21 | 2026-10-21 — talkdnd play helper | [2026-10.md#2026-10-21--talkdnd-play-helper](2026-10.md#2026-10-21--talkdnd-play-helper) |
| 2026-10-21 | 2026-10-21 — pdf2md: background PDF → Markdown, PDF authoritative | [2026-10.md#2026-10-21--pdf2md-background-pdf--markdown-pdf-authoritative](2026-10.md#2026-10-21--pdf2md-background-pdf--markdown-pdf-authoritative) |
| 2026-10-21 | 2026-10-21 — pdf2md review soft gate and local snippets | [2026-10.md#2026-10-21--pdf2md-review-soft-gate-and-local-snippets](2026-10.md#2026-10-21--pdf2md-review-soft-gate-and-local-snippets) |
| 2026-10-21 | 2026-10-21 — pdf2md audit, page fixes and agent review | [2026-10.md#2026-10-21--pdf2md-audit-page-fixes-and-agent-review](2026-10.md#2026-10-21--pdf2md-audit-page-fixes-and-agent-review) |
| 2026-10-21 | 2026-10-21 — chargen validation: start level, subclass, armor, spells, species traits | [2026-10.md#2026-10-21--chargen-validation-start-level-subclass-armor-spells-species-traits](2026-10.md#2026-10-21--chargen-validation-start-level-subclass-armor-spells-species-traits) |
| 2026-10-21 | 2026-10-21 — Short DM guide with player commands | [2026-10.md#2026-10-21--short-dm-guide-with-player-commands](2026-10.md#2026-10-21--short-dm-guide-with-player-commands) |
| 2026-10-21 | 2026-10-21 — All Python through uv | [2026-10.md#2026-10-21--all-python-through-uv](2026-10.md#2026-10-21--all-python-through-uv) |
| 2026-10-21 | 2026-10-21 — AgentOrch is part of the project; uv everywhere | [2026-10.md#2026-10-21--agentorch-is-part-of-the-project-uv-everywhere](2026-10.md#2026-10-21--agentorch-is-part-of-the-project-uv-everywhere) |
| 2026-10-21 | 2026-10-21 — 2014 combat monsters and party spells | [2026-10.md#2026-10-21--2014-combat-monsters-and-party-spells](2026-10.md#2026-10-21--2014-combat-monsters-and-party-spells) |
| 2026-10-20 | 2026-10-20 — Rust-only, with named exceptions | [2026-10.md#2026-10-20--rust-only-with-named-exceptions](2026-10.md#2026-10-20--rust-only-with-named-exceptions) |
| 2026-10-20 | 2026-10-20 — Release targets | [2026-10.md#2026-10-20--release-targets](2026-10.md#2026-10-20--release-targets) |
| 2026-10-20 | 2026-10-20 — Release bundles the play folder | [2026-10.md#2026-10-20--release-bundles-the-play-folder](2026-10.md#2026-10-20--release-bundles-the-play-folder) |
| 2026-10-20 | 2026-10-20 — Play directory is self-contained | [2026-10.md#2026-10-20--play-directory-is-self-contained](2026-10.md#2026-10-20--play-directory-is-self-contained) |
| 2026-10-20 | 2026-10-20 — One dice path for play | [2026-10.md#2026-10-20--one-dice-path-for-play](2026-10.md#2026-10-20--one-dice-path-for-play) |
| 2026-10-20 | 2026-10-20 — Living charter | [2026-10.md#2026-10-20--living-charter](2026-10.md#2026-10-20--living-charter) |
| 2026-10-20 | 2026-10-20 — LetsPlay layout | [2026-10.md#2026-10-20--letsplay-layout](2026-10.md#2026-10-20--letsplay-layout) |
| 2026-10-20 | 2026-10-20 — GitHub edition | [2026-10.md#2026-10-20--github-edition](2026-10.md#2026-10-20--github-edition) |
| 2026-10-20 | 2026-10-20 — Book is canon, presentation is improvised | [2026-10.md#2026-10-20--book-is-canon-presentation-is-improvised](2026-10.md#2026-10-20--book-is-canon-presentation-is-improvised) |
