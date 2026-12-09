# Phase C — 怪物与遭遇进阶设计文档（`v1.11.0`）

> **文档定位**：本文档定义 TalkDND CLI Phase C（`v1.11.0`）的架构边界、数据契约、引擎行为与验收标准，覆盖 **C1 传奇抗性**、**C2 传奇动作与巢穴动作**、**C3 高 CR 与施法怪物补全**、**C4 遭遇预算与难度评估只读 CLI**。所有实现须严格遵守 [AGENTS.md](../../AGENTS.md)、[PROJECT-CHARTER.md](../PROJECT-CHARTER.md) 与 [POST-V1.9-ROADMAP.md](POST-V1.9-ROADMAP.md) 的硬约束。

---

## 1. 设计目标与硬性约束

1. **数据驱动与零怪物名硬编码**：`tools/combat-sim/src/` 与 `tools/talkdnd/src/` 不硬编码任何具体怪物名或规则版分支；2014（`5e-*`）与 2024（`5.5e-*`）差异完全通过规则数据（`rules.yaml`、`monsters/*.yaml`、SRD pack）表达。
2. **向后兼容（`STATE_SCHEMA_VERSION = 1`）**：所有新增状态字段必须为可选且使用 `#[serde(default, skip_serializing_if = ...)]`，确保 `v1.10.0` 及更早版本的 `state.json` 无需迁移即可加载；旧 SRD pack 在未修改前保持 FNV-1a 哈希与反序列化完全兼容。
3. **与玩家反应窗口兼容**：传奇动作与巢穴动作不得破坏现有 `reactions.rs` 的 `PendingCommand` / `ReactionReplay` 机制（如借机攻击、`Shield`、`Counterspell`）。
4. **存档 schema 不变**：Phase C 不变更主存档 schema（维持 schema 10，已启用成长协议的 Linux ext4 存档维持 schema 11）。

---

## 2. 现状盘点（`v1.10.0` 基线）

- **SRD 怪物数据底座**：
  - `2014/srd/srd-5.1-monsters.pack.json`：共 **334** 种生物，含 **25** 种带 Legendary Resistance、**34** 种带 Legendary Actions、**8** 种提及 Lair。
  - `2024/srd/srd-5.2.1-monsters.pack.json`：共 **341** 种生物，含 **34** 种带 Legendary Resistance、**32** 种带 Legendary Actions、**2** 种提及 Lair。
- **手写怪物层**：`LetsPlay/Rules/combat/{2014,2024}/monsters/` 目前仅各含 5 个低 CR 样例（`allosaurus`、`animated-armor`、`guard`、`mimic`、`scarecrow`，2024 另含 `srd-spatial.yaml`）。
- **引擎缺口**：
  - `Creature`（`tools/combat-sim/src/content/schema.rs`）尚无结构化 `cr`、`xp`、`legendary_resistance`、`legendary_actions` 字段；
  - `Activation` 枚举仅有 `Action | Bonus | Reaction | Passive | Free`，`srd.rs` 目前将传奇动作降级为 `activation: free` + `manual` 文本；
  - `engine/saves.rs` 与 `engine/effects.rs::apply_save_effect` 无失败豁免拦截钩子；
  - `engine/turns.rs` 无回合末传奇动作窗口与先攻 20 巢穴动作节点；
  - 无遭遇预算/难度评估只读 CLI。

---

## 3. 子阶段详细设计（C1 – C4）

### 3.1 C1 — 传奇抗性（Legendary Resistance）

#### 规则与两版差异
- **2014（SRD 5.1）**：豁免失败时可选择消耗 1 次次数改为成功（通常 `3/day`，长休恢复）。
- **2024（SRD 5.2.1）**：机制一致，但部分 Boss 在巢穴中次数 +1（如 `3/day, or 4/day in Lair`）。

#### Schema 契约（`tools/combat-sim/src/content/schema.rs`）
在 `Creature` 上新增可选结构化字段（或复用 `resources` 约定 + 显式声明）：
```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegendaryResistanceSpec {
    /// 基础每日可用次数（如 3）。
    pub max: u32,
    /// 处于巢穴时的额外次数（2024 常见 +1，默认 0）。
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub lair_bonus: u32,
    /// 触发策略：自动消耗或仅在显式指令/AI 判定时消耗。
    #[serde(default)]
    pub auto_use: LegendaryResistancePolicy,
}
```
- `LegendaryResistancePolicy`：`AutoOnFail`（默认，AI/NPC 在未指定手动时自动消耗，或对高危控制/高伤害豁免自动消耗）、`Manual`（需 DM 显式确认或通过 `--no-legendary-resist` / `--use-legendary-resist` 控制）。
- 运行时状态复用 `CombatantState.resources` 中保留键 `"legendary_resistance"`（`Recharge::Long`），**无需修改 `CombatantState` 主结构即可持久化剩余次数**；战斗开始初始化时按 `max + (in_lair ? lair_bonus : 0)` 写入资源池。

