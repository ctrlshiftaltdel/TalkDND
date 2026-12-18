# TalkDND 最高优先级执行方案（Post-v1.22 · Phase J2 Complete）

> **最高优先级定位声明**：本文档是 TalkDND 仓库当前**最高优先级活跃执行方案**，承接已结项归档的 [archive/POST-V1.12-EXECUTION-PLAN.md](archive/POST-V1.12-EXECUTION-PLAN.md)，服从 [AGENTS.md](../AGENTS.md) 与 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) 的既有硬约束。未获项目所有者另行指示前，所有后续开发、修复、文档治理与发布工作按 **J0（✅）→ J1（✅）→ J2（✅）→ J3（⏸ 冻结）** 推进。
>
> - **当前基线**：`2026-12-18`，分支 `feat/wave-b15-curses-battlefield-spells`（含 `v1.22.0` + Wave B15 + Phase J0 + Phase J1 + Phase J2 全量验收通过，`v1.22.0` 统一发版收口就绪）。
> - **设计对齐**：产品方向与边界以 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) 与 [PLAN.md](PLAN.md) 为准。

---

## 一、实测现状与已收敛基线

### 1.1 2026-12-18 实测基线（Phase J0 / J1 / J2 全部验收通过后）

| 检查项 | 结果 | 实测详情 |
| --- | --- | --- |
| `cargo fmt --all --check` | PASS | 全工作区格式合规 |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS | 零警告 |
| `cargo test --workspace --no-fail-fast` | PASS | **2,050 passed / 0 failed / 10 ignored**（129 suites） |
| `no_prod_unwrap` 守卫（`talkdnd-dev`） | PASS | 全仓生产 `tools/*/src/**/*.rs` 零 `.unwrap()` |
| `talkdnd-dev check-leaks` & `check-letsplay` | PASS | 退出码 0（已覆盖 `LetsPlay/**/*.md` 内反引号 `docs/*.md` 引用校验） |
| `combat-sim --rules 2014\|2024 content check` | PASS | 双版均 **0 error(s)**（2014: **4 warning**；2024: **6 warning**） |
| `pdf2md` pytest（`LetsPlay/tools/pdf2md/tests`） | PASS | **101 passed** |
| `LetsPlay/bin/` 本地二进制 & 53-EU 基线 | PASS | `talkdnd 1.22.0` / `combat-sim 1.22.0`；[53-EU 验收报告](decisions/2026-12-18-v1-22-0-53eu-acceptance.md) `total=53, fails=0, not_run=0, S=95.4738` |
| `tools/combat-sim/src` 只读约定 & 文件规模 | PASS | 0 可写源码文件；`LetsPlay/AGENTS.md` 恰好 **150 行**；最大生产 `.rs` 文件 `tools/talkdnd/src/settings.rs` **2,014 行** |
| 结构化法术覆盖度（含 J2.1 收口） | 已封板 | 2014：**145 / 319**；2024：**150 / 339**（外加 SRD pack `spell_catalog` 文本目录；结构化法术批量波次正式结项） |

### 1.2 Phase J0–J2 已验收解决项与后续待办

1. **已于 J0 / J1 解决**：Wave B15 `Resilient Sphere` 扣费前 fail-closed 校序、`shillelagh` 精确武器匹配与魔法加值保留、Wave B14 `warding-bond` 统一扣血路径与 3D 60 尺断链、`content check` 新增字段校验、全仓零生产 `.unwrap()` 回归门禁、`spellcasting.md` / `combat-senses.md` / `combat.md` 同步、`2014/srd/srd-spells.yaml` 退役、2024 怪物 OCR 注释净化、`structured_spells/` 与 `spell_data/` 合并提速、以及 `v1.22.0` 发版与 53-EU `S=95.4738` 复跑。
2. **已于 J2 解决**：
   - `J2.1` 完成最后一批高频纯战斗法术收口（2014 145 / 2024 150），在 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) 正式宣告结构化法术批量波次结项；
   - `J2.2` 在战术 AI 中接入 B5–B15 新原语并调优 `cover` / `ranged_kiting`，重跑 `phase_d1_tactical_benchmark` 并留存决策报告 [2026-12-18-phase-j2-tactical-ai-benchmark.md](decisions/2026-12-18-phase-j2-tactical-ai-benchmark.md)（默认 AI 仍保持 `LegacyHeuristic`）；
   - `J2.3` 在隔离 Play Root 完成双版 AI DM 实战走查（Walkthrough v2），并落地永久端到端回归测试 `tools/talkdnd/tests/walkthrough_v2_e2e.rs`（`acceptance_53eu` 原口径不变）；
   - `J2.4` 将 4 个超过 2,000 行的生产文件拆分为清晰子模块，并以 YAML 100% 向后兼容方式将 `ConditionDef` 顶层专用字段收敛为正交能力子结构（`ConditionMovement`、`ConditionDefense`、`ConditionTargeting`）。
