# TalkDND 最高优先级执行方案（Post-v1.22 · Phase K2.4 `v1.23.0` 发版与稳态收口）

> **最高优先级定位声明**：本文档是 TalkDND 仓库当前**最高优先级活跃执行方案**，承接已随 `v1.22.0`（PR `#586`，合并提交 `83ceda2`，tag `v1.22.0`）全部合入结项的 Phase J0–J2、已随 PR `#587`（合并提交 `16bd2bb`）合入 `main` 的 Phase K0–K2.2、刚于 `feat/default-ai-search` 完成待合入的 Phase K2.3，以及已归档的 [archive/POST-V1.12-EXECUTION-PLAN.md](archive/POST-V1.12-EXECUTION-PLAN.md)，服从 [AGENTS.md](../AGENTS.md) 与 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) 的既有硬约束。未获项目所有者另行指示前，推进顺序为 **J0–J2（✅ 已随 `v1.22.0` / PR `#586` 发布）→ K0–K2.2（✅ 已随 PR `#587` 合入 `main` `16bd2bb`）→ K2.3（✅ 默认战斗 AI 统一切换为 `Search` 已交付，待合并入 `main`）→ K2.4（🚧 当前活跃：`v1.23.0` 里程碑发版、本地二进制刷新、53-EU 复跑与稳态维护收口）→ J3（⏸ 继续冻结）**。
>
> - **当前基线**：`2026-12-18`，分支 `feat/default-ai-search`（基于 `main` `16bd2bb` / PR `#587`；最近正式 tag `v1.22.0` / `83ceda2`；远端旧分支已清理）。
> - **设计对齐**：产品方向与边界以 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) 与 [PLAN.md](PLAN.md) 为准。

---

## 一、实测现状与已收敛基线

### 1.1 2026-12-18 实测基线（`K2.3` 默认 AI 切换为 `Search` 验收后）

| 检查项 | 结果 | 实测详情 |
| --- | --- | --- |
| `cargo fmt --all --check` | PASS | 全工作区格式合规 |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS | 零警告 |
| `cargo test --workspace --no-fail-fast` | PASS | **2,061 passed / 0 failed / 11 ignored**（129 suites，含 `no_prod_unwrap`、`tests/ai.rs` 15/15、`tests/zones_ai.rs` 2/2 与 CLI 默认 `Search` 回归） |
| `talkdnd-dev check-leaks` & `check-letsplay` | PASS | 退出码 0；离线相对 Markdown 链接检查 `checked_md=135, broken=0` |
| `combat-sim --rules 2014\|2024 content check` | PASS | 双版均 **0 error(s)**（2014: **4 warning**；2024: **6 warning**） |
| `pdf2md` pytest（`LetsPlay/tools/pdf2md/tests`） | PASS | **101 passed** |
| `--release` 基准与 2,000 场吞吐 | PASS | `phase_d1`：`search_vs_legacy 62/96 (64.6%)`、`search_vs_search 61/96 (63.5%)` vs `legacy 60/96 (62.5%)`；`phase_k1`：`search_vs_search 40/80 (50.0%)`、`search_vs_legacy 39/80 (48.8%)` vs `legacy 37/80 (46.2%)`；`--runs 2000`（10 线程）：`search` `0.093s (21,542 runs/s)` / `utility` `0.025s (79,879 runs/s)` / `legacy` `0.014s (146,458 runs/s)` |
| `LetsPlay/bin/` & 53-EU 复跑 | 待随 `K2.4` 刷新 | 当前本地 `LetsPlay/bin/{talkdnd,combat-sim}` 仍为 Phase K 前构建的 `1.22.0`；最近 53-EU 实跑见 [2026-12-18-v1-22-0-53eu-acceptance.md](decisions/2026-12-18-v1-22-0-53eu-acceptance.md)（`total=53, fails=0, not_run=0, S=95.4738`），将于 `K2.3` 合入后随 `K2.4` 升版 `1.23.0` 刷新二进制并重跑 |
| `tools/combat-sim/src` 只读约定 & 文件规模 | PASS | 0 可写源码文件；[LetsPlay/AGENTS.md](../LetsPlay/AGENTS.md) 恰好 **150 行**；最大生产 `.rs` 文件 [loader.rs](../tools/combat-sim/src/content/loader.rs) **1,752 行** |
| 结构化法术覆盖度（已正式结项） | 已封板 | 2014：**145 / 319**；2024：**150 / 339**（外加 SRD pack `spell_catalog` 文本目录；不再排期批量法术波次） |

