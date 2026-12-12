# TalkDND v1.12.0 之后续执行方案（已归档 · Phase H0–H3 已全部交付）

> **归档说明**：本执行方案规划的 Phase H0–H3 已随 `v1.13.0`–`v1.14.0` 全部交付并结项；后续演进以 [PLAN.md](../PLAN.md) 与 [PROJECT-CHARTER.md](../PROJECT-CHARTER.md) 为准。
> **文档定位**：本文档承接并替代已结项归档的 [POST-V1.9-ROADMAP.md](POST-V1.9-ROADMAP.md)（Phase A–G），完整沉淀 `2026-12-09` 对 TalkDND `v1.12.0`（`0b16b10`）的全面项目审查、四维玩法体验评估结论，以及后续分阶段执行方案（Phase H0–H3）。产品边界与最高决策仍以 [PROJECT-CHARTER.md](../PROJECT-CHARTER.md) 与 [PLAN.md](../PLAN.md) 为准。

- **审查基线**：`v1.12.0`（commit `0b16b10`，四 workspace crate 版本均为 `1.12.0`）
- **审查日期**：`2026-12-09`
- **继承关系**：`v1.9.0` 已通过 `#435` 53-EU / 11 轴 CLI 最终版验收（`S = 95.4738 >= 90.00, FAIL = 0`）；`v1.9.1`–`v1.12.0` 已按原路线图交付 Phase A–G。当前工作重点从“补齐功能切片”转向**防泄露加固、主链路闭环、AI DM 可发现性、跨平台工程门禁与战斗/构筑深度打磨**。

---

## 一、v1.12.0 全面审查结论与实测基线

### 1.1 实测验证基线（2026-12-09，macOS aarch64）

| 检查命令 | 结果 | 实测详情与备注 |
| --- | --- | --- |
| `cargo fmt --all --check` | ✅ PASS | 全工作区格式合规 |
| `cargo run --package talkdnd-dev -- check-leaks` | ✅ PASS（⚠️ 存在盲区） | 退出码 0；但当前规则未拦截 `LetsPlay/Rules/packs/full-*.pack.json` 与 `.local/` |
| `cargo run --package talkdnd-dev -- check-letsplay` | ✅ PASS | Play Root 自包含检查通过 |
| `combat-sim --rules 2014\|2024 content check` | ✅ PASS | 双版均 **0 error**（2014: 257 warnings；2024: 24 warnings） |
| `uv run --locked --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests` | ✅ PASS | **101 passed**, 0 failed |
| `cargo clippy --workspace --all-targets -- -D warnings` | ❌ FAIL（macOS） | `tools/talkdnd/tests/advancement_submit.rs` 报 11 处 `unused_imports` / `dead_code`（仅限 Linux 测试使用的辅助代码未加 `#[cfg(target_os = "linux")]`，而 CI `lint` 仅在 `ubuntu-latest` 运行） |
| `cargo test --workspace --no-fail-fast` | ⚠️ 1,836 PASS / 34 FAIL / 10 IGNORED | 127 个测试套中 123 个全绿；34 个失败全部集中于 4 个 `advancement_*` 套件（`advancement_commit` 9、`advancement_publish` 12、`advancement_recovery` 12、`advancement_sidecar_migrate` 1），统一根因为本机 macOS `/var/folders/.../T` 临时目录自带 `com.apple.provenance` xattr，触发 `tools/talkdnd/src/advancement_backup_metadata/platform.rs` 严格拒写 |

### 1.2 八大设计目标域达成矩阵