3. **后续待办（下一步执行，见 [EXECUTION-PROMPT.md](EXECUTION-PROMPT.md)）**：将 Wave B15 + Phase J0 + Phase J1 + Phase J2 作为完整 `v1.22.0` 里程碑定稿（同步 `CHANGELOG.md`、`PLAN.md`、`PROJECT-CHARTER.md`），运行 `install-local` 刷新 `LetsPlay/bin/` 并在隔离 Play Root 重跑 Post-J2 53-EU 验收，整理提交、合入 `main`、打 `v1.22.0` tag 并清理远端已合并陈旧分支；Phase J3 议题维持冻结。

---

## 二、硬性约束与 PR 四件套完成门禁（Definition of Done）

所有后续开发必须严格遵守 [AGENTS.md](../AGENTS.md) 与 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) 的既有红线：

1. **Play Root 自包含**：`LetsPlay/` 独立可用，不引用外部路径；`LetsPlay/AGENTS.md` 严守 ≤ 150 行。
2. **隐私与版权零泄露**：禁止将完整规则书 PDF/正文、冒险书、个人存档、`.local/`、`**/dm-secrets.md`、`**/dm-plan.md` 或 `full-*.pack.json` 提交到 Git、CI 日志或公开发布包。
3. **两版隔离与数据驱动**：`2014`（`5e-*`）与 `2024`（`5.5e-*`）严格隔离；引擎源码禁止硬编码具体法术、怪物、职业或战役名称；`STATE_SCHEMA_VERSION` 保持 `1`；默认战斗 AI 保持 `LegacyHeuristic`。
4. **工程安全与只读约定**：`tools/combat-sim/src` 编辑前 `chmod u+w`、验证后恢复 `chmod a-w`；未经所有者明确批准不新增第三方 crate；生产文件保持 ≤ 2,500 行、零生产 `.unwrap()`；绝不通过弱化、跳过或删除断言使检查通过。

### 新增：功能 PR「四件套」完成门禁（强制）

自本方案生效起，任何新增或修改引擎原语与规则数据的 PR 必须同时满足以下四项，否则不得合入 `main`：

1. **扣费前 fail-closed 断言**：所有新增动作/施法前置限制必须在 `spend_action`、`spend_cost` 与反应窗口触发之前拒绝，且集成测试必须显式断言报错后动作、攻击次数、法术位及状态均零改动。
2. **静态内容校验闭环**：任何新增 schema 字段必须同步补齐 `tools/combat-sim/src/content/check/` 静态校验及负向单测。
3. **AI DM 游玩文档同步与零幻觉核对**：任何影响玩家/DM 可见命令行参数或手动/自动结算边界的改动，必须同 PR 更新 `LetsPlay/docs/*.md`；**文档、Decision Log 与 `CHANGELOG.md` 中引用的每一个法术 ID、Schema 字段、条件名、文件路径与 PR 编号必须对照源码/YAML/git 逐字核对，严禁凭记忆编写**。
4. **活章程与数据卫生同步**：同 PR 更新 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) Decision Log（仅引用真实存在的 PR 编号与文件名）。

### 架构与发布纪律

- **`ConditionDef` 收敛原则**：停止继续往 `ConditionDef` 顶层平铺单法术布尔/专用字段；优先复用 `Modifier`、`ConditionFlag` 与 `Trigger`，确需扩展时按正交能力子结构分组。
- **发布节奏原则**：按主题里程碑打包发布（同步更新文档、本地二进制并重跑 53-EU 验收），不再每 1–2 个法术波次发布一次次版本。

---

## 三、分阶段执行计划（Phase J0 – Phase J3）

### Phase J0（✅ 已完成并通过验收 · 2026-12-18）

> **验收结论**：`J0.1`–`J0.6` 全部落地并经独立复核通过。