---

## 二、硬性约束与 PR 四件套完成门禁（Definition of Done）

所有后续开发必须严格遵守 [AGENTS.md](../AGENTS.md) 与 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) 的既有红线：

1. **Play Root 自包含**：`LetsPlay/` 独立可用，不引用外部路径；`LetsPlay/AGENTS.md` 严守 ≤ 150 行；严禁污染 tracked `LetsPlay/Saves/`。
2. **隐私与版权零泄露**：禁止将完整规则书 PDF/正文、冒险书、个人存档、`.local/`、`**/dm-secrets.md`、`**/dm-plan.md` 或 `full-*.pack.json` 提交到 Git、CI 日志或公开发布包。
3. **两版隔离与数据驱动**：`2014`（`5e-*`）与 `2024`（`5.5e-*`）严格隔离；引擎源码禁止硬编码具体法术、怪物、职业或战役名称；`STATE_SCHEMA_VERSION` 保持 `1`；**默认战斗 AI 经所有者 `2026-12-18` 批准由 `K2.3` 统一切换为 `Search`（保留 `--ai legacy` / `AiStrategy::LegacyHeuristic` 与 `--ai utility` / `AiStrategy::Utility` 显式选择及 `Search → Utility → LegacyHeuristic` 自动回退）**。
4. **工程安全与只读约定**：`tools/combat-sim/src` 编辑前 `chmod u+w`、验证后恢复 `chmod a-w`；未经所有者明确批准不新增第三方 crate；生产文件保持 ≤ 2,500 行、零生产 `.unwrap()`；绝不通过弱化、跳过或删除断言使检查通过。

### 功能 PR「四件套 + 文档零幻觉」完成门禁（强制）

1. **扣费前 fail-closed 断言**：所有新增动作/施法前置限制必须在 `spend_action`、`spend_cost` 与反应窗口触发之前拒绝，且集成测试必须显式断言报错后动作、攻击次数、法术位及状态均零改动。
2. **静态内容校验闭环**：任何新增 schema 字段必须同步补齐 `tools/combat-sim/src/content/check/` 静态校验及负向单测。
3. **AI DM 游玩文档同步与零幻觉核对**：任何影响玩家/DM 可见命令行参数或手动/自动结算边界的改动，必须同 PR 更新 `LetsPlay/docs/*.md`；**文档、Decision Log 与 `CHANGELOG.md` 中引用的每一个法术 ID、Schema 字段、条件名、文件路径、测试计数与 PR 编号必须对照源码/YAML/实测输出/git 逐字核对，严禁凭记忆编写**。
4. **活章程同步**：同 PR 更新 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) Decision Log（仅引用真实存在的 PR 编号与文件名）。

### 架构与发布纪律

- **严禁重开批量法术波次**：结构化法术批量波次（`B1`–`B15` + `J2.1`）已于 `v1.22.0` 正式结项；仅在实际跑团/Bug 修复确实暴露单一高频法术缺口时按需个案补充，否则探索、召唤、变形与大型幻术继续由 `spell_catalog` + DM `M3` 裁定。
- **`ConditionDef` 收敛原则**：禁止向 `ConditionDef` 顶层平铺单法术布尔/专用字段；复用既有 `ConditionMovement` / `ConditionDefense` / `ConditionTargeting`、`Modifier`、`ConditionFlag` 与 `Trigger`。
- **发布节奏原则**：按主题里程碑打包发布（同步更新文档、本地二进制并重跑 53-EU 验收），禁止直接向 `main` 裸推提交。

---

## 三、分阶段执行计划（Phase J0–J2 已归档基线 + Phase K0–K2 / J3）

### Phase J0–J2（✅ 已随 `v1.22.0` / PR `#586` 全部交付结项 · 2026-12-18）

