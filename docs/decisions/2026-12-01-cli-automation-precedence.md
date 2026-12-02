# CLI 最终版 · 实测三层自动化优先级与玩家决定权（2026-12-01）

> 任务：[#428](https://github.com/ctrlshiftaltdel/TalkDND/issues/428)（CLI 最终版 · 实测三层自动化优先级与玩家决定权）。
> 本报告是**实测取证材料**：不实现代码、不改规则数据、不改默认值、不改存档 schema、不建立新的产品承诺。任务状态只在 Issue 载体。
> 设计目标权威：[`docs/PLAN.md`](../PLAN.md)（自动化原则）。缺口来源：[#406 可玩性审计](2026-12-01-cli-final-playability-audit.md) §3.5「A10 自动化/决定权：覆盖优先级仅展示，未做三层实测」。
> 契约与命令口径：[`LetsPlay/docs/automation.md`](../../LetsPlay/docs/automation.md)、[`LetsPlay/AGENTS.md`](../../LetsPlay/AGENTS.md) §「骰子显示与自动化」。规则来源只用公开 SRD 5.1（2014，CC-BY-4.0），不引用、不复制任何非 SRD 书页正文。

## 0. 结论摘要

- **三层优先级 `遭遇 > 场景 > 存档默认` 在玩家可见 CLI 上成立，来源标注准确。** 对同一可配置类别（`npc`）在存档默认、场景、遭遇三层写入三个不同的合法级别（`manual` / `assisted` / `auto`），`settings automation show --encounter` 报出的每一项都带正确「来源」：遭遇层的值标「来源：遭遇 `<id>`」，场景层标「来源：场景 `<id>`」，其余标「来源：存档默认」。
- **未覆盖类别按层继承。** 只改 `npc` 时不写场景/遭遇的 `combat`、`resolution` 仍从存档默认取值（实测存档默认 `combat=assisted`、`resolution=auto` 被逐项继承）。
- **切换场景/遭遇不串用。** 切到未写入覆盖的另一个场景（`hall-of-mirrors`）或另一个遭遇（`bandit-raid`）时，`npc` 回到存档默认 `manual`，不会残留 crypt/ambush 的值。
- **清除覆盖按层逐次回退。** 依次 `reset` 遭遇层 → 场景层 → 存档层，生效值按 `auto`（遭遇）→ `assisted`（场景）→ `manual`（存档）→ `assisted`（章程默认）逐层回落，每一步 `show` 的来源同步变化。
- **玩家选择与玩家反应永远不能设为 `auto`。** 两类玩家决定权（`player_choice`、`reaction`）共做**三个实测组合**：`player_choice` 在存档默认、`reaction` 在场景 `crypt-entry`、`player_choice` 在遭遇 `goblin-ambush`，全部以退出码 `1` 拒绝，提示「玩家选择/反应绝不能自动代做…存档未改动」。
- **拒绝不改变生效配置。** 三次拒绝前后，`show` 输出一致；`save-meta.yaml` 前后 `diff` 为空（`DIFF_RC=0`）。被拒尝试也**不写**会话日志。
- **成功的设置/清除写会话审计，且跨进程重启后仍生效。** 每个成功 `set` / `reset` 在最新会话日志追加一行（`旧值 → 新值（reason）`，含层级与时间）；被拒尝试无日志行。在新的 CLI 进程里再次 `show`，生效值与来源完全不变。
- **`start` 摘要的「自动化」行只到场景层。** 摘要显示「当前场景下的生效值 + 覆盖数量」，会带上 `（场景 crypt-entry）` 这类来源后缀，但**不显示遭遇层**——这与 `LetsPlay/docs/automation.md`「开局摘要」契约一致（摘要写「当前场景下的生效值」），不是缺陷；遭遇层要用 `settings automation show --encounter <id>` 查看。
- **未测边界**：只测 2014 `5e-srd`；遭遇/场景 id 来自合成存档的**live encounter-state 文件**，未用真实冒险 `combat/` 内容包触发；未测 2024 规则集、真实战斗内切换、未知 id 拒绝、旧档迁移、并发、进程被杀；只在 Linux（Debian 13）实测。见 §4。

## 1. 基线与取证环境

| 项 | 值 |
| --- | --- |
| 规划 / 代码基线 | `3ef29b676d90869503551504b32b33ff8cf43578`（接单时 `origin/main`，2026-12-01） |
| 任务分支 / Worktree | `task/428-cli-automation-precedence` / `.worktrees/task-428-cli-automation-precedence` |
| 程序来源 | 主分支 `build-artifacts` 最近一次成功运行 `46637777368`（`headSha=3ef29b67…`、`event=push`、`headBranch=main`、`conclusion=success`）；直接下载两个 Linux 制品，未经本机重新编译 |
| 程序版本 | `talkdnd 1.8.0`、`combat-sim 1.8.0`（`--version`） |
| 二进制 sha256 | `talkdnd` `9b9a3d189fa24140ac34e91eebc29c5f5b4260545d09288ecf02a9c60322eb7d`；`combat-sim` `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434` |
| 打包目录 sha256 | 干净导出 `LetsPlay/` 压缩包 `1c603c4503d5223020a84a2b0f4129367115fec00e5520c8479d243a73ec45c8`（含上面两个二进制，Windows→VM 传输前后一致） |
| Linux 环境 | Debian GNU/Linux 13（trixie），`Linux 6.12.118+deb13-amd64` x86_64，`nproc=8`，`/tmp` 为 `tmpfs`，以 root 在隔离 VM 内执行 |
| 合成存档 | `2026-12-01-01`，`5e-srd`（2014 SRD 层），`schema: 10`；`content check: 0 error(s), 315 warning(s)`；`integrity: OK` |
| 工具链 | Windows 11 主机经 Proxmox guest agent 在 Debian 13 VM 内执行命令；报告正文不含个人路径、主机名、书籍正文或存档正文 |
| 证据保管 | 原始命令输出、退出码、sha256 保存在仓库外临时日志；本报告与 PR 评论只引用脱敏摘要。命令里的二进制统一写作 `talkdnd`，根目录以 `<play-root>` 指代。 |

**命令口径**：下文 `talkdnd …` 均在该隔离环境的 `<play-root>/bin/talkdnd` 上真实执行；每条都记录退出码。凡写入报告的命令与实跑命令只差路径脱敏。

## 2. AC-1：三层优先级（CLI 实测）

### 2.1 合成 fixture

- 新建存档：`talkdnd new --ruleset 5e-srd --scope 0 --date 2026-12-01`，退出码 `0`，`created Saves/2026-12-01-01`，`schema: 10`，自动化六类写入章程默认。
- **合成的场景 / 遭遇 id**：手工写入两个 live encounter-state 文件（DM 在 CLI 外准备的合成夹具，符合 `settings.rs` 注释「live encounter-state files carry the scene id and encounter name」这一输入来源）：
  - `combat/state-a.json` → `{"scene":{"id":"crypt-entry"},"encounter_name":"goblin-ambush"}`
  - `combat/state-b.json` → `{"scene":{"id":"hall-of-mirrors"},"encounter_name":"bandit-raid"}`
- 写入后 `integrity status` 返回 `OK — files match the last tool writes`；`start` 摘要 `content check: 0 error(s)`。即合成夹具未被当作篡改，也未破坏内容加载。
- 三个 CLI 查询均成功、无「未知 id」错误，证明 `crypt-entry` / `hall-of-mirrors` / `goblin-ambush` / `bandit-raid` 都被识别为已知 id。

### 2.2 同一类别写入三个不同合法级别

| 层 | 命令（`--reason` 略） | 退出码 | 输出 |
| --- | --- | --- | --- |
| 存档默认 | `talkdnd settings automation set npc manual` | 0 | `自动化 npc（存档默认）：assisted → manual` |
| 存档默认 | `talkdnd settings automation set combat assisted` | 0 | `自动化 combat（存档默认）：auto → assisted` |
| 场景 `crypt-entry` | `talkdnd settings automation set npc assisted --scene crypt-entry` | 0 | `自动化 npc（场景 crypt-entry）：未覆盖 → assisted` |
| 遭遇 `goblin-ambush` | `talkdnd settings automation set npc auto --encounter goblin-ambush` | 0 | `自动化 npc（遭遇 goblin-ambush）：未覆盖 → auto` |

`npc` 三层取值分别为 **manual / assisted / auto**，三个互不相同的合法级别。

### 2.3 生效值与来源：遭遇 > 场景 > 存档默认

`talkdnd settings automation show --encounter goblin-ambush`（退出码 `0`）：

| 类别 | 生效值 | 来源 |
| --- | --- | --- |
| `resolution` | auto | 存档默认 |
| `combat` | assisted | 存档默认 |
| `npc` | **auto** | **遭遇 goblin-ambush** |
| `player_choice` | assisted | 存档默认 |
| `reaction` | assisted | 存档默认 |
| `near_limit` | assisted | 存档默认 |

遭遇层 `npc=auto` 压过场景 `assisted` 与存档 `manual`；来源标注为「遭遇 goblin-ambush」。

### 2.4 未覆盖类别按层继承

同一 `show --scene crypt-entry` 中，场景只写过 `npc`：`combat` 仍为 `assisted`（来源存档默认）、`resolution` 仍为 `auto`（来源存档默认）。即场景/遭遇只覆盖「写过的类别」，其余继续继承下层。

### 2.5 切换场景 / 遭遇不串用

- `show --scene hall-of-mirrors`：`npc=manual`（来源存档默认），未出现 crypt 的 `assisted` 或 ambush 的 `auto`。
- `show --encounter bandit-raid`：`npc=manual`（来源存档默认）；该遭遇所属场景 `hall-of-mirrors` 未写覆盖，因此回落到存档默认。

### 2.6 清除覆盖逐层回退

| 步骤 | 命令（`--reason` 略） | 退出码 | 随后的 `show --encounter goblin-ambush` 中 `npc` |
| --- | --- | --- | --- |
| 重置遭遇层 | `talkdnd settings automation reset npc --encounter goblin-ambush` | 0 | `assisted`（来源：场景 crypt-entry） |
| 重置场景层 | `talkdnd settings automation reset npc --scene crypt-entry` | 0 | `manual`（来源：存档默认） |
| 重置存档层 | `talkdnd settings automation reset npc` | 0 | 回章程默认 `assisted`（`show` 全量列表显示 `npc: assisted`） |

每一步 `reset` 输出「`旧值 → 未覆盖`」或「`旧值 → 章程默认`」，与回退后的 `show` 来源一致。全部写操作后 `integrity status` 仍为 `OK`（说明 `settings` 写入会同步完整性清单，不被当成手改）。

## 3. AC-2：玩家决定权、持久化与审计（CLI 实测）

### 3.1 合法非 auto 正控

| 命令 | 退出码 | 输出 |
| --- | --- | --- |
| `talkdnd settings automation set player_choice manual` | 0 | `自动化 player_choice（存档默认）：assisted → manual` |
| `talkdnd settings automation set reaction manual --scene crypt-entry` | 0 | `自动化 reaction（场景 crypt-entry）：未覆盖 → manual` |

证明 `player_choice` / `reaction` 可设为 `assisted` / `manual`，被拒的只是 `auto`。

### 3.2 两类玩家决定权 · 三个实测组合拒绝 `auto`

| 组合 | 类别 | 作用域 | 命令（`--reason` 略） | 退出码 | 错误输出 |
| --- | --- | --- | --- | --- | --- |
| 1 | `player_choice` | 存档默认 | `talkdnd settings automation set player_choice auto` | **1** | `player_choice 不能设为 auto：玩家选择/反应绝不能自动代做（可用 assisted 或 manual）；存档未改动` |
| 2 | `reaction` | 场景 `crypt-entry` | `talkdnd settings automation set reaction auto --scene crypt-entry` | **1** | `reaction 不能设为 auto：…；存档未改动` |
| 3 | `player_choice` | 遭遇 `goblin-ambush` | `talkdnd settings automation set player_choice auto --encounter goblin-ambush` | **1** | `player_choice 不能设为 auto：…；存档未改动` |

拒绝发生在写盘之前（`settings.rs` 的 `player_owned && level == Auto` 短路），因此三个组合都不会落盘。

### 3.3 拒绝后生效配置不变

拒绝前后对 `show --scene crypt-entry` 与 `show --encounter goblin-ambush` 各取一次：两次输出逐行一致（`player_choice=manual` 存档默认、`reaction=manual` 场景 crypt-entry、其余不变）。对 `save-meta.yaml` 做 `diff` 前后快照，`DIFF_RC=0`（无差异），直接证明拒绝没有改任何生效配置。

### 3.4 会话审计

最新会话日志（`Sessions/2026-12-01-session-00-setup.md`）在成功操作后追加了逐条 `自动化 …` 行，例如：

```
- [21:16] 自动化 npc（存档默认）：assisted → manual（table default: DM narrates NPCs only on request）
- [21:16] 自动化 npc（场景 crypt-entry）：未覆盖 → assisted（crypt scene: …）
- [21:16] 自动化 npc（遭遇 goblin-ambush）：未覆盖 → auto（ambush: …）
- [21:16] 自动化 npc（遭遇 goblin-ambush）：auto → 未覆盖（ambush over; back to scene value）
- [21:17] 自动化 player_choice（存档默认）：assisted → manual（players want to make their own choices）
- [21:17] 自动化 reaction（场景 crypt-entry）：未覆盖 → manual（players call their own reactions in this scene）
```

每条含层级、旧值→新值、`--reason` 与时间。**上面三个被拒组合（两类玩家决定权）在日志中没有对应行**——拒绝不产生审计记录，与「存档未改动」一致。

### 3.5 重启持久化与 `start` 摘要

- 在新的 CLI 进程里重跑 `show --scene crypt-entry` / `show --encounter goblin-ambush`：生效值与来源与 §3.4 结束状态完全一致（`player_choice=manual` 存档默认、`reaction=manual` 场景 crypt-entry）。
- `talkdnd scene crypt-entry` 后 `talkdnd start --no-pdf2md`（退出码 `0`），摘要 `digest.md` 的「自动化」行为：

```
- 自动化：结算 auto、战斗流程 assisted、NPC 对话 assisted、玩家选择 manual、玩家反应 manual（场景 crypt-entry）、接近上限 assisted；覆盖：场景 1、遭遇 0
```

该行**只到场景层**（当前场景生效值 + 来源后缀 + 覆盖数量），不含遭遇层，与 `LetsPlay/docs/automation.md`「开局摘要」契约（「显示当前场景下的生效值、覆盖数量」）一致。遭遇层必须用 `settings automation show --encounter <id>`。摘要其余部分 `content check: 0 error(s), 315 warning(s)`、`存档校验：OK`。

### 3.6 CLI 实测 vs DM 人工行为（分列）

| 事项 | 性质 | 依据 |
| --- | --- | --- |
| 三层优先级、来源标注、逐层回退、切换隔离 | **CLI 实测（本报告 §2）** | 命令输出与退出码如上 |
| 玩家选择/反应拒 `auto`、拒绝不改配置、审计与持久化 | **CLI 实测（本报告 §3）** | 命令输出、`diff`、会话日志如上 |
| DM 读 `start` 摘要的「自动化」行，按级别决定「直接做 / 先问 / 等玩家开口」 | **DM 提示契约，非本单 CLI 实测** | `LetsPlay/AGENTS.md` §「骰子显示与自动化」；`LetsPlay/docs/automation.md` §三个级别 / §开局摘要 |
| 玩家选择与反应即便配置被拒，DM 也不得自动代做 | **DM 提示契约** | `LetsPlay/docs/automation.md` §三个级别；程序侧另有 CLI 拒绝兜底（§3.2） |
| 骰子始终由程序掷出并记 `rolls.log`，自动化开关不替代规则 | **DM 提示契约** | `LetsPlay/docs/automation.md` 开头；`LetsPlay/AGENTS.md` §骰子显示与自动化 |

本单**没有**运行真实 LLM DM，也没有评估 DM 是否在叙事中遵守这些级别；上表后三行只说明「提示契约要求什么」，不冒充实测。

## 4. 未测边界与已知限制

- **规则集**：只测 `5e-srd`（2014）。2024（`5.5e-srd`）自动化默认与行为未测。
- **场景/遭遇来源**：id 来自合成存档的 live encounter-state 文件（`combat/*.json`）。`settings.rs` 的另一条输入路径——冒险 `combat/` 内容包扫描（`adventure_dirs` / `scan_dir`）——未用真实冒险内容单独触发；只证明「已知 id 可被 `show` 解析、三层覆盖可测」。
- **战斗内切换**：没有真实战斗来生成状态文件，也没有在战斗回合中切换遭遇验证生效值刷新。
- **未知 id 拒绝**：本轮未单跑「`--scene unknown` / `--encounter unknown` 被拒」的负向用例（代码路径存在，但未取证）。
- **迁移**：使用当期新建合成档（`schema 10`），未测旧档 `→ schema 9/10` 迁移下的自动化保留。
- **并发与崩溃**：单存档、单进程顺序执行；未测并发写、进程被杀、锁竞争。
- **会话日志**：审计写入 `session-00-setup` 日志；多场次/日志轮转下的归属未测。
- **平台**：只在 Linux（Debian 13）实测；Windows/macOS 未测。
- **`content check` 告警**：本次实跑计数为 `0 error(s), 315 warning(s)`；未提供当次运行的告警分类证据，故不归因、不解释告警来源。

## 5. 逐条 AC 证据矩阵（4.1）

九字段证据矩阵随本 PR 交付评论发布（github 底座的证据载体）。矩阵 `commit_sha` 绑定**当前 PR head**，与 PR 上同 head 的 CI 运行一致；文档内不重复矩阵，以避免「文档自身哈希」式自引用导致 `commit_sha` 与 head 不可能同时相等（4.1 §判定规则 5）。

结果概览（详见 PR 评论矩阵）：

| AC | 结论 | 关键证据 |
| --- | --- | --- |
| AC-1 | 通过 | `show --encounter`/`--scene` 三层生效值与来源；继承、切换隔离、三次逐层 `reset` 回退 |
| AC-2 | 通过 | 两类 / 三个组合 `auto` 拒绝（rc=1）、`save-meta` diff 空、会话审计有成功行无拒绝行、重启后一致、`start` 摘要契约一致 |
| AC-3 | 通过（提交后由 PR head CI 补 G4） | 仅新增本文件；本地合并前检查与同 head CI |

## 6. 风险、回滚与后续

- **风险**：本报告只新增一份文档，无代码、规则、默认值、schema、依赖或权限变化。合成存档与运行日志留在隔离环境，不入库。
- **回滚**：撤销本文件即可（`git rm docs/decisions/2026-12-01-cli-automation-precedence.md`）。
- **未发现功能差异**：A10「覆盖优先级仅展示、未做三层实测」的缺口由本报告关闭；未发现需要修复的实现缺陷。
- **建议后续（不在本单）**：用真实冒险 `combat/` 内容包触发场景/遭遇 id；补 2024 规则集对照；补未知 id 拒绝负向用例；补真实战斗内切换与多场次日志归属。