| 设计目标域 | 达成度 | 核心证据 | 剩余差距 |
| --- | --- | --- | --- |
| **1. 独立 CLI 跑团体验与战役连续性** | ✅ 已达成 | 建卡、探索、旅行、社交、知识、防剧透、检查点/快照/恢复、日志对账全闭环；`v1.9.0` 53-EU 实测 `95.47%` | Phase E/G 新台账（`sandbox.yaml`、`clocks.yaml`、`supplies.yaml`）未全部接入 `checkpoint` 快照与 `integrity` |
| **2. 统一骰子、战斗、空间与 Boss 战** | ✅ 已达成 | OS 熵真随机、`rolls.log` 全算式留痕、3D 空间/挤压/飞行/感官、擒抱/推撞/Ready/反应窗口、传奇抗性/传奇与巢穴动作、双版 `budget`、6 种高 CR SRD Boss（334/341 SRD 自动回填 CR/XP） | `LegacyHeuristic` 在 3D 飞行与 2014 对角网格上 16/16 报错；`search` 权重待调优以取代 `legacy`（见 [Phase D1 基准报告](../decisions/2026-12-09-phase-d1-tactical-ai-benchmark.md)） |
| **3. 施法体系** | ✅ 达成阶段目标 | 两版 SRD 319/339 法术 `spell_catalog` 100% 覆盖；手写结构化法术达 **77（2014）/ 78（2024）个**，覆盖 `Counterspell`、`Dispel Magic`、持续区域/墙体与长施法交接 | 非主骰升环、召唤/变形/大型幻术、多职业施法按既定边界留给 DM；`content check` 暂未按版别静态校验 `zone.area.shape` |
| **4. 四规则集、本地书籍与隐私版权** | ⚠️ 核心达标但有高危缺口 | `5e/5.5e × srd/full` 严格隔离、缺失/错版 FULL 包 fail-closed、`pdf2md` 101 测试通过 | `.gitignore` 与 `check-leaks` 均未防护 `LetsPlay/Rules/packs/full-*.pack.json`；`LetsPlay/Rules/packs/README.md` 存在指向外部路径的相对引用 |
| **5. 原创沙盒、基调、时钟与偏离度 v2（Phase E）** | ✅ 基本达成 | `settings tone`、`sandbox.yaml`、`clocks.yaml`（已联动 `worldtime` 自动推进与 `start` 摘要）、`anchored/branching/detached` 三态偏离均已交付 | 未接入 `knowledge search`、`diff` 与 `checkpoint` 回滚 |
| **6. 嵌入式 SQLite + FTS5（Phase F）** | 🟡 部分达成 | `rusqlite`（bundled）单文件 `save.db`、FTS5、YAML 双向导入导出、WAL checkpoint 与 `db verify` 已落地 | 仍为**手动维护的旁路影子库**：`knowledge.rs` 与 `guard` 未切换读 FTS5，日常写命令仍只写 YAML，尚未达 [SQLite RFC](../decisions/2026-12-09-phase-f-sqlite-storage-rfc.md)“SQLite 做真相与索引”目标 |
| **7. 单职业受控成长（schema 11 + D 协议）** | 🟡 按冻结边界达成 | Linux ext4 具备完整入籍、三态校验、只读派生、绑定摘要、`submit`/`recover` 与 ACL/xattr 保真 | Windows/macOS 按决策冻结（走 M3.5 审计）；确认后设置子职仍无 CLI 命令；`#264` 锁竞争根因仍 `UNKNOWN` |
| **8. 工程质量、自包含与 AI DM 手册** | 🟡 总体良好但存在技术债 | `advancement-lock` 写者登记完整、`deny.toml` 许可洁净、除 `platform.rs` 外全仓禁止 `unsafe`、生产源码零 `todo!()` | 4 个核心源文件超 2,500 行、非 Linux Clippy 缺门禁、`LetsPlay/` 文档尚未索引 `v1.11`–`v1.12` 多项新命令 |

### 1.3 四大核心玩法体验评估总结

1. **用 AI DM 复现 D&D 游玩体验（核心闭环已高分达成）**
   - **已达成的核心护栏**：OS 熵真随机 + `rolls.log` 杜绝编骰；建卡强制分步询问；`automation` 硬禁止 `player_choice` / `reaction` 设为 `auto`；护盾术/借机攻击/Ready/`Counterspell` 生成跨进程 `reaction <id> take|pass` 交由玩家决定；跨会话摘要/检查点/结构化 diff/完整性对账保障长战役连贯性；`table-integrity.md` 与 `integrity.yaml` 拦截场外作弊与私改。
   - **结构性上限**：叙事纪律（不照念朗读框、按场景读书、发选项前跑 `guard`）依赖宿主 LLM 对 `LetsPlay/AGENTS.md` 的遵循，非硬状态机拦截；缺少“建卡确认后设置子职”CLI、非 Linux 成长提交冻结、无多职业支持。