- **Phase J0（✅）**：`Resilient Sphere` 扣费前 fail-closed 校序、`shillelagh` ASCII 词边界与魔法加值保留、`warding-bond` 统一非递归扣血与 3D 距离、`content check` 新增字段校验、清零 `progress.rs` 9 处生产 `.unwrap()`、Decision Log 同步。
- **Phase J1（✅）**：`LetsPlay/docs/` 刷新、退役 `2014/srd/srd-spells.yaml` 与清理 2024 怪物 OCR 注释（warning 降至 2014: 4 / 2024: 6）、新增 `no_prod_unwrap.rs` 与 `check-letsplay` `docs/*.md` 引用校验、合并 `structured_spells/` 与拆分 `spell_data/`。
- **Phase J2（✅）**：`J2.1` 最终法术收口（2014 145 / 2024 150）+ `cleanup_linked_companion_conditions` + 波次结项、`J2.2` 战术 AI 接入 B5–B15 原语及瞬移视线/阻挡校验、`J2.3` Walkthrough v2 E2E（含 Windows 复制适配 `b50d3ee`）、`J2.4` 四大生产文件拆分与 `ConditionDef` 正交收敛（`ConditionMovement`/`ConditionDefense`/`ConditionTargeting`）；最终以 `v1.22.0` 合入 `main`（`83ceda2`）并完成 Post-J2 53-EU 复跑（`S=95.4738`）。

---

### Phase K0（✅ 已交付 · PR `#587` / `16bd2bb` · `v1.22.0` 发版后卫生收尾 · 2026-12-18）

> **目标**：从 `main` 新建特性分支，把 `v1.22.0` 合入后遗留的轻微文档与远端历史分支尾项一次性清零并合入 `main`。

- **`K0.1` 校准 `v1.22.0` 文档尾项（✅）**
  - 已修正 [CHANGELOG.md](../CHANGELOG.md) L52 与 [2026-12-18-v1-22-0-53eu-acceptance.md](decisions/2026-12-18-v1-22-0-53eu-acceptance.md) L59 中测试通过数笔误（`2,048` → `2,050`），并在 `CHANGELOG.md` `v1.22.0` 小节补记合并后的 `PR #586` 与审后两项修复（`remove-curse`/`Dispel Magic` 伴生状态清理、AI 瞬移 `require_sight`/`BlocksMovement` 校验）。
  - 已将 [AGENTS.md](../AGENTS.md) 顶部执行方案摘要同步更新为 `Post-v1.22 · Phase K0–K2`。
- **`K0.2` 发布产物核验与分支/本地目录清理（✅）**
  - 已核验 `v1.22.0` GitHub Release（三平台资产、`.sha256` 与 `release-notes v1.22.0` 完整可用）。
  - 已移除本地 gitignored 空目录 `temp/`。
  - 已核对并删除远端 8 个已通过 PR `#542`–`#549` 合并入 `main` 的历史分支。

---

### Phase K1（✅ 已交付 · PR `#587` / `16bd2bb` · 战术 AI 不对称对局达标与真实法术基准 · 2026-12-18）

> **目标**：攻克 [2026-12-18-phase-j2-tactical-ai-benchmark.md](decisions/2026-12-18-phase-j2-tactical-ai-benchmark.md) 留存的不对称短板，并补齐基于真实 B5–B15 结构化法术原语的战术 AI 基准组。

- **`K1.1` 修复不对称对局（`cover` / `ranged_kiting`）与 `search` 借机损失（✅）**
  - 在 `tools/combat-sim/src/engine/actions.rs` 与 `tools/combat-sim/src/ai/tactics/{planner,execute,ai_impl}.rs` 新增扣费前 fail-closed `engine::dash_at`、移动+多重攻击组合规划与执行、预演校验与按最大近战 `reach` 门控的近战 Dash 追击（排除 `cannot_target_others`）、`toward_positions` 侧切、OA 安全风筝与空中高度保持；在 `tools/combat-sim/tests/ai_tactics.rs` 新增 7 项回归测试（含 `dash_at` fail-closed 零副作用、墙阻挡不误 Dash 与 10 ft reach 不误 Dash）并全部通过。
- **`K1.2` 增补真实法术原语战术基准组（✅）**
  - 保持既有 `phase_d1_tactical_benchmark` 的 6 场景评分口径完全不变；在 `tools/combat-sim/tests/ai_tactics_bench.rs` 新增基于真实 2014 内容层（含真实 `spell-slot-1`/`spell-slot-2` 与 `Spellcasting`）的 5 场景结构化法术基准组（`misty_step_escape`、`silence_avoidance`、`globe_barrier_bypass`、`temp_hp_non_stacking`、`sustained_reactivation`）及含逐场景规则行为断言的确定性冒烟测试 `all_five_structured_spell_scenarios_run_cleanly_and_deterministically`。
