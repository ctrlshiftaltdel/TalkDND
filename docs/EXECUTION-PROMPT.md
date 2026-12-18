# TalkDND 执行 Agent 任务指令（Phase K：Post-v1.22 收尾、战术 AI 达标与稳态治理）

> 你正在为 TalkDND 仓库执行 **Phase K（`K0 → K1 → K2`：Post-v1.22 发版后卫生收尾、战术 AI 不对称对局达标与预防性模块治理）**。`v1.22.0`（PR `#586` / `main` `83ceda2` / tag `v1.22.0`）已合入并完成 Phase J0–J2。开始任何操作前，必先通读：[AGENTS.md](../AGENTS.md)、[docs/EXECUTION-PLAN.md](EXECUTION-PLAN.md)、[docs/PROJECT-CHARTER.md](PROJECT-CHARTER.md) 与 [docs/decisions/2026-12-18-phase-j2-tactical-ai-benchmark.md](decisions/2026-12-18-phase-j2-tactical-ai-benchmark.md)。

---

## 一、强约束与红线（全程不可违背）

1. **分支与合入纪律**：
   - 从最新 `main`（`v1.22.0` / `83ceda2`）新建干净特性分支工作（严禁直接向 `main` 裸推提交）。
   - **结构化法术批量波次已于 `v1.22.0` 正式结项**：严禁擅自新增批量法术波次；若无明确 Bug 修复需要，不得改动法术数据范围。
   - **Phase J3 保持冻结**：未经所有者显式拍板，不得解锁或改动 SQLite Phase F3、兼职 Schema-12 D 协议派生、`#264`、`#343` 或跨平台受保护成长提交。
2. **文件权限、规模与不变量**：
   - `tools/combat-sim/src` 下所有 `.rs` 文件默认只读：修改前按需 `chmod u+w <file>`，验证前**必须全部恢复 `chmod a-w`**（`find tools/combat-sim/src -type f -perm +0222 | wc -l` 必须为 `0`）。
   - `LetsPlay/AGENTS.md` 严守 **≤ 150 行**；所有生产 `tools/*/src/**/*.rs` 严守 **≤ 2,500 行**（拆分后的新文件建议 **≤ 1,200 行**）且**零生产 `.unwrap()`**（由 `no_prod_unwrap` 守卫验证）。
   - `2014`（`5e-*`）与 `2024`（`5.5e-*`）严格隔离；引擎源码禁止硬编码法术/怪物/职业名；`STATE_SCHEMA_VERSION` 保持 `1`；**默认战斗 AI 保持 `LegacyHeuristic`**；零新增第三方 crate；严禁污染 tracked `LetsPlay/Saves/`。
3. **测试诚实性与文档零幻觉门禁**：
   - 绝不通过弱化、跳过（`#[ignore]`）或删除断言使测试/benchmark 通过；严禁修改 `acceptance_53eu` 53 条或既有 `phase_d1_tactical_benchmark` 6 场景原评分口径。
   - 文档、`CHANGELOG.md` 与 `PROJECT-CHARTER.md` 中提及的每个法术 ID、Schema 字段、条件名、文件路径、测试计数与 PR 编号必须对照源码/YAML/实测输出/git 逐字核对，严禁凭记忆编写。

---

## 二、执行步骤（按顺序推进 `K0 → K1 → K2`）

### Step 1 — `K0`：`v1.22.0` 发版后卫生收尾

1. 校准 `v1.22.0` 文档尾项：
   - 将 `CHANGELOG.md` L52 与 `docs/decisions/2026-12-18-v1-22-0-53eu-acceptance.md` L59 的测试通过数笔误从 `2,048` 更正为 `2,050`，并在 `CHANGELOG.md` `v1.22.0` 小节补注 `PR #586` 及审后两项修复（`remove-curse`/`Dispel Magic` 伴生状态清理、AI 瞬移视线与阻挡区域校验）。
   - 更新根目录 `AGENTS.md` 顶部活跃执行方案说明，对齐到 `Post-v1.22 · Phase K0–K2`。
