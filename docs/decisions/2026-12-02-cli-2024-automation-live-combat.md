# CLI 最终版 · 实测 Linux 2024 SRD 活动战斗中的自动化覆盖（#447）

> 任务：[#447](https://github.com/ctrlshiftaltdel/TalkDND/issues/447)。补 [#435](2026-12-02-cli-final-release-acceptance.md) S10 与 [#428](2026-12-01-cli-automation-precedence.md) §4 明确未测的 2024 与真实活动遭遇上下文：用同一 `main` SHA 的 Linux x86_64 制品加干净跟踪文件导出，在隔离的 `5.5e-srd`（2024）合成档里用正常 CLI 建立并启动战斗，核对三层生效来源、战斗内切换、逐层清除、新进程回读、会话审计与其它遭遇隔离；再核对两类玩家决定权的非法 `auto`、未知遭遇 ID，以及一次真实待决反应的玩家控制入口。
> 口径：一次实测、一个平台（Linux x86_64）、一个规则集（`5.5e-srd` / 2024 层）、一个合成存档、一个合成冒险夹具。**不**推断其它规则集、其它平台、真实存档、真实冒险内容包、并发或崩溃恢复；#428 的 2014 结论不被本次改写。全部内容为自创合成事实；不含版权文本、真实存档、DM 秘密或私有材料。
> 结论：三层优先级 `遭遇 > 场景 > 存档默认` 在**活动中的 2024 战斗**里成立；遭遇层 `npc auto`、场景层 `npc assisted`、存档默认 `npc manual` 的来源标注正确，战斗内改值立即生效，逐层 `reset` 依次回落到场景、存档默认与章程默认；另一个遭遇不受影响；新进程读回一致。`player_choice` / `reaction` 的 `auto` 在活动遭遇上下文被拒（rc=1）且配置与战斗状态零变化；未知遭遇 ID 的 `show` / `set` / `reset` 全部拒绝（rc=1）；一次合成 Shield 待决反应由引擎停在等待态、跨进程保持，只有显式 `reaction <id> take|pass` 才结算——配置查询与引擎实际行为分列记录。

## 1. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Debian GNU/Linux 13.8，x86_64，kernel `6.12.118+deb13-amd64` |
| 资源 | 8 vCPU / 11,966 MB；`/tmp` 为 `tmpfs` |
| 执行方式 | 所有者已有的 Linux 虚拟机，经 Proxmox `qm guest exec` 驱动；隔离目录执行，未安装软件包，未改系统配置 |
| 基线 | `main` = `b57b3828dea89fc56bda94ecd9d7ef6d80115723`（2026-12-02T10:58Z 抓取，等于派发时的 `origin/main` 与 Issue 候选基线） |
| 制品 workflow | `build-artifacts` → [run 46824802589](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46824802589)，`success`；head `b57b3828…`；三个平台 job 全 `success` |
| 制品 | `talkdnd-x86_64-unknown-linux-gnu`（12,838,008 B，SHA-256 `e7c2648e382fc451639f8d0d6ed550c83929042abee840bdce14ce280430e003`）；`combat-sim-x86_64-unknown-linux-gnu`（7,560,208 B，SHA-256 `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434`） |
| 干净跟踪文件导出 | `git archive --format=tar.gz -o letsplay-b57b3828.tar.gz b57b3828 LetsPlay NOTICE LICENSE`，1,712,908 B，SHA-256 `1ecc2b2130d0989997c4eba888f2d8278c9a79207d35ec1254e3a92c0a8089af`；146 个条目（116 个 tracked `LetsPlay/` 文件 + 28 个目录条目 + `NOTICE` + `LICENSE`） |
| 版本 | `talkdnd 1.8.0`、`combat-sim 1.8.0`（两者 `--version`，rc=0） |
| 合成存档 | `2026-12-02-01`，`5.5e-srd`（2024 层），`schema: 10`；`content check: 0 error(s), 347 warning(s)` |
| 合成夹具 | 隔离目录内的自建冒险 YAML：两个场景 `automation447-crypt` / `automation447-hall`，两个遭遇 `automation447-ambush` / `automation447-other`；每个场景是 5×2 网格（队伍 near 列、Guard far 列，间距 5 尺），2024 SRD 的 `guard` 作对手 |

获取与组装：

```bash
gh run download 46824802589 -n talkdnd-x86_64-unknown-linux-gnu -D artifact/talkdnd
gh run download 46824802589 -n combat-sim-x86_64-unknown-linux-gnu -D artifact/combat-sim
git archive --format=tar.gz -o letsplay-b57b3828.tar.gz b57b3828 LetsPlay NOTICE LICENSE
# 传入虚拟机后在隔离目录解包：
mkdir -p <work>/pkg && tar -xzf letsplay-b57b3828.tar.gz -C <work>/pkg
mkdir -p <work>/pkg/LetsPlay/bin && cp talkdnd combat-sim <work>/pkg/LetsPlay/bin/ && chmod +x <work>/pkg/LetsPlay/bin/*
```

制品与导出在虚拟机内重新 `sha256sum` 与上表一致；跟踪导出里的书与存档目录只有 README：

```bash
tar -tzf letsplay-b57b3828.tar.gz | grep -E 'LetsPlay/(Saves|Rules/2014|Rules/2024|Adventures)/' | grep -v '/$'
# LetsPlay/Adventures/README.md
# LetsPlay/Rules/2014/README.md
# LetsPlay/Rules/2024/README.md
# LetsPlay/Saves/README.md
```

规则集与合成档（2024 层）：

```bash
grep -n ruleset <play-root>/Saves/2026-12-02-01/combat/campaign.yaml
# 8:ruleset: "5.5e-srd"   # 5.5e-full | 5e-full | 5.5e-srd | 5e-srd
"$CS" --campaign <play-root>/Saves/2026-12-02-01/combat/campaign.yaml content check
# content check: 0 error(s), 347 warning(s)   rc=0
```

本次只记录该次 `content check` 的实测计数（0 error / 347 warning），没有对该次输出做分类统计，因此不声明 347 条 warning 的构成。

## 2. 被测夹具与活动战斗上下文

### 2.1 合成存档与角色

2024 SRD 合成角色 `Riva`（sorcerer 1，人类，acolyte 背景）由正常 `talkdnd new` / `chargen` 创建：

```bash
"$T" new --ruleset 5.5e-srd --scope 0 --date 2026-12-02
"$T" chargen set adventure "Automation 447 synthetic"
"$T" chargen set species human
"$T" chargen set class sorcerer
"$T" chargen set level 1
"$T" chargen set background acolyte
"$T" chargen array
"$T" chargen assign str=8 dex=14 con=13 int=10 wis=12 cha=15
"$T" chargen asi cha=2 int=1
"$T" chargen set skills arcana,deception
"$T" chargen set languages none
"$T" chargen set tools none
"$T" chargen set spells "fire bolt, light, mage hand, prestidigitation, shield, magic-missile"
"$T" chargen set background-equipment A
"$T" chargen set class-equipment A
"$T" chargen set name Riva
"$T" chargen validate
"$T" chargen sheet --player Riva
"$T" chargen confirm
"$T" check
```

`chargen validate` 有两条预期 warning（只选 2 个技能、合成冒险无起始等级），`check` 为 `integrity: OK`。Riva 的 2024 角色卡为 HP 7/7、AC 12、`spell-slot-1 2/2`，并准备了 Shield。

### 2.2 绑定并启动遭遇

两个遭遇都用同一份合成冒险夹具的 `new` 命令创建；`ambush` 掷先攻进入战斗，`other` 只登记为已知遭遇（用于隔离对照）：

```bash
export COMBAT_SIM_CAMPAIGN="<play-root>/Saves/2026-12-02-01/combat/campaign.yaml"
"$CS" --adventure <work>/fixture/automation447.yaml --state ambush new --encounter automation447-ambush --party riva
"$CS" --state ambush init --set "Riva=20" --set "Guard=1"
"$CS" --state ambush status
"$CS" --adventure <work>/fixture/automation447.yaml --state other new --encounter automation447-other --party riva
```

`ambush` 启动后的状态为活动战斗：

```text
Round 1 - Riva's turn
> 20 Riva party HP 7/7 AC 12 near (0,0) | resources: ... spell-slot-1 2/2
  1 Guard enemy HP 11/11 AC 16 far (1,0)
```

`settings` 识别到的两个遭遇来自 live `combat/*.state.json` 的 `encounter_name`，场景来自同一状态文件的 `scene.id`。`settings automation show --encounter` 的三个查询都成功、没有「未知 id」错误，证明四个合成 id 都被识别。

## 3. AC-1：活动战斗中的三层优先级（CLI 实测）

### 3.1 同一类别写入三个不同合法级别

类别固定为 `npc`，三层分别写 `manual` / `assisted` / `auto`：

| 层 | 命令（`--reason` 略） | 退出码 | 输出 |
|---|---|---|---|
| 存档默认 | `talkdnd settings automation set npc manual` | 0 | `自动化 npc（存档默认）：assisted → manual` |
| 场景 `automation447-crypt` | `talkdnd settings automation set npc assisted --scene automation447-crypt` | 0 | `自动化 npc（场景 automation447-crypt）：未覆盖 → assisted` |
| 遭遇 `automation447-ambush` | `talkdnd settings automation set npc auto --encounter automation447-ambush` | 0 | `自动化 npc（遭遇 automation447-ambush）：未覆盖 → auto` |

### 3.2 生效值与来源：遭遇 > 场景 > 存档默认

活动战斗仍在 Round 1 时查询。`show --encounter automation447-ambush`（rc=0）：

| 类别 | 生效值 | 来源 |
|---|---|---|
| `resolution` | auto | 存档默认 |
| `combat` | auto | 存档默认 |
| `npc` | **auto** | **遭遇 automation447-ambush** |
| `player_choice` | assisted | 存档默认 |
| `reaction` | assisted | 存档默认 |
| `near_limit` | assisted | 存档默认 |

`show --scene automation447-crypt`（rc=0）中 `npc` 为 `assisted`，来源「场景 automation447-crypt」；`show` 的存档默认列表为 `npc manual`。即同一个可配置类别在三层能区分出三个值，且各层来源标注与写入层一致。

### 3.3 未覆盖类别按层继承

`show --encounter automation447-ambush` 中只写过 `npc`；`combat` 与 `resolution` 仍从存档默认取值（`auto`），没有被场景/遭遇覆盖影响。

### 3.4 其它遭遇不串用

在 `ambush` 的遭遇层为 `npc auto` 时查询另一个遭遇：

- `show --encounter automation447-other`：`npc manual`，来源「存档默认」——没有出现 `ambush` 的 `auto`，也没有出现 `crypt` 的 `assisted`。
- 最终状态复查（`ambush` 的遭遇层仍为 `auto`）：`other` 的 `npc` 为 `assisted`（存档默认已回到章程值），仍然与 `ambush` 无关。

### 3.5 战斗内切换合法覆盖

仍在同一场活动战斗内（`combat-sim status` 显示 Round 1），把遭遇层从 `auto` 改为 `manual`：

```bash
talkdnd settings automation set npc manual --encounter automation447-ambush --reason "mid-fight: ask before each NPC move"
# 自动化 npc（遭遇 automation447-ambush）：auto → manual   rc=0
talkdnd settings automation show --encounter automation447-ambush
# - npc（NPC 对话）：manual — 来源：遭遇 automation447-ambush
```

切换后 `combat-sim status` 仍是同一回合状态，战斗状态文件哈希不变（见 §3.8），说明写设置没有推进或改写战斗。

### 3.6 逐层清除

| 步骤 | 命令（`--reason` 略） | 退出码 | 随后的 `show --encounter automation447-ambush` 中 `npc` |
|---|---|---|---|
| 重置遭遇层 | `talkdnd settings automation reset npc --encounter automation447-ambush` | 0 | `assisted`（来源：场景 automation447-crypt） |
| 重置场景层 | `talkdnd settings automation reset npc --scene automation447-crypt` | 0 | `manual`（来源：存档默认） |
| 重置存档层 | `talkdnd settings automation reset npc` | 0 | `assisted`（回章程默认） |

每一步 `reset` 输出「`旧值 → 未覆盖`」或「`旧值 → 章程默认`」，与回退后的 `show` 来源一致。

### 3.7 新进程回读与会话审计

- **新进程回读**：所有写入结束后，另起一个 guest 进程（脚本内新 shell）重跑 `show --encounter automation447-ambush` / `--encounter automation447-other` 与 `combat-sim status`：生效值、来源与战斗上下文与写入进程结束时完全一致（rc=0）。
- **会话审计**：最新会话日志 `Sessions/2026-12-02-session-00-setup.md` 按顺序记录每次成功写入，含层级、旧值→新值、`--reason` 与时间：

```text
6: 自动化 npc（存档默认）：assisted → manual（table default: NPCs speak only when asked）
7: 自动化 npc（场景 automation447-crypt）：未覆盖 → assisted（crypt scene: NPCs react on their own）
8: 自动化 npc（遭遇 automation447-ambush）：未覆盖 → auto（ambush: DM runs the NPCs flat out）
9: 自动化 npc（遭遇 automation447-ambush）：auto → manual（mid-fight: ask before each NPC move）
10: 自动化 npc（遭遇 automation447-ambush）：manual → 未覆盖（ambush over: back to the scene value）
11: 自动化 npc（场景 automation447-crypt）：assisted → 未覆盖（leave the crypt: back to save default）
12: 自动化 npc（存档默认）：manual → 章程默认（table default: back to the charter default）
```

### 3.8 设置写入只改 `save-meta.yaml`

在整套三层写入与逐层清除前后各取哈希：

| 快照 | 结果 |
|---|---|
| `save-meta.yaml` 前后 | 相同（`3d0efc61…`），`diff` rc=0 |
| 两个 `*.state.json` 前后 | 相同，`diff` rc=0 |
| 清除后的 `integrity` | `talkdnd check` → `integrity: OK` |

一次完整的 set→reset 循环回到章程默认后，`save-meta.yaml` 的内容与起点逐字节相同；活动战斗状态文件从未被设置命令改写。

## 4. AC-2：玩家决定权、未知遭遇与待决反应

### 4.1 `player_choice` / `reaction` 的非法 `auto`（活动遭遇上下文）

先保留一个合法遭遇覆盖（`npc auto`），再在同一个活动遭遇上尝试两类非法值：

| 组合 | 命令（`--reason` 略） | 退出码 | 错误输出 |
|---|---|---|---|
| `player_choice` | `talkdnd settings automation set player_choice auto --encounter automation447-ambush` | **1** | `player_choice 不能设为 auto：玩家选择/反应绝不能自动代做（可用 assisted 或 manual）；存档未改动` |
| `reaction` | `talkdnd settings automation set reaction auto --encounter automation447-ambush` | **1** | `reaction 不能设为 auto：玩家选择/反应绝不能自动代做（可用 assisted 或 manual）；存档未改动` |

拒绝前后：

- `show --encounter automation447-ambush` 输出逐行一致（`npc auto` 于遭遇层，`player_choice` / `reaction` 为 `assisted` 于存档默认）；
- `save-meta.yaml` 与两个 state 文件哈希不变（`diff` rc=0）；
- 会话日志行数保持 13 不变，按 `--reason` 搜索 `should be refused` 为 `no`——被拒尝试不写审计。

### 4.2 未知遭遇 ID

同一活动遭遇上下文里，`show` / `set` / `reset` 三条路径分别给未知 id：

| 命令（`--reason` 略） | 退出码 | 错误输出 |
|---|---|---|
| `talkdnd settings automation show --encounter automation447-missing` | **1** | `未知遭遇 id \`automation447-missing\`；已知遭遇：automation447-ambush、automation447-other；存档未改动` |
| `talkdnd settings automation set npc manual --encounter automation447-missing` | **1** | 同上 |
| `talkdnd settings automation reset npc --encounter automation447-missing` | **1** | 同上 |

三次拒绝前后 `save-meta.yaml`、state 文件哈希与审计行数均不变；错误信息列出两个已知遭遇。

### 4.3 一次合成待决反应：配置查询 vs 引擎实际

在活动遭遇 `automation447-ambush` 且配置为 `npc auto`（遭遇层）、`player_choice assisted`、`reaction assisted` 时：

1. `combat-sim next` 把回合交给 Guard；`combat-sim attack Guard Riva spear --seed 3` 命中（`1d20(13)+3=16 vs AC 12 HIT`）。
2. 引擎没有自行消费任何“反应自动级别”，而是停在等待态并打印：

```text
Riva can use Shield. Resolve with `reaction 903304ac16c0351d-1 take` or `reaction 903304ac16c0351d-1 pass`.
```

`status --json` 的 `pending_reaction` 为 `{"id":"903304ac16c0351d-1","reaction":"Shield","who":"Riva"}`；`status` 文本也重复同一提示。

3. 在**另一个新进程**里再次 `status`：待决窗口仍在、提示与 id 不变。配置查询 `settings automation show --encounter automation447-ambush` 仍返回 `reaction assisted`（存档默认）与 `npc auto`（遭遇），`save-meta` 哈希不变。即本次运行中没有观察到引擎读取或自动消费这些配置值。
4. 显式玩家入口 `combat-sim reaction 903304ac16c0351d-1 take --seed 999`（rc=0）才结算：

```text
Riva spends 1 spell-slot-1
Riva uses Shield (reaction)
Riva is now shielded; source: Riva
Guard now misses: 16 vs AC 12+5[shielded]=17 MISS
```

随后 `status`：Riva `AC 17`、`conditions: shielded(until Riva starts next turn)`、`spell-slot-1 1/2`，无待决。
5. 重复同一 id 与错误 id 都被拒绝（rc=1，`no player reaction is pending`）；没有第二个待决窗口。

| 观察面 | 配置查询（`talkdnd settings automation`） | 引擎实际（`combat-sim`） |
|---|---|---|
| `reaction` 允许值 | `assisted`（存档默认）；`auto` 被拒 | 未观察到引擎读取该开关（本次入口） |
| 待决窗口 | 不显示 | `status` 与 `--json` 显示 `pending_reaction`；跨进程保持 |
| 结算入口 | 不提供 | 只有显式 `reaction <id> take` 或 `pass`；重复/错误 id rc=1 |
| 状态影响 | 只写 `save-meta.yaml`（哈希不变） | 只由 `reaction` 命令改写 state（`46ab6211…` → `910686f1…`） |

**结论范围**：以上只证明在本次运行入口与本次 Shield 待决上，引擎把决定留给显式玩家命令，且没有观察到自动化配置被自动消费。未运行 LLM DM，因此不能据此判断 DM 叙事是否遵守 `assisted` / `manual`；也未检查其它反应类型或其它命令路径是否读取配置。

## 5. 未测边界与已知限制

- **规则集**：只测 `5.5e-srd`（2024）。2014 的对应结论由 [#428](2026-12-01-cli-automation-precedence.md) 覆盖，本次不改写；其它规则集未测。
- **场景/遭遇来源**：id 来自合成冒险的 `--adventure` 夹具生成的 live `combat/*.state.json`（`encounter_name` 与 `scene.id`）。未用真实冒险 `combat/` 内容包经 `campaign.yaml` 的 `adventures:` 扫描触发。
- **配置消费**：只观察 `combat-sim` 的 Shield 待决与 `reaction` 入口；没有运行 LLM DM，也没有验证 DM 叙事是否按 `npc auto` / `player_choice assisted` 行事。不能据此宣称“引擎完全不读配置”。
- **非法值范围**：只测 `player_choice` / `reaction` 的 `auto`（遭遇层），以及未知遭遇 id；未测场景层/存档层的同类拒绝、非法级别字符串、`reset all`、未知场景 id。
- **待决反应**：只测 2024 `guard` 的 `spear` 命中触发的 Shield；未测其它反应类型、其它种子/命中分支、待决期间重启或并发。
- **迁移**：当期新建合成档（`schema 10`），未测旧档迁移下的自动化保留。
- **并发与崩溃**：单存档、单进程顺序执行；未测并发写、进程被杀、锁竞争。
- **平台**：只在 Linux（Debian 13.8、x86_64）实测；Windows/macOS 未测。
- **制品获取**：两个制品来自同一次 `build-artifacts`（head `b57b3828…`），未在本机重新编译。
- **夹具清理**：种子探测用的 `probe.state.json` 在实跑后删除，`talkdnd check` 曾报一条 integrity warning；随后仅对该合成存档执行 `integrity accept --reason "remove synthetic probe state after seed check"`，之后 `check` 为 `integrity: OK`。这是合成夹具清理，不是产品缺陷。

## 6. 逐条 AC 证据矩阵（4.1）

九字段证据矩阵随本 PR 交付评论发布（github 底座的证据载体）。矩阵 `commit_sha` 绑定**证据基线** `b57b3828dea89fc56bda94ecd9d7ef6d80115723`（与两个制品、干净导出同一 SHA）；PR 最终 head 与同 head 的 CI 运行单独写在 PR 评论与 Issue 登记块，避免文档内出现“自身哈希”式自引用（4.1 §判定规则 5）。

结果概览（详见 PR 评论矩阵）：

| AC | 结论 | 关键证据 |
|---|---|---|
| AC-1 | 通过 | 活动 2024 战斗中三层 `npc` 值（manual/assisted/auto）与来源；继承；另一遭遇不串用；战斗内 auto→manual；三层 reset 回落；新进程回读；7 条审计行；state 哈希零变化 |
| AC-2 | 通过 | 两类 `auto` 与未知 id 共 5 次拒绝（rc=1、哈希零变化、审计零新增）；Shield 待决跨进程等待、显式 `reaction take` 结算、重复/错误 id 拒绝；配置查询与引擎行为分列 |
| AC-3 | 通过（提交后由 PR head CI 补 G4） | 仅新增本文件；实际命令、退出码、制品哈希与环境如上；同 head CI 见 PR 评论 |

## 7. 风险、回滚与后续

- **风险**：本报告只新增一份文档，无代码、规则、默认值、schema、依赖或权限变化。`none identified`（G6 无触发项）。
- **回滚**：撤销本文件即可（`git rm docs/decisions/2026-12-02-cli-2024-automation-live-combat.md`）。
- **未发现行为偏差**：本次范围内未发现需要修复的实现缺陷；A10 的 2024 与真实活动战斗缺口由本报告补证。
- **建议后续（不在本单）**：用真实冒险 `combat/` 内容包触发场景/遭遇 id；补其它反应类型与待决期间重启；补未知场景 id 与 `reset all` 的负向用例；补 Windows/macOS 对照。