- **`K1.3` Release 复跑与默认 AI 再评估（✅ · 默认仍保持 `LegacyHeuristic`）**
  - 已在 `--release` 模式下复跑全部两组基准并写入 [2026-12-18-phase-k1-tactical-ai-benchmark.md](decisions/2026-12-18-phase-k1-tactical-ai-benchmark.md)（全部 `0 err / 0 to / 0 fb`，`p95 <= 1.35 ms`）：`phase_d1_tactical_benchmark` 中 `legacy_vs_utility` 由 `72/96 (75.0%)` 降至 `58/96 (60.4%)`（与 `utility_vs_legacy` 持平，`cover` `9/16 → 1/16`、`ranged_kiting` `6/16 → 2/16`），`search_vs_legacy` 达 `62/96 (64.6%)`（`oa_avoidance` `16/16`）；`phase_k1_structured_spell_benchmark` 中 `search_vs_legacy` 达 `39/80 (48.8%)`、`search_vs_search` 达 `38/80 (47.5%)`（均高于 `legacy_vs_legacy` `37/80 (46.2%)`），`utility_vs_utility`/`legacy_vs_utility` 均为 `37/80 (46.2%)`、`utility_vs_legacy` `36/80 (45.0%)`。默认 AI 仍保持 `LegacyHeuristic`。

---

### Phase K2（✅ K2.1–K2.2 已交付于 PR `#587` / `16bd2bb` · K2.3 已交付待合并 · K2.4 当前活跃 · 2026-12-18）

> **目标**：完成默认战斗 AI 向 `Search` 的统一切换与模块/E2E 治理后，打包 `v1.23.0` 并将代码库转入低债稳态维护期。

- **`K2.1` 预防性拆分下一批近 2,000 行生产文件（✅）**
  - 全部拆后单文件均 ≤ 698 行（零 `pub` API 变化、零生产 `.unwrap()`，工作区最大生产 `.rs` 文件降至 `tools/combat-sim/src/content/loader.rs` 1,752 行）：
    1. `tools/talkdnd/src/settings.rs`（2,014 → `123` + 6 个子模块 `221–619` 行）
    2. `tools/combat-sim/src/space/movement.rs`（1,976 → `698` + `stepping.rs` `695` + `planning.rs` `592`，已恢复 `chmod a-w`）
    3. `tools/talkdnd/src/advancement_recovery.rs`（1,949 → `565` + 4 个子模块 `177–601` 行）
- **`K2.2` 扩展双版 Walkthrough v2 CLI 联动回归（✅）**
  - 保持 `tools/talkdnd-dev/tests/acceptance.rs` 53 条评分口径零改动；在 `tools/talkdnd/tests/walkthrough_v2_e2e.rs` 新增双版真实 `combat-sim` CLI 子进程联动测试（`walkthrough_v2_cli_spell_reaction_linkage_2014`、`walkthrough_v2_cli_spell_reaction_linkage_2024`），覆盖 `darkness`→`daylight` 驱散、`flaming-sphere` 当回合禁移与次回合 `zone move` 撞击、`bestow-curse --option 4`→`remove-curse` 含 `bestow-curse-rider` 清理、`counterspell` 反应挂起与 `reaction <ID> pass|take` 确认及 `--state` 跨步续档。
- **`K2.3` 默认战斗 AI 统一切换为 `Search`（✅ 已交付于 `feat/default-ai-search` · 2026-12-18 所有者已批准）**
  1. **分支卫生与默认切换**：已清理远端旧追踪分支 `origin/feat/phase-k0-k2-tactical-ai-and-governance` 并切出 `feat/default-ai-search`；已完成 `tools/combat-sim/src/ai.rs`（`AiStrategy::default` / `Ai::prepare` → `Search`）与 `tools/combat-sim/src/cli.rs`（`AiStrategyArg::default` / `Command::Simulate.ai` → `Search`）统一切换，同步 `ai/plan.rs` 与 `ai/tactics/search.rs` 注释，保留 `--ai utility|legacy` 与 `Search → Utility → LegacyHeuristic` 自动回退。
  2. **规划器加固**：在 `tools/combat-sim/src/ai/tactics/planner.rs` 补齐基于相对增量的有害持续区域规避（`zone_threat_delta`）与按 `zone_threat_at` 稳定排序的接近落点筛选（`zones_ai.rs` `z49` 2/2 全过且推动 `phase_k1` `search_vs_search` 升至 `40/80 (50.0%)`）；在 `execute.rs` 为 `profile.opening` 补上 `!opening_used` 门控并在 `planner.rs` 把友方 `Buff` 的 `outcome.control` 纳入 `ally_risk_reduction` 及过滤零收益非防御动作（`tests/ai.rs` 15/15 全过）。
  3. **测试、文档与实测**：将显式旧基线对照（`ai_quality.rs`、`ai_tactics.rs`、`ai_search_perf.rs`）标明 `AiStrategy::LegacyHeuristic`，更新 `ai_search.rs` `default_ai_uses_bounded_search_with_shallow_defaults`，新增 `simulate_cli_defaults_to_search_without_ai_flag`，并同步 `LetsPlay/docs/combat.md`、`tools/combat-sim/docs/AI-TACTICS.md`、[PROJECT-CHARTER.md](PROJECT-CHARTER.md) 与本文档。
