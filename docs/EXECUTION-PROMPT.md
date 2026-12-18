# TalkDND 执行 Agent 任务指令（Phase K 审后修复、PR 合入与稳态收口）

> 你正在为 TalkDND 仓库当前特性分支 **`feat/phase-k0-k2-tactical-ai-and-governance`**（HEAD `77ccab2`）执行 **Phase K 审后缺陷修复、基准校准、全量验证与 PR 合入收口**。开始修改前，请通读：[AGENTS.md](../AGENTS.md)、[EXECUTION-PLAN.md](EXECUTION-PLAN.md)、[PROJECT-CHARTER.md](PROJECT-CHARTER.md) 与 [2026-12-18-phase-k1-tactical-ai-benchmark.md](decisions/2026-12-18-phase-k1-tactical-ai-benchmark.md)。

---

## 一、强约束与红线（全程不可违背）

1. **分支与稳态边界**：
   - 在当前分支 `feat/phase-k0-k2-tactical-ai-and-governance` 上继续提交修复后，通过 PR 合入 `main`（严禁直接向 `main` 裸推提交）。
   - **结构化法术批量波次已结项**：严禁修改任何法术/条件 YAML（`2014: 145` / `2024: 150` 保持不变）。
   - **默认 AI 保持 `LegacyHeuristic`**：未经所有者明确拍板，严禁切换默认 AI，也**不得擅自推进或打 `v1.23.0` 发版 tag**。
   - **Phase J3 严格冻结**：未经所有者显式拍板，严禁触碰 SQLite Phase F3、兼职 Schema-12 D 协议派生、`#264`、`#343` 或跨平台受保护成长提交。
2. **文件权限、规模与不变量**：
   - `tools/combat-sim/src` 下 `.rs` 文件默认只读：修改前按需 `chmod u+w <file>`，验证前**必须全部恢复 `chmod a-w`**（`find tools/combat-sim/src -type f -perm +0222 | wc -l` 必须为 `0`）。
   - `LetsPlay/AGENTS.md` 严守 **≤ 150 行**；所有生产 `tools/*/src/**/*.rs` 严守 **≤ 2,500 行**且**零生产 `.unwrap()`**；零新增第三方 crate；`STATE_SCHEMA_VERSION` 保持 `1`；严禁污染 tracked `LetsPlay/Saves/`。
3. **测试诚实性与 PR 四件套 + 文档零幻觉门禁**：
   - 绝不弱化、跳过或删除断言，也不得改动 `acceptance_53eu` 53 条与 `phase_d1_tactical_benchmark` 6 场景原评分口径。
   - 所有对外/对内能力（如 `engine::dash_at`）必须带扣费前 fail-closed 零副作用断言。
   - 文档与 Decision Log 中提及的每个法术 ID、资源键名、字段、行数、测试总数与基准结果必须对照源码/实测输出逐字核对，严禁凭记忆编写。

---

## 二、修复与验证步骤

### Step 1 — 修复 `K1.2` `phase_k1_structured_spell_benchmark` 法术位资源键名与施法属性（P0/P1）

1. 检查并修改 `tools/combat-sim/tests/ai_tactics_bench.rs`（L597、L607、L646、L647、L684、L694）：
   - 将所有错误的 `"slot-1"` / `"slot-2"` 全部更正为真实 2014 法术位资源键 **`"spell-slot-1"`** / **`"spell-slot-2"`**；
   - 为 5 个基准场景中的施法者补齐合理的 `spellcasting` 配置（例如 `AbilitySpellcasting`：`ability: int, dc: 14, attack: 6`），避免默认缺省属性导致法术命中与豁免失真。
2. 强化非 `#[ignore]` 冒烟测试 `all_five_structured_spell_scenarios_run_cleanly_and_deterministically`，**禁止基准空跑**：除确定性与零报错外，逐场景显式断言真实规则行为生效：
   - `misty_step_escape`：至少一种非 legacy 策略实际施放 `misty-step` 并消耗 `spell-slot-2`；
   - `silence_avoidance`：身处 `silence` 区域的施法者在有 V 成分法术时未因违规施放报错/浪费资源（改走弓箭或离开沉默区）；
   - `globe_barrier_bypass`：面对受 `globe-of-invulnerability` 保护的目标，未向屏障内白费被阻挡的 1–2 环法术；
   - `temp_hp_non_stacking`：已有 `temp_hp = 8` 时未重复消耗 `spell-slot-1` 施放 `false-life`（`1d4+4`）；
   - `sustained_reactivation`：`spell-slot-2` 为 `0` 且正在专注 `heat-metal` 时，实际经 `--sustain` 重放触发火焰伤害。
