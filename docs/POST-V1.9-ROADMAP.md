# TalkDND v1.9.0 后续演进计划（仅面向 CLI）

> **文档定位**：本文档仅规划 **TalkDND CLI** 在 `v1.9.0` 达成 CLI Final 验收之后的后续演进与维护工作，不涉及其他项目。

## 1. 背景与当前基线（`v1.9.0`）

- **已发布基线**：[`v1.9.0`](https://github.com/ctrlshiftaltdel/TalkDND/releases/tag/v1.9.0)（`talkdnd 1.9.0` / `combat-sim 1.9.0`）。
- **验收成绩**：按照 `#435` 53-EU / 11 轴验收口径，本地 RC 与已发布 Windows 包均取得 **`S = 95.4738 >= 90.00`**、**`FAIL = 0`**（48 PASS + 3 M3 + 2 M3.5，全部 11 轴均满足 `M3 <= floor(0.2 * n_i)` 上限），X1–X6 门禁全闭环，详见 [2026-12-06-v1-9-0-cli-final-acceptance.md](decisions/2026-12-06-v1-9-0-cli-final-acceptance.md)。
- **当前已交付能力概览**：
  - 四规则集（`5e-srd` / `5.5e-srd` / `5e-full` / `5.5e-full`）与严格 2014/2024 隔离；
  - 建卡、探索、v2 精确世界时钟、旅行步速与地形、实体/态度/PC 关系、2024 Influence 检定辅助、知识检索与 `guard` 防剧透；
  - 核心战斗、空间网格/飞行/感官、Ready 与玩家反应窗口、两版 `Counterspell` 自动与交互结算、长施法交接、Batch 1 手写法术（2014 47 个 / 2024 50 个 L0–3 法术）；
  - 经验/里程碑升级、检查点/快照/差异/恢复、三层自动化开关与玩家选择/反应保护。

---

## 2. 硬性约束与冻结边界

所有后续开发必须严格遵守 [AGENTS.md](../AGENTS.md) 与 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) 的既有决定：

1. **Play Root 自包含**：`LetsPlay/` 必须可独立打包运行，已跟踪的游玩文本与启动器不得引用 `LetsPlay/` 之外的路径；`LetsPlay/AGENTS.md` 保持 150 行上限，操作细节下沉到 `LetsPlay/docs/`。
2. **隐私与版权零泄露**：绝不将完整规则书 PDF/文本、冒险书、个人存档、`.local/`、`**/dm-secrets.md` 或 `full-*.pack.json` 提交到 Git、CI 日志或公开发布包中。
3. **技术栈与依赖边界**：项目程序与开发工具统一使用 Rust；唯一允许的 Python 例外是 `LetsPlay/tools/pdf2md/`（必须通过 `uv` 运行）。新增第三方 crate 依赖前必须获得所有者明确批准。
4. **数据驱动与两版隔离**：`tools/combat-sim/src/` 与 `tools/talkdnd/src/` 不硬编码具体法术、怪物、职业或战役名称；2014（`5e-*`）与 2024（`5.5e-*`）规则、费用与状态效果严格隔离。
5. **只读文件与测试完整性**：`tools/combat-sim/src` 文件可能带有只读属性，编辑前解除、验证后恢复；绝不通过弱化、跳过或删除断言让检查通过。
6. **冻结边界**：
   - Windows / macOS 的受保护 `advancement submit` 继续保持冻结（采用角色卡维护 + `integrity accept --reason` 留痕的 M3.5 审计流程），不将 Linux ext4 证据外推到其他平台。
   - 不对存档 schema 做无迁移的破坏性修改；若涉及主存档 schema 变更，必须提供 `talkdnd` 自动迁移并按 [versioning.md](versioning.md) 同步升次/主版本。

---

## 3. 分阶段工作计划（Phase A – Phase F）

### Phase A — 文档收尾与实战体验打磨（`v1.9.1`，已完成）