2. **战斗系统覆盖度（覆盖常规 1–15 级约 85%–90% 战术需求）**
   - **扎实部分**：完整动作经济、Extra Attack 攻击槽预算、擒抱/推撞/徒手/双武器、Ready 预扣费与专注、3D 体积触及/视线/掩护/挤压/飞行/坠落/感官 `can_see`、77/78 个高频手写法术与持续区域/墙体、Boss 传奇抗性/传奇动作/巢穴动作、双版遭遇预算、一等 ToTM（`quick --mode totm` + `aoe`）。
   - **主要留白**：
     - 职业/子职战斗特性自动化极薄：两版 `features.yaml` 仅内置 6 个特性（偷袭、灵巧动作、第二阵风、防御战斗风格、生命门徒、激励），缺野蛮人狂暴、圣武士至圣斩、战士动作如潮、武僧气/疾风连击、术士超魔、游荡者直觉闪避等；
     - 召唤、变形、非主骰升环、骑乘/水下战斗、擒抱拖拽敌方同步位移仍靠 DM 裁定；
     - 默认 AI 仍是 `legacy`（3D 飞行与 2014 对角网格存在报错），且 `settings optional-rules` 与 `settings hardness` 尚未接入 `combat-sim` 引擎结算。
3. **探索与叙事（“不失逻辑性”高水准，“惊喜感”框架已成但入口断层）**
   - **逻辑性保障**：`known` 唯一事实源、`adventure section` 按场景分段读与超前阅读审计、`guard` 秘密词拦截、未识别生物外貌遮蔽、`canon.md` / `memory` / `settings style` / `settings tone`、精确世界时钟与双版旅行步速、实体态度与 PC 关系网。
   - **惊喜感框架与短板**：`narration.md` 即兴演绎 + `sandbox` 局部生长 + `world-time` 联动 `clock` + `oracle` + 偏离度 v2（`anchored → branching → detached`）已构成局势沙盒骨架；但 `LetsPlay/AGENTS.md` 尚未索引 `docs/sandbox.md` / `clock` / `check group|hazard` / `settings optional-rules` 等新能力，且 `sandbox.yaml` / `clocks.yaml` 尚未接入 `checkpoint` 回滚与 `knowledge search`。
4. **各自规则遵循度与自建规则合理性**
   - **2014 vs 2024 遵循度**：✅ 达标且隔离严谨。突袭、擒抱/推撞、力竭、仪式施法、遭遇预算、2024 8 种武器精通（`masteries.yaml` 中 6 种自动、2 种暂为 note）、同回合施法、旅行步速、2024 社交 `--attitude/--npc`、长休生命骰均已按版别数据化隔离。小瑕疵：`content check` 未按版别静态校验 `zone.area.shape`；`2024/features.yaml` 残留 2 条旧示例角色 TODO 警告。
   - **自建规则/房规/原创合理性**：🟡 结构合规与防通胀有强保障（`deviation` 每章预算 + 档位×等级双重稀有度封顶、`char item add` 来源校验、`content check` 静态 schema 校验、`house-rules.md` 与 `Rules/rulings*.md` 制度）；但无数值平衡校验、自然语言房规不自动生效、不检测新旧裁定语义冲突，仍需人工审查把关。

---

## 二、分阶段后续执行方案（Phase H0 – Phase H3）

### Phase H0（P0 · 立即执行：隐私与版权防泄露加固）

- **目标**：消除本地 FULL Pack 误提交风险，补齐 Play Root 路径守卫小瑕疵。
- **具体任务**：
  1. **`.gitignore` 补盲**：新增 `LetsPlay/Rules/packs/full-*.pack.json` 与 `**/full-*.pack.json`，防止本地构建的 PHB/DMG/MM pack 被 `git add -A` 误纳入暂存区。
  2. **`check-leaks` 硬拦截（`tools/talkdnd-dev/src/leaks.rs`）**：将 `full-*.pack.json`、`LetsPlay/Rules/packs/*`（除 `README.md` 与明确白名单的 SRD pack）、`.local/`（除 `README.md`）、`**/dm-plan.md`、`**/secret-terms.yaml` 与已知非 SRD 怪物文件路径纳入 `is_leak` 判定并补充单元测试。
  3. **Play Root 文档外链清理**：修正 `LetsPlay/Rules/packs/README.md` 第 5 行指向仓外 `../../docs/CONTENT-PACKS.md` 的相对路径，保持 `LetsPlay/` 完全自包含语义。