- **`J0.1`** `✅` 修复 Wave B15 `Resilient Sphere` 扣费前校验顺序（`ensure_can_target_other` 提前到 `spend_action` / `spend_cost` / `record_spell_turn` / reactions 之前，并覆盖 `attack.rs` 与 `actions.rs`）。
- **`J0.2`** `✅` 修复 Wave B15 `shillelagh` 武器词边界匹配（`matches_word_boundary`）、缺省熟练加值推导（`proficiency_bonus()`）及保留原有 `+1/+2` 魔法武器加值。
- **`J0.3`** `✅` 修复 Wave B14 `warding-bond` 统一扣血管线（`apply_damage_rolls_inner(..., allow_bond_share: false)` 防递归）与 3D `spatial_body_distance` 断链。
- **`J0.4`** `✅` 补齐 `content check` 静态校验与负向单测（`weapon_enchant`、`extra_radius_ft_per_level`、`no_concentration_at_slot`、`max_source_distance_ft`、`blocks_spells_up_to_level`、`fly_speed_ft`）。
- **`J0.5`** `✅` 清零 `tools/talkdnd/src/progress.rs` 9 处生产 `.unwrap()`。
- **`J0.6`** `✅` 同步 `docs/PROJECT-CHARTER.md` Wave B14 / B15 / J0 / J1 Decision Log（并在验收复核后校正了字段与文件路径表述）。

---

### Phase J1（✅ 已完成并通过验收 · 2026-12-18）

> **验收结论**：`J1.1`–`J1.4` 及 `J1.5` 发版构建/文档/53-EU 复跑已通过验收；`v1.22.0` 仍待合入 `main` 后打 tag，远端陈旧分支待合并时统一清理。

- **`J1.1`** `✅` 刷新 `LetsPlay/docs/{spellcasting,combat-senses,combat}.md`（并在验收复核后剔除了 `spellcasting.md` 中误列的 `Aid`/`Mage Armor`/`Guidance`/`Fog Cloud`/`Armor of Agathys`/`Hex` 等表述）。
- **`J1.2`** `✅` 退役 `LetsPlay/Rules/combat/2014/srd/srd-spells.yaml`（改由 `srd-5.1-spells.pack.json` `spell_catalog` 兜底）并清理 2024 怪物 OCR 注释；`content check` warning 降至 **2014: 4 / 2024: 7**。
- **`J1.3`** `✅` 新增全仓零生产 `.unwrap()` 回归测试 `tools/talkdnd-dev/tests/no_prod_unwrap.rs` 与 `check-letsplay` `docs/*.md` 引用校验。
- **`J1.4`** `✅` 整合 20 个 `structured_spells_b*.rs` 为 `tools/combat-sim/tests/structured_spells/` 并拆分 `tools/combat-sim/tests/spell_data/`，`cargo test --workspace` 从 5m11s 降至 **2m49s**（**2,028 passed / 0 failed**）。
- **`J1.5`** `✅` 版本升至 `1.22.0`，刷新 `LetsPlay/bin/` 至 `1.22.0`，干净 Root 上完成 53-EU 复跑（`total=53, fails=0, not_run=0, S=95.4738`，报告见 [2026-12-18-v1-22-0-53eu-acceptance.md](decisions/2026-12-18-v1-22-0-53eu-acceptance.md)）。

---

### Phase J2（✅ 已完成并通过验收 · 2026-12-18）

> **验收结论**：`J2.1`–`J2.4` 全部落地，并已完成审后加固修复（`remove-curse`/`Dispel Magic` 清除 `linked` 伴生状态、AI 瞬移校验视线 `Cover::Total` 与 `BlocksMovement` 区域、消除 `sorcerous-burst`/文档与根目录残留锁文件），全工作区门禁通过（`cargo test --workspace` **2,050 passed / 0 failed / 10 ignored**，`clippy -D warnings` 0 警告，`content check` 双版 0 错误，`pdf2md` 101 passed）；面向 `v1.22.0` 完整版打包收口就绪，Phase J3 红线全程未触碰。