- **目标**：同步历史文档与真实状态，并通过一轮完整跑团走查消除 AI DM 实战中的交互摩擦。
- **具体工作**：
  1. ~~更新 [PLAN.md](PLAN.md) 中已过时的 `CLI 最终版`“提案/待验收”描述，回链 `v1.9.0` 验收报告与正式 Release。~~（**已完成**）
  2. ~~在 GitHub Epic `#183` 补充 `v1.9.0` 达成记录，明确后续 Phase B–F 与原路线图的映射关系并结项。~~（**已完成**）
  3. ~~使用已发布的 `v1.9.0` 独立包在隔离目录中按真实 DM 视角走查两版（2014 & 2024）完整短流程（开局 → 建卡 → 探索/旅行 → 交涉 → 多轮战斗/反应/反制/长施法 → 检查点恢复），收集 CLI 错误提示不明确、输出冗余或常见误操作的体验问题。~~（**已完成**：两版各一轮，共 57 条发现，逐条在已发布包上复现并落码定性；见 [2026-12-06-v1-9-1-dm-walkthrough-patch.md](decisions/2026-12-06-v1-9-1-dm-walkthrough-patch.md)）
  4. ~~若发现影响体验的小 defect 或文案问题，修复并发布补丁版本 `v1.9.1`。~~（**已完成**：范围法术只命中施法者、`combat-sim` / `talkdnd` 体验缺陷与两处数据更正随 `v1.9.1` 发布；53-EU 验收复跑工具入库，见 `AGENTS.md`）

### Phase B — 法术结算第二批、`Dispel Magic` 与持续区域（`v1.10.0`，已完成）