#### 引擎结算钩子（`engine/saves.rs` & `engine/effects.rs`）
1. 在 `apply_save_effect`（法术/能力触发的豁免）和 CLI `save` 命令结算失败后、应用 `on_fail` 效果前，检查目标是否拥有剩余 `legendary_resistance` 次数且未处于 `dead` 状态。
2. **注意**：死亡豁免（Death Saves）与主动放弃豁免（voluntary fail）不触发传奇抗性。
3. 触发时扣减 1 点 `legendary_resistance`，将本次豁免结果改写为 `PASS`，并写入结构化日志：
   `<Name> uses Legendary Resistance to succeed on the <ABILITY> save (DC <dc>; <rem>/<max> remaining)`。
4. CLI 控制开关：
   - `combat-sim save` / `cast` / `use` 支持 `--no-legendary-resist`（本条命令不自动消耗，留给 DM 决策）；
   - `combat-sim status` 在资源栏明确显示 `LR: <rem>/<max>`（`--player` 视图不泄露未公开剩余次数，仅在日志触发时可见）。

#### 决策记录
- **DEC-C1**：运行时剩余次数复用 `CombatantState.resources["legendary_resistance"]`（`Recharge::Long`），保证 `STATE_SCHEMA_VERSION` 保持 1 且自动接入长休恢复与 `status` 显示。
- **DEC-C2**：默认策略对 NPC/怪物由引擎按 `auto_use` 决定，同时允许 DM 通过 `--no-legendary-resist` 或遭遇自动化开关覆写，避免 Boss 在无关紧要的低环戏法上白白烧掉次数。

---

### 3.2 C2 — 传奇动作（Legendary Actions）与巢穴动作（Lair Actions）

#### 规则与两版差异
| 机制 | 2014（SRD 5.1） | 2024（SRD 5.2.1） | 数据驱动统一建模 |
| :--- | :--- | :--- | :--- |
| 传奇动作点池 | 通常 3 点，自身回合开始重置 | 通常 3 次（巢穴中 4 次），自身回合开始重置 | `legendary_actions: { max: 3, lair_bonus: 0\|1 }` + `resources["legendary_actions"]`（`Recharge::Turn`） |
| 单项消耗 | 1 / 2 / 3 点（如 Wing Attack 消耗 2 点） | 每项固定消耗 1 次 | `Ability.activation: legendary` + `cost: { resource: legendary_actions, amount: 1..3 }` |
| 触发时机 | 另一生物回合结束时，每次最多 1 项 | 另一生物回合结束时，每次最多 1 项 | `end_turn` 后开放回合外执行窗口，标记 `legendary_used_after_turn` 防同回合末连发 |
| 禁触发条件 | 失能（`incapacitated`）或无法行动时不可用 | 失能（`incapacitated`）时不可用 | 复用 `has_condition("incapacitated")` 与 `is_active()` 校验 |
| 巢穴动作 | 先攻 20（同值居后）触发，不可连续两轮选同一项 | 核心规则淡化先攻 20 巢穴动作，改为区域效应 + 巢穴加成；保留场景可选支持 | `Scene.lair_actions`（可选，`initiative_count: 20`，`no_consecutive_repeat: true`） |

#### Schema 与状态契约
1. `Activation` 新增 `Legendary` 与 `Lair` 两个变体（`#[serde(rename_all = "snake_case")]`）。
2. `Creature` 新增可选字段 `legendary_actions: Option<LegendaryActionsSpec>`（`max: u32`、`lair_bonus: u32`）。
3. `Scene`（及 `Encounter` 覆写）新增可选字段 `lair_actions: Option<LairActionsSpec>`，包含：
   - `initiative_count: i32`（默认 20）
   - `owner: Option<String>`（关联 Boss 实例名或 creature id；若该 Boss 死亡或 `incapacitated`，跳过触发）
   - `no_consecutive_repeat: bool`（默认 `true`）
   - `actions: Vec<AbilityEntry>`