### Phase H1（P1 · 面向 `v1.12.1`：主链路闭环、跨平台门禁与 AI DM 可发现性）

- **目标**：修复 macOS Clippy 回归与测试/回滚断层，让 AI DM 在 `LetsPlay/` 内可直接发现并使用 `v1.11`–`v1.12` 全部新能力，并补齐 `v1.12.x` 53-EU 验收基线。
- **具体任务**：
  1. **跨平台 CI 与 Clippy 修复**：
     - 为 `tools/talkdnd/tests/advancement_submit.rs` 中仅限 Linux 使用的导入与辅助函数补齐 `#[cfg(target_os = "linux")]`（或等价条件编译），消除 macOS/Windows `cargo clippy --workspace --all-targets -- -D warnings` 的 11 处报错。
     - 扩展 `.github/workflows/ci.yml` 的 `lint` job，在 `macos-15` 与 `windows-latest` 上同步执行 `cargo clippy --workspace --all-targets -- -D warnings`。
     - 明确记录本机 macOS `/var/folders/.../T` 自带 `com.apple.provenance` xattr 导致 4 个 `advancement_*` 测试失败的前置边界（不削弱生产级元数据安全检查），并提供干净测试目录或平台门控方案。
  2. **完整性清单与检查点回滚补齐**：
     - 将 `supplies.yaml` 纳入 `tools/combat-sim/src/integrity.rs` 的 `snapshot()`，与 `sandbox.yaml`、`clocks.yaml` 对齐。
     - 评估并将 `sandbox.yaml`、`clocks.yaml`、`supplies.yaml`（以及连续性台账 `entities.yaml`/`relations.yaml`/`memory.yaml`/`world-time.yaml` 的可回滚部分）纳入 `tools/talkdnd/src/checkpoint.rs`（`COVERED_FILES`）与 `diff.rs`，消除 `checkpoint restore` 后新旧台账割裂。
  3. **AI DM 可发现性与游玩文档补齐**：
     - 在 `LetsPlay/docs/` 补齐 `settings optional-rules`、`check group`、`check hazard`、`supplies` / `downtime`、`db` 用法的独立说明或合并进对应专题文档（`combat.md` / `layout.md` / `world-time.md` 等）。
     - 在严格维持 `LetsPlay/AGENTS.md` ≤ 150 行上限的前提下，压缩整理文末「按需参考」索引表与关键命令入口，确保 AI DM 能直接发现 `docs/sandbox.md`、`clock`、`original branch|premise|detach`、`settings hardness|tone|optional-rules`、`check group|passive|hazard`、`supplies`/`downtime`、`db` 与 `combat-sim legendary|lair|budget|totm|aoe`。
  4. **更新本地 `LetsPlay/bin/` 并复跑 53-EU 基线**：
     - 更新本机 `LetsPlay/bin/` 至当前版本（修复可执行权限），在干净 Play Root 上复跑 `acceptance_53eu` 验证 `S >= 90.00` 且 `FAIL = 0`，在 `docs/decisions/` 留存 `v1.12.x` 防回退证据。

### Phase H2（P2 · 面向 `v1.13.0`：战斗深度、构筑闭环与 Phase D–G 引擎接线）