2. 核验 `v1.22.0` GitHub Release（三平台构建资产与 `release-notes v1.22.0` 输出），清理本地 gitignored 空目录 `temp/`（及任何残余临时目录/锁文件）。
3. 核对远端 2026-12-09 历史分支（`origin/docs/phase-f0-sqlite-rfc`、`origin/feat/phase-e1..e3`、`origin/feat/phase-f1..f3`、`origin/feat/phase-g1-group-checks-and-dmg-rules`），确认对应功能均已在 `#542`–`#549` 合入 `main` 后按仓库分支卫生规范予以清理。

### Step 2 — `K1`：战术 AI 不对称对局达标与真实法术基准

1. 针对 `docs/decisions/2026-12-18-phase-j2-tactical-ai-benchmark.md` 暴露的短板调优 `tools/combat-sim/src/ai/tactics/`：
   - 改善 `cover`（`legacy_vs_utility 9/16`）与 `ranged_kiting`（`6/16`）中近战突进面对掩护/拉扯对手时的接敌与 `Dash` / 斜角切入选择；
   - 收敛 `search` 在 `oa_avoidance`（`14/16` vs `utility` `16/16`）的 2 场损失；
   - 确保不引起其余基准场景或 `utility_vs_utility` / `search_vs_search` 退化，并在 `tools/combat-sim/tests/ai_tactics.rs` 补充针对性单测。
2. 在 `tools/combat-sim/tests/ai_tactics_bench.rs`（保留原 6 场景评分口径不动）增补基于真实 B5–B15 结构化法术原语的基准组（覆盖 `Misty Step`、`Silence`、`Globe of Invulnerability`、`TempHp` 与 `--sustain`）。
3. 运行 `--release` 基准并把最新对比数据写入 `docs/decisions/` 新报告，更新 `docs/PROJECT-CHARTER.md` Decision Log。**默认 AI 仍保持 `LegacyHeuristic`**，除非所有者审阅报告后另行拍板切换。

### Step 3 — `K2`：预防性大文件拆分与 Walkthrough v2 CLI 联动深化

1. 预防性拆分下一批逼近 2,000 行的生产 `.rs` 文件（保持零 `pub` API 变更、零生产 `.unwrap()`，拆分后单文件建议 ≤ 1,200 行）：
   - `tools/talkdnd/src/settings.rs`（2,014 行）
   - `tools/combat-sim/src/space/movement.rs`（1,976 行；记得先 `chmod u+w`，改完恢复 `chmod a-w`）
   - `tools/talkdnd/src/advancement_recovery.rs`（1,949 行）
2. 扩展 `tools/talkdnd/tests/walkthrough_v2_e2e.rs`（在隔离临时 Play Root 运行，绝不改动 `acceptance_53eu`），增加经真实 `combat-sim` CLI 子进程执行的跨法术/反应联动端到端用例：`daylight` 驱散 `darkness`、`flaming-sphere` + `zone move`、`bestow-curse --option 4` + `remove-curse`、`counterspell` 反应确认及遭遇续档。若过程中发现 CLI 报错或 `LetsPlay/docs/*.md` 文档摩擦，一并修顺。

---

## 三、全量验证清单（收工提交 PR 前必须全部实跑并确认通过）

```bash
chmod a-w tools/combat-sim/src/**/*.rs tools/combat-sim/src/*.rs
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
```

最后同步更新 [docs/EXECUTION-PLAN.md](EXECUTION-PLAN.md) 与 [docs/PROJECT-CHARTER.md](PROJECT-CHARTER.md)（严格零幻觉核对最新文件行数、测试总数与基准数据），确保全部 `.md` 离线相对链接 `broken=0` 后提交并建 PR 合入 `main`；若涉及发版 `v1.23.0`，按 `docs/versioning.md` 同步 `Cargo.toml`、`CHANGELOG.md`、`install-local` 与 53-EU 复跑。