3. 在 `--release -- --ignored --nocapture --test-threads=1` 下重跑 `phase_d1_tactical_benchmark` 与 `phase_k1_structured_spell_benchmark`，用真实有效数据更新 [2026-12-18-phase-k1-tactical-ai-benchmark.md](decisions/2026-12-18-phase-k1-tactical-ai-benchmark.md)（同时修正 L31 中的 `slot-2` → `spell-slot-2`）。

### Step 2 — 加固 `K1.1` `engine::dash_at` 零副作用门禁与 `ai_impl.rs` Dash 逻辑（P1）

1. 在 `tools/combat-sim/tests/ai_tactics.rs` 为新增公开 API `engine::dash_at` 补齐 PR DoD 要求的 **fail-closed 零副作用单测**，覆盖：
   - `action_used == true`
   - `effective_speed <= 0`（如倒地不起/速度归零条件）
   - `Incapacitated` 状态（无法行动）
   显式断言上述情形均返回 `Err`，且调用前后 `action_used` 与 `speed_left` 保持零改动。
2. 优化 `tools/combat-sim/src/ai/tactics/ai_impl.rs`（注意编辑前 `chmod u+w`、完后 `chmod a-w`）：
   - 在调用 `engine::dash_at` 消耗本回合 Action 之前，先构建/预览并确认**至少存在一条可执行的 `MovePurpose::Approach` 候选移动**（防止前方被墙体或友军完全堵死时白烧 Action）；
   - 完善 `should_dash_toward_enemy`：排除 `engine::actor_cannot_target_others(state, actor)`，按攻击者自身实际最大近战攻击距离 `reach`（从 `plan.actions` / 武器攻击中提取最大近战 `reach`，默认 5 尺）判断是否已在触及内（替代硬编码 `horiz > 5`），并删除无用的 `let _ = space;`；
   - 评估是否应在 `take_search_turn` 中合理复用不使 `search` 基准退化的跟进追击逻辑（若接入须确保两套 `--release` 基准零退化、零错误/超时/回退，且 `p95` 保持远低于 20 ms）；
   - 在 `tools/combat-sim/tests/ai_tactics.rs` 新增回归测试：覆盖“前路被墙体/障碍完全堵死时不会白费 Action 执行 Dash”以及“持 10 尺长柄武器已在 10 尺触及内时不误触发 Dash”。

### Step 3 — 校准文档零幻觉行数与最新实测数据（P2）

1. 对照 `wc -l` 实测值，校准 [EXECUTION-PLAN.md](EXECUTION-PLAN.md) 与 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) 中的 `K2.1` 子模块行数（实测：`settings` 6 个子模块 `221–619` 行；`space/movement` 中 `planning.rs` `592` 行、`stepping.rs` `695` 行；`advancement_recovery` 4 个子模块 `177–601` 行），并同步修完后的最新测试总数与 `K1.2` 真实有效基准数据。
2. 确认所有新增/修改的 `.md` 文档与 [2026-12-18-v1-22-0-53eu-acceptance.md](decisions/2026-12-18-v1-22-0-53eu-acceptance.md) 无幻觉符号、无残余临时日志（如 `.phase_k_test.log`）。

---

## 三、全量验证与 PR 合入收口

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
cargo test --release --package combat-sim --test ai_tactics_bench -- --ignored --nocapture --test-threads=1
```

全部通过且 `.md` 离线相对链接 `broken=0` 后：
1. 在 `feat/phase-k0-k2-tactical-ai-and-governance` 上整理提交并推送至 `origin`，创建指向 `main` 的 PR；
2. 确认 CI 全绿后合入 `main` 并清理已合并分支；
3. 向所有者汇报最终实测数据，并**在默认保持 `LegacyHeuristic`、不发版 `v1.23.0`、不解锁 J3 的稳态边界下等待所有者下一步决定**（是否切换默认 AI、按需打包 `v1.23.0` 或单独授权某项 J3 议题）。