- **目标**：显著降低中高环常见战斗的手动裁定频率，补齐 `dispel-magic` 与持续地形法术。
- **具体工作**：
  1. ~~**Batch 2 手写法术扩充**：在 `LetsPlay/Rules/combat/{2014,2024}/spells.yaml` 中补齐高频 **L3–L5 战斗/控制/治疗/防护法术**，严格区分 2014 与 2024 文本差异，并清理 `2014/srd/srd-spells.yaml` 中被手写层覆盖的旧条目。~~（**已完成**：B3a–B3d 合并 #521/#523/#524/#525/#526，手写法术扩充至 **2014 共 77 个、2024 共 78 个**，双版 `content check` 均为 0 error）
  2. ~~**结构化 `dispel-magic`**：按规则结算自动驱散与高环施法属性检定（`DC = 10 + 目标法术环位`），同步清理魔法状态与关联专注效果。~~（**已完成**：B1-1..B1-4 合并 #494/#498/#499/#500）
  3. ~~**持续区域（Persistent AoE / Hazard Zones）基础机制**：支持持续区域附着、进入/移动/回合起止触发、墙体几何与单侧触发及 `BlocksMovement` 寻路阻挡（覆盖 `spirit-guardians`、`moonbeam`、`web`、`spike-growth`、`wall-of-fire`、`cloudkill`、`wall-of-force`、`wall-of-stone`、`antilife-shell` 等），保持 `STATE_SCHEMA_VERSION = 1` 向后兼容。~~（**已完成**：B2a/B2b & B3c/B3d 合并 #501–#520/#525/#526）
  4. ~~**边界保持与文档校验**：复杂叙事/召唤/变形/大型幻术/传送/复活保持 M3，同步更新 [SPELLCASTING.md](SPELLCASTING.md) 与 [LetsPlay/docs/spellcasting.md](../LetsPlay/docs/spellcasting.md) 并发布 [`v1.10.0`](https://github.com/ctrlshiftaltdel/TalkDND/releases/tag/v1.10.0)（#527）。~~（**已完成**）

### Phase C — 怪物与遭遇进阶（`v1.11.0`，已完成）

> 详细架构与子阶段拆分见 [MONSTER-BOSS-DESIGN.md](MONSTER-BOSS-DESIGN.md)（C0–C4，合并 #528–#532）。

- **目标**：支持中高层 Boss 战核心机制与标准化的遭遇难度评估。
- **具体工作**：
  1. ~~**传奇抗性（Legendary Resistance）**：数据化次数池，生物豁免失败时支持自动/策略消耗次数改为成功，并在战斗日志明确记录剩余次数。~~（**已完成**：#529）
  2. ~~**传奇动作（Legendary Actions）与巢穴动作（Lair Actions）**：支持回合外传奇动作点池（于自身回合开始重置）及先攻 20 巢穴动作触发，同时保持与玩家反应窗口兼容。~~（**已完成**：#530）
  3. ~~**怪物施法与高 CR SRD 怪物补全**：数据化常见施法怪物与高 CR 关键特质（抗性/免疫/再生/多连击等）。~~（**已完成**：#531，`cr`/`xp` 元数据 + 双版 SRD 全量回填 + 6 种双版高 CR/施法 SRD 怪物）
  4. ~~**遭遇预算/难度评估只读 CLI**：新增遭遇评估入口，严格隔离 2014（DMG XP 乘数表）与 2024（2024 DMG 预算表、无数量乘数）。~~（**已完成**：#532，`combat-sim budget`）
  5. ~~**文档更新**：同步更新 [LetsPlay/docs/combat.md](../LetsPlay/docs/combat.md)。~~（**已完成**：#532）

### Phase D — 战术 AI 基准评测与默认化决策（`v1.12.0`）

- **目标**：量化评估现有 `tools/combat-sim/src/ai/tactics/`（Utility / Search）与 `legacy` AI 的表现，决定是否切换默认 AI。
- **具体工作**：
  1. 建立可复现的战术基准套件（覆盖掩护利用、高低差与飞行、远程拉扯、施法者保护、借机攻击规避与集火收割）。
  2. 对比 `legacy` 与 `tactics` 在胜率、目标达成率、单回合延迟与种子确定性上的表现。
  3. 仅在证明质量与延迟均无回归时将 `tactics` 设为默认 AI（并保留显式 `--ai legacy` 回退开关）；若存在退化，先记录瓶颈并优化后再复评。

### Phase E — 探索、社交、消费品与经济轻量补齐（`v1.13.0`）

- **目标**：只补齐机械记账收益高、且不侵占 AI DM 叙事空间的功能，严格维持 2014/2024 隔离。
- **具体工作**：
  1. **补给与危险记账**：口粮/饮水/弹药消耗与 `near_limit` 警告、长休进食饮水与力竭恢复联动、常见环境危险检定辅助。
  2. **群体检定与小队被动值**：新增 `talkdnd check group`（按半数通过规则结算并记录完整骰式）与小队被动察觉/洞察/调查摘要。
  3. **魔法物品同调与消费品**：角色卡同调槽位上限（3 槽）校验，以及治疗药水、法术卷轴等常用消耗品的使用与扣减。
  4. **轻量 Downtime / 制造台账**：对接 `worldtime.rs`、金币/材料记账并纳入 `checkpoint` 恢复。

### Phase F — 低优先级与按需推进项

- **可选规则开关（DMG Optional Rules）**：以显式开关形式提供 Flanking、Massive Damage、Morale、Spell Points 等规则（默认全部关闭）。
- **多职业成长（Multiclassing）**：如需支持，必须先输出独立 RFC（先决条件、法术槽合并计算、特性叠加边界与迁移兼容），经所有者批准后再编码。
- **平台实机补充**：Linux ext4 受保护 `advancement submit/recover` 完整回归、macOS 实机手测（用到再测）；本地 DMG / MM FULL 内容包构建指引维护（不入仓库）。

---

## 4. 每阶段执行与验收标准（Definition of Done）

每个 Phase（或独立子任务）均须按以下流程交付：

1. **分支与小步 PR**：从最新 `main` 拉出功能分支；先写设计边界与契约测试，再实现代码与游玩文档，最后发 PR 经 GitHub CI 全绿后合并。
2. **全量本地验证**：
   ```powershell
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cargo run --package talkdnd-dev -- check-leaks
   cargo run --package talkdnd-dev -- check-letsplay
   uv run --locked --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests
   ```
   （若修改了 `LetsPlay/Rules/combat/`，须同时对 2014 与 2024 执行 `combat-sim content check`。）
3. **发布与防回退验证**：
   - 同步根 `Cargo.toml` 版本与 `CHANGELOG.md`（通过 `talkdnd-dev release-notes vX.Y.Z`），在 `docs/PROJECT-CHARTER.md` Decision Log 记录里程碑。
   - 打 `vX.Y.Z` tag 触发 `.github/workflows/release.yml`，确认三平台产物与 `.sha256` 发布齐全。
   - 下载已发布压缩包核对 SHA-256，验证 `--version`，并复跑 53-EU 验收基线确保 `S >= 90.00` 且 `FAIL = 0`（无功能回退）。