4. `EncounterState` 新增可选运行时字段（`#[serde(default, skip_serializing_if = "Option::is_none")]`）：
   - `lair: Option<LairRuntimeState>`（记录 `last_action_id`、`triggered_round`）
   - `in_lair: bool`（`#[serde(default, skip_serializing_if = "is_false")]`，开战参数 `--in-lair` 置位）
   - `CombatantState` 可选字段 `legendary_after_turn_token: Option<u64>`（防止同一生物回合结束后同一 Boss 连续执行两次传奇动作）。

#### 回合推进与反应窗口兼容（`engine/turns.rs` & `cli/turn.rs`）
1. **回合开始（`start_turn`）**：重置当前行动者的 `legendary_actions` 资源至上限，清空本生物的 `legendary_after_turn_token`。
2. **先攻 20 巢穴节点**：在 `next_turn` 从高先攻跨越到 `< 20`（或本轮所有生物先攻均 `> 20` 在轮末，或均 `< 20` 在轮初）且本轮尚未触发 `lair.triggered_round == state.round` 时，若 Boss 存活且未失能，输出巢穴提示并允许执行 `combat-sim lair <ability-id> [targets...]`（或在全自动模拟中由 AI 选择非上次执行的巢穴动作）。
3. **回合外传奇动作命令**：新增 `combat-sim legendary <boss> <ability-id> [targets...]`（支持 `--pos` / `--aim` 等与 `use` 一致的空间参数）：
   - 校验：不可在 Boss 自身回合内调用；Boss 必须存活且未 `incapacitated`；同一行动者回合末不可重复执行；扣减 `cost.amount` 点 `legendary_actions`。
   - 复用统一 `use` / `resolve` 管线执行效果，因此**自动接入玩家反应窗口**（例如 Boss 用传奇动作移动离开 PC 触及范围触发借机攻击，或施放戏法触发 `Counterspell`），不建立第二执行器。

#### 决策记录
- **DEC-C3**：传奇动作与巢穴动作均复用现有 `Ability` / `Effect` 执行管线（`Activation::Legendary` / `Activation::Lair`），绝不引入第二套伤害或豁免执行器。
- **DEC-C4**：传奇动作不强行阻塞 `next` 回合推进（避免每回合都强制多敲一次跳过命令增加 DM 摩擦），而是在 `end_turn` 日志中提示可用传奇动作的 Boss 及剩余点数，由 DM 显式调用 `combat-sim legendary ...` 或在自动模拟中由 AI 自动调度。

---

### 3.3 C3 — 高 CR 与施法怪物补全

#### 目标范围
1. **手写精选高 CR 与施法 Boss（双版对齐）**：在 `LetsPlay/Rules/combat/{2014,2024}/monsters/` 新增至少 **6–8 个代表性中高层 SRD 怪物**，覆盖不同战斗原型并严格区分 2014 与 2024 数值/特质差异：
   - **传奇巨龙**：`adult-red-dragon`（CR 17，传奇抗性 + 传奇动作 + 吐息充能 + 2024 新增施法与巢穴加成）
   - **高阶施法 Boss**：`lich`（CR 21，高环施法 + 传奇抗性 + 传奇动作 + 免疫/抗性差异）
   - **异怪控制 Boss**：`aboleth`（CR 10，传奇动作 + 精神控制/区域控制 + 两栖）
   - **再生与抗性原型**：`troll`（CR 5，再生与酸/火暂停再生）与 `vampire`（CR 13，再生 + 传奇抗性 + 传奇动作）
   - **中层施法者**：`mage`（CR 6，中低环战斗法术组合，直接复用 Phase B 手写法术库）
2. **CR / XP 元数据与 `srd.rs` 同步**：
   - 在 `Creature` 上新增可选只读元数据字段 `cr: Option<String>`（支持 `"1/8"`, `"1/4"`, `"1/2"`, `"1"`..`"30"`）与 `xp: Option<u32>`（用于 C4 遭遇预算直接读取，不解析自由文本 `notes`）。
   - `content check` 校验 `cr` 与 `xp` 格式合法性，并校验传奇动作能力必须声明 `cost.resource == "legendary_actions"`。
3. **验证要求**：两版 `combat-sim content check` 均为 **0 error**；新增跨版高 CR Boss 战集成测试（覆盖多轮模拟、传奇抗性、传奇动作、巢穴动作与施法联动）。