- **`J2.1`** `✅` 完成最后一批高频纯战斗法术收口（双版 `fog-cloud`、`flaming-sphere`、`hideous-laughter`、`blink`、`remove-curse`、`daylight`、`true-strike` 与 2024 独有 `chromatic-orb`、`dissonant-whispers`、`sorcerous-burst`、`starry-wisp`，手写数 2014 **145** / 2024 **150**），在 `engine/conditions.rs` 与 `engine/dispel.rs` 新增 `cleanup_linked_companion_conditions` 确保 `remove-curse` / `dispel-magic` 同步清除施法者身上关联的 `bestow-curse-rider`（含回归单测 `j2_1_remove_curse_clears_bestow_curse_option4_rider`），同步 `LetsPlay/docs/spellcasting.md`、`structured_spells/j2_1.rs`、`spell_data/`，并在 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) 正式宣告结构化法术批量波次结项。
- **`J2.2`** `✅` 在战术 AI 中接入 `TempHp`、`Teleport`、`untargetable`、`cannot_target_others`、`blocks_verbal_spells`、`blocks_spells_up_to_level` 与 `--sustain`，完善 `choose_teleport_destination` 校验 `require_sight`（`Cover::Total`）、高台/墙体及 `BlocksMovement` 阻挡区域（`engine::teleport_blocked_cells`），修正 `toward_position` / `cover_position` / 远程拉扯与 `closing_gap` 门控；新增 8 项 B5–B15 AI 测试（`tools/combat-sim/tests/ai_tactics.rs` 25/25 通过），重跑 `phase_d1_tactical_benchmark`（`search_vs_legacy` 升至 **57/96 (59.4%)**，`legacy_vs_utility` 保持 **72/96 (75.0%)**，0 错误/超时/回退），决策报告见 [2026-12-18-phase-j2-tactical-ai-benchmark.md](decisions/2026-12-18-phase-j2-tactical-ai-benchmark.md)；默认 AI 保持 `LegacyHeuristic`。
- **`J2.3`** `✅` 在隔离 `/tmp` Play Root 走查 `5e-srd` (2014) 与 `5.5e-srd` (2024) 双版 AI DM 全流程（兼职、混合生命骰、可选规则、沙盒/时钟/补给/时间/旅行、`save.db`、checkpoint、integrity、`combat-sim` 战术 AI 与 Boss `aboleth`）并清理临时目录；新增永久隔离端到端回归测试 `tools/talkdnd/tests/walkthrough_v2_e2e.rs`（`walkthrough_v2_e2e_2014` / `walkthrough_v2_e2e_2024` 全部通过，`acceptance_53eu` 原口径不变）。
- **`J2.4`** `✅` 预防性拆分 4 个超 2,000 行生产文件为清晰子模块（`advancement-lock/src/{lib,registry,tests}.rs`、`talkdnd/src/migrate{,/meta,/tests}.rs`、`talkdnd/src/progress{,/level_up,/tests}.rs`、`combat-sim/src/state{,/combatant,/encounter,/placement}.rs`，零 `pub` API 回归，全仓最大生产文件降至 2,014 行）；在 `tools/combat-sim/src/content/schema/scene.rs` 将 `ConditionDef` 顶层单法术字段收敛为 `ConditionMovement`、`ConditionDefense`、`ConditionTargeting` 正交子结构（保留 `weapon_enchant`），通过 `ConditionDefWire` + `deny_unknown_fields` 保持既有平铺 YAML 与新分组 YAML 100% 兼容并拒绝混写与未知字段（新增 2 项 serde 兼容/冲突单测于 `tools/combat-sim/tests/content.rs`），`tools/combat-sim/src` 已恢复只读。

---

### Phase J3（P3 · 保持冻结 / 须所有者显式拍板）

以下议题未经项目所有者单独决策，**不得在 J0–J2 中私自解锁或推进**：
- **SQLite Phase F3**：将 YAML 台账退位为迁移输入、`save.db` 升为写入真相（当前维持 YAML 权威 + `save.db` 派生索引）。
- **兼职 Schema-12 D 协议派生**：`advancement identity-preview --derive` / `submit` 对兼职角色保持 fail-closed。
- **跨平台成长提交（Windows / macOS）**、**`#264` checkpoint 锁竞争根因**、**`#343` macOS 游玩反馈队列 `worker.lock` 调查**：维持既有冻结边界，仅在具备对应平台完整实测取证后另立任务。

---

## 四、全量验证命令（每阶段合并与发版前必跑）

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --package talkdnd-dev -- check-leaks
cargo run --package talkdnd-dev -- check-letsplay
cargo run --package combat-sim -- --campaign tools/combat-sim/tests/fixtures/rulesets/real-2014.yaml content check
cargo run --package combat-sim -- --campaign tools/combat-sim/tests/fixtures/rulesets/real-2024.yaml content check
uv run --locked --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests
```

发版 `v1.22.0` 后额外执行本地二进制刷新与 53-EU 复跑（需在仅含 `README.md` 的干净 `Saves/` 根目录运行）：

```bash
cargo run --package talkdnd-dev -- install-local
TALKDND_ACCEPT_ROOT=$PWD/LetsPlay \
  cargo test --package talkdnd-dev --test acceptance -- --ignored --nocapture
```