- **目标**：补足玩家实战高频痛点与“配置已存在但引擎尚未消费”的能力闭环。
- **具体任务**：
  1. **主流职业核心战斗特性扩充（SRD 数据驱动）**：
     - 在 `LetsPlay/Rules/combat/{2014,2024}/features.yaml` 分批补齐 SRD 高频战斗特性（如野蛮人狂暴、圣武士至圣斩、战士动作如潮、武僧气与疾风连击、术士基础超魔、游荡者直觉闪避等），并清理 `2024/features.yaml` 残留的 2 条示例角色 TODO 警告。
     - 推进 `LetsPlay/Rules/combat/2024/masteries.yaml` 中 `cleave` / `nick` 的机制化结算，降低手动提示比例。
     - 为 `combat-sim content check` 增加按版别 `SpatialProfile` 静态校验 `zone.area.shape`（提前拦截如 2014 误写 `emanation`）。
  2. **确认后设置子职 CLI**：
     - 实现 `talkdnd char <名字> set subclass <id>` 及 `level-up` 联动提示，消除 1 级开局升到 3 级选子职的手改摩擦。
  3. **战术 AI 调优与默认化再评估**：
     - 按 [Phase D1 基准报告](../decisions/2026-12-09-phase-d1-tactical-ai-benchmark.md) 调优 `Utility`/`Search` 评分权重（消除 `focus_fire` 与 `oa_avoidance` 对 `legacy` 的胜率差距），并修复 `LegacyHeuristic` 在 3D 飞行与 2014 对角网格上的 `out of reach` / 越界移动错误；通过质量门禁后再审议是否切换默认 AI。
  4. **Phase D–G 引擎与查询主链路接线（每项先过轻量设计评审）**：
     - 将 `talkdnd knowledge search` 与 `guard` 接入 `save.db` FTS5 索引，并在写路径自动增量刷新或按指纹惰性重建，使 `save.db` 从“旁路影子库”升级为真实查询底座；
     - 将 `sandbox.yaml` 与 `clocks.yaml` 纳入 `knowledge search` 检索来源；
     - 评估将 `settings.hardness`（`narrative` 自动默认 `--mode totm`）与 `settings.optional_rules`（`flanking`/`massive_damage`/`morale`/`spell_points`）真实接入 `combat-sim` 引擎结算。

### Phase H3（P2 长期 · 工程治理与按需议题）

- **目标**：保持 Rust 代码库长期可维护性，妥善承接既定冻结/按需议题。
- **具体任务**：
  1. **模块体积治理（延续 `#370`）**：逐步拆分超 2,500 行的核心单文件（`tools/talkdnd/src/lib.rs` 3,605 行、`tools/combat-sim/src/content/schema.rs` 3,280 行、`tools/talkdnd/src/savedb.rs` 2,978 行、`tools/advancement-lock/src/save_lock.rs` 2,702 行），持续收口生产路径 `unwrap()`。
  2. **既有按需/挂起议题**：多职业成长（须先立独立 RFC 并获所有者批准）、`#264` 锁竞争偶发失败根因调查、Windows/macOS 受保护成长提交（继续冻结直至具备完整跨平台 FS 实测证据）、本地 DMG/MM FULL 内容包构建指引维护。

---

## 三、硬约束与交付验收标准（Definition of Done）

所有后续 Phase 必须严格遵守 [AGENTS.md](../../AGENTS.md) 与 [PROJECT-CHARTER.md](../PROJECT-CHARTER.md)：

1. **Play Root 自包含**：`LetsPlay/` 独立可用，不引用外部路径；`LetsPlay/AGENTS.md` 严守 ≤ 150 行。
2. **隐私与版权零泄露**：禁止将完整规则书、冒险书、个人存档、`.local/`、`**/dm-secrets.md` 或 `full-*.pack.json` 提交到 Git、CI 日志或公开发布包。
3. **两版隔离与数据驱动**：`2014`（`5e-*`）与 `2024`（`5.5e-*`）严格隔离，引擎源码不硬编码具体法术、怪物、职业或战役名称。
4. **验证基线（每次合并与发版前全量执行）**：
   ```bash
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cargo run --package talkdnd-dev -- check-leaks
   cargo run --package talkdnd-dev -- check-letsplay
   uv run --locked --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests
   ```
   涉及 `LetsPlay/Rules/combat/` 变更时同步执行双版 `combat-sim content check`；发版时更新根 `Cargo.toml`、`CHANGELOG.md` 与 `PROJECT-CHARTER.md` Decision Log，并在发布包上复跑 `acceptance_53eu` 确保 `S >= 90.00` 且 `FAIL = 0`。