---

### 3.4 C4 — 遭遇预算与难度评估只读 CLI

#### 规则与两版严格隔离
- **2014（DMG / Basic Rules）**：
  - 按每名 PC 等级（1–20）累计队伍 `Easy` / `Medium` / `Hard` / `Deadly` 阈值；
  - 统计怪物总基础 XP，按怪物数量查 **2014 数量乘数表**（1: `×1.0`，2: `×1.5`，3–6: `×2.0`，7–10: `×2.5`，11–14: `×3.0`，15+: `×4.0`）；
  - 小队人数修正：`< 3` 人乘数升一档（最高 `×4.0`），`>= 6` 人乘数降一档（最低 `×0.5`）；
  - 输出：队伍阈值、怪物原始 XP、有效乘数、调整后 XP、难度评级（`Trivial` / `Easy` / `Medium` / `Hard` / `Deadly`）。
- **2024（2024 DMG）**：
  - 按每名 PC 等级（1–20）累计队伍 `Low` / `Moderate` / `High` 预算；
  - **无数量乘数**：直接累加怪物原始 XP 与队伍三档预算对比；
  - 输出：队伍三档预算、怪物总 XP、难度评级（`Below Low` / `Low` / `Moderate` / `High` / `Above High`），并提示预算剩余空间。

#### CLI 入口设计（只读，不修改任何存档或状态）
在 `combat-sim` 下新增 `encounter budget`（或 `budget`）只读子命令：
```bash
# 直接按等级列表与怪物 ID/CR 评估
combat-sim --rules 2014 budget --party 5,5,5,5 --monsters troll:2,mage:1
combat-sim --rules 2024 budget --party 17,17,17,17 --monsters adult-red-dragon:1
# 也支持直接传 CR（如未入库怪物）与 JSON 输出
combat-sim --rules 2024 budget --party 5,5,5,5 --cr 3:2,5:1 --json
```
- 规则数据放置：2014 与 2024 各自独立的 XP 阈值表与 CR→XP 映射表分别放入 `LetsPlay/Rules/combat/2014/rules.yaml` 与 `LetsPlay/Rules/combat/2024/rules.yaml`（通过 `Rules.encounter_budget` 反序列化），确保引擎代码零硬编码规则表。

#### 决策记录
- **DEC-C5**：遭遇预算表数据完全落在两版 `rules.yaml` 中，遵循数据驱动与两版隔离原则；若某规则集未配置预算表则明确报错而非回退另一版。
- **DEC-C6**：CLI 入口放在 `combat-sim budget`（并同步写入 `LetsPlay/docs/combat.md`），可直接复用 `ContentRegistry` 解析怪物 ID 的 `cr`/`xp`（若旧 SRD 怪物尚未补 `xp` 字段，则由 `cr` 查表换算，保证 334/341 个 SRD 怪物开箱即用）。

---

## 4. 实施顺序、PR 拆分与验收门禁

按以下顺序逐个分支推进，每个 PR 须通过全部 6 项本地门禁 + 双版 `combat-sim content check` + GitHub 三平台 CI 后合并：

1. **PR-C0（本分支 `docs/phase-c-monster-boss-design`）**：落盘本文档并同步 `docs/POST-V1.9-ROADMAP.md` Phase B 完成状态。
2. **PR-C1（`feat/c1-legendary-resistance`）**：`LegendaryResistanceSpec` schema、豁免拦截钩子、`--no-legendary-resist`、`status` 展示与双版契约测试。
3. **PR-C2（`feat/c2-legendary-lair-actions`）**：`Activation::Legendary|Lair`、`combat-sim legendary` / `lair` 命令、先攻 20 调度、与反应窗口兼容测试。
4. **PR-C3（`feat/c3-high-cr-monsters`）**：`Creature.cr`/`xp` 字段、双版高 CR 与施法怪物 YAML、`srd.rs` 对齐与多轮 Boss 战模拟测试。
5. **PR-C4（`feat/c4-encounter-budget`）**：两版 `rules.yaml` 遭遇预算表、`combat-sim budget` 只读 CLI、`LetsPlay/docs/combat.md` 文档更新与边界测试。
6. **Release `v1.11.0`**：同步四 crate 版本号、`CHANGELOG.md`、`docs/PROJECT-CHARTER.md` 决策日志、三平台发布包构建与 53-EU 复跑回归验证。