- **`K2.4` `v1.23.0` 里程碑发版与稳态维护收口（🚧 当前活跃 · 待 `K2.3` 合入 `main` 后立即执行）**
  1. **发布分支与版本同步**：从合入 `K2.3` 后的最新 `main` 新建发布分支（如 `release/v1.23.0-phase-k`），将根 [Cargo.toml](../Cargo.toml) `[workspace.package] version` 由 `1.22.0` 升至 `1.23.0`（更新 `Cargo.lock`）；在 [CHANGELOG.md](../CHANGELOG.md) 顶部撰写完整 `v1.23.0` 五段式小节（涵盖 PR `#587` Phase K0–K2.2 与 `K2.3` 默认 AI 切换为 `Search`）并用 `talkdnd-dev release-notes v1.23.0` 校验提取；同步更新 [AGENTS.md](../AGENTS.md)、[PLAN.md](PLAN.md)、[PROJECT-CHARTER.md](PROJECT-CHARTER.md)（新增 `v1.23.0` 发版 Decision Log）与本文档。
  2. **本地二进制刷新与隔离 53-EU 复跑**：全量校验通过后运行 `cargo run --package talkdnd-dev -- install-local` 刷新 `LetsPlay/bin/{talkdnd,combat-sim}` 至 `1.23.0`；在隔离临时 Clean Play Root（如 `/tmp/talkdnd-accept-v1.23.0`，用后立即清理，严禁触碰真实 `LetsPlay/Saves/`）重跑 `acceptance_53eu`（须确认 `total=53, fails=0, not_run=0, S >= 90.00`），并归档验收记录至 `docs/decisions/<当日日期>-v1-23-0-53eu-acceptance.md`。
  3. **PR 合入、打标发版与稳态转段**：发布分支经 CI 全绿合入 `main` 后删除发布分支，在 `main` 合并提交打 `v1.23.0` tag 并推送，核验 `.github/workflows/release.yml` 三平台资产、`.sha256` 与 Release Notes；此后仓库正式进入以真实跑团反馈驱动的低债稳态维护期。

---

### Phase J3（⏸ 保持冻结 / 须所有者显式拍板）

以下议题未经项目所有者单独决策，**不得在 K0–K2 中私自解锁或推进**：
- **SQLite Phase F3**：将 YAML 台账退位为迁移输入、`save.db` 升为写入真相（当前维持 YAML 权威 + `save.db` 派生索引）。
- **兼职 Schema-12 D 协议派生**：`advancement identity-preview --derive` / `submit` 对兼职角色保持 fail-closed。
- **跨平台成长提交（Windows / macOS）**、**`#264` checkpoint 锁竞争根因**、**`#343` macOS 游玩反馈队列 `worker.lock` 调查**：维持既有冻结边界，仅在具备对应平台完整实测取证后另立任务。

---

## 四、全量验证命令（每次提交 PR 与发版前必跑）

```bash
find tools/combat-sim/src -type f -perm +0222 | wc -l   # 必须为 0
wc -l LetsPlay/AGENTS.md                               # 必须 <= 150
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
cargo run --package talkdnd-dev -- check-leaks
cargo run --package talkdnd-dev -- check-letsplay
cargo run --package combat-sim -- --campaign tools/combat-sim/tests/fixtures/rulesets/real-2014.yaml content check
cargo run --package combat-sim -- --campaign tools/combat-sim/tests/fixtures/rulesets/real-2024.yaml content check
uv run --locked --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests
cargo test --release --package combat-sim --test ai_tactics_bench phase_d1_tactical_benchmark -- --ignored --nocapture
cargo test --release --package combat-sim --test ai_tactics_bench phase_k1_structured_spell_benchmark -- --ignored --nocapture --test-threads=1
cargo run --package talkdnd-dev -- release-notes v1.23.0   # 发版前校验 CHANGELOG 提取
```
