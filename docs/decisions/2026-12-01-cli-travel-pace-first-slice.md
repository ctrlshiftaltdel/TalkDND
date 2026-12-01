# CLI 最终版 · 两版旅行步速与跨会话时间的首批设计（2026-12-01）

> 任务：[#415](https://github.com/ctrlshiftaltdel/TalkDND/issues/415)（两版旅行步速与跨会话时间的首批设计）。
> 本报告是**设计与取证材料**：不实现代码、不改规则数据、不改存档 schema、不建立新的产品承诺。任务状态只在 Issue 载体。
> 设计目标权威：[`docs/PLAN.md`](../PLAN.md)。缺口来源：[#406 可玩性审计](2026-12-01-cli-final-playability-audit.md) §2.2「旅行/天气/觅食/危险：缺失」。
> 规则来源只用公开 SRD：SRD 5.1（2014，CC-BY-4.0）与 SRD 5.2.1（2024，CC-BY-4.0）；不引用、不复制任何非 SRD 书页正文。

## 0. 结论摘要

- **时间一侧已经可用，旅行一侧完全缺失。** 现行 `talkdnd time` 能把世界时钟推进到整秒、只按显式命令推进、每次写入记一行会话日志、受存档锁与完整性清单保护，并能在下一场 `start` 摘要里读回（本单两版各一段合成旅程实测）。但 CLI **不知道距离、步速或地形**：`time advance` 只收时间量，玩家/DM 必须先把「距离 ÷ 步速」自己算成小时、分钟或秒；`--miles`、`--pace` 直接被 clap 拒绝（退出码 2）。
- **两版步速表数值相同，效果不同，地形规则不同。** 两版都是 Fast 4 英里/时（30/日）、Normal 3（24）、Slow 2（18）。2014 的代价是 Fast −5 被动感知、Slow 可潜行；2024 的代价改成被动掷骰的优势/劣势（Fast 对感知/生存与隐匿劣势，Normal 对隐匿劣势，Slow 对感知/生存优势），并在 SRD 内另给地形最高步速表、良好道路、较慢同行者与延长旅行条文。2014 SRD 没有旅行地形最高步速表（该内容在非 SRD 的 DMG 变体中），所以两版不能共用一张「地形→步速」表。
- **同名不同义要隔离。** 已有的 `settings style pace` 是**叙事节奏**（slow/standard/fast），实测改成 `fast` 后世界时钟仍是原值；它不是规则步速，不能拿来顶替旅行步速，也不应被旅行命令隐式改写。
- **首包应只做最小闭环：计划 → 一次提交 → 一行日志 → 下一场读回。** 不自动扣口粮、不自动随机遭遇、不自动掷力竭豁免、不自动改日期标签；这些都需要项目所有者先定范围。
- **一个实现级发现影响「回退/续档」设计**：v1（只有天数）检查点**不覆盖**世界时钟，v2（精确时钟）检查点才覆盖并随恢复回滚。实测：v1 快照在 0.333 天后重试推进到 0.583 天，恢复后仍是 0.583；v2 快照在 16200 秒后推进到 23400 秒，恢复后回到 16200。旅行首包应让时钟进入 v2，否则「取消/重试」只能靠日志人工回改。
- **文档落后于代码（非本单可改）**：`LetsPlay/docs/world-time.md` 与 `campaign-continuity.md` §5.4 的命令表仍只写 `--days/--hours`，而代码已支持 `--minutes/--seconds` 与 v2 精确时钟（§4.5 已描述）。本报告以代码与实跑为准；文档修订应作为后续实现任务的一部分。

## 1. 基线与取证环境

| 项 | 值 |
| --- | --- |
| 规划/代码基线 | `c821674b787061a398066643285dd4997bb16bfc`（`origin/main`，2026-12-01） |
| 任务分支 / Worktree | `task/415-cli-travel-pace-design` / `.worktrees/issue415-cli-travel-pace` |
| 程序来源 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- fetch-binary` → build-artifacts run `46543706281`（`headSha=c821674b…`，`conclusion=success`，`event=push`，`headBranch=main`） |
| 程序版本 | `talkdnd 1.8.0`（`talkdnd --version`），`LetsPlay/bin/talkdnd.exe` sha256 前缀 `2f66e329d46e4b7e` |
| 合成游玩目录 | 临时目录（下称 `<play-root>`）：`.talkdnd-root` + 仓库内**仅跟踪**的 `Rules/` 副本 + `bin/` 两个二进制；不写仓库 `LetsPlay/Saves/` |
| 合成存档 | `2026-11-10-01`（5e SRD，2014 旅程）；`2026-11-11-01`（5.5e SRD，2024 旅程）；`2026-11-01-01`、`2026-11-02-01`、`2026-11-03-01`、`2026-11-12-01` 为边界探针 |
| 平台 | Windows 10.0.26100 x64；Git Bash |
| 证据保管 | 命令、输出、退出码、sha256 的原始记录保存在仓库外的临时日志；本报告与 PR 评论只引用，不含个人路径、书籍正文或存档内容。报告中的 `<play-root>` 是脱敏占位。 |

**命令口径**：下文的 `$PLAY` 指 `<play-root>`，`$B` 指 `LetsPlay/bin/talkdnd.exe`。所有命令都真实执行过；写入报告的命令与实跑命令只差路径脱敏。需要打印 `--help` 或带可变参数的命令会注明。

## 2. AC-1：两版公开规则与现行 CLI 取证

### 2.1 SRD 5.1（2014）

来源：SRD 5.1 p.84「Travel Pace / Forced March / Mounts and Vehicles」，p.85「Difficult Terrain」；本地副本定位 `LetsPlay/Rules/2014/srd-cc-v5-1/index/pages/p0081-0090.md:155-171`（索引 `index.md:555`）。

| 步速 | 分钟 | 小时 | 日 | 效果 |
| --- | --- | --- | --- | --- |
| Fast | 400 尺 | 4 英里 | 30 英里 | 被动感知（Wisdom）−5 |
| Normal | 300 尺 | 3 英里 | 24 英里 | 无 |
| Slow | 200 尺 | 2 英里 | 18 英里 | 可以潜行 |

- **强制行军（Forced March）**：表按每天 8 小时旅行计算；超过 8 小时，每小时按该步速的「小时」列前进，并在每小时结束时做体质豁免，DC = 10 + 超过 8 的小时数；失败获得 1 级力竭。
- **坐骑与载具**：骑乘疾驰约 1 小时，距离为 Fast 步速的两倍；每 8–10 英里换新坐骑才可持续（SRD 称在人口稠密区之外很少见）。陆上载具按正常步速选择；水上载具受船速限制，且不吃 Fast/Slow 的效果；船可每天航行至多 24 小时。
- **困难地形**：p.85 给的是移动/战术尺度的规则；SRD 5.1 **没有**旅行尺度的「地形最高步速」表。

### 2.2 SRD 5.2.1（2024）

来源：SRD 5.2.1 p.12「Travel / Travel Pace」（`index/pages` 中为 `SRD_CC_v5.2.1.pages.md:849-871`，索引 `index.md:76-77`）与 p.192「Gameplay Toolbox → Travel Pace / Travel Terrain」（`index/pages/p0191-0200.md:35-93`，索引 `index.md:1465`）。

| 步速 | 分钟 | 小时 | 日 | 效果（2024） |
| --- | --- | --- | --- | --- |
| Fast | 400 尺 | 4 英里 | 30 英里 | 感知或生存、隐匿检定劣势 |
| Normal | 300 尺 | 3 英里 | 24 英里 | 隐匿检定劣势 |
| Slow | 200 尺 | 2 英里 | 18 英里 | 感知或生存检定优势 |

- **地形最高步速（p.192）**：Arctic Fast\*、Coastal Normal、Desert Normal、Forest Normal、Grassland Fast、Hill Normal、Mountain Slow、Swamp Slow、Underdark Normal、Urban Normal、Waterborne Special（另有遭遇距离、觅食/导航/搜索 DC）。
- **良好道路**：最高步速提高一档（Slow→Normal 或 Normal→Fast）。
- **较慢同行者**：任一成员速度降到正常的一半或更低时，全队只能 Slow。
- **延长旅行**：超过 8 小时后，每多 1 小时做体质豁免，DC = 10 + 超过 8 的小时数；失败获得 1 级力竭。
- **特殊移动**：以「速度 ÷ 10 = 英里/时」换算，再按 8 小时推日量；Fast = 日量 × 4/3 向下取整，Slow = 日量 × 2/3 向下取整。飞行或无视困难地形时可按 Fast 走。
- **坐骑与载具**：骑乘可双倍距离 1 小时，之后坐骑要短休或长休才能再次加速；载具按载具速度，且**不选择**步速。

### 2.3 两版差异（决定实现不能共用一张表）

| 维度 | 2014 SRD | 2024 SRD | 设计影响 |
| --- | --- | --- | --- |
| 数值（尺/分、英里/时、英里/日） | 400/300/200；4/3/2；30/24/18 | 同左 | 可共用数值常量，但必须标注来源 |
| Fast 效果 | 被动感知 −5 | 感知/生存与隐匿劣势 | 效果只能作提醒文本；自动施加需要另一条能力 |
| Normal 效果 | 无 | 隐匿劣势 | 同上 |
| Slow 效果 | 可潜行 | 感知/生存优势 | 同上 |
| 旅行地形表 | SRD 无（DMG 变体非 SRD） | SRD 有（p.192） | 2024 才可做地形钳制；2014 只能由 DM 裁定 |
| 良好道路 / 较慢同行者 | SRD 未给旅行条文 | SRD 明确 | 2024 才可提示；2014 不自动推断 |
| 强制的延长旅行 | p.84，DC 10+超出小时 | p.192，同一公式 | 两版都可算 DC，但**是否自动掷/施加力竭**待所有者决定 |
| 坐骑 | 疾驰约 1 小时 = Fast×2；换马罕见 | 双倍 1 小时，之后须短休/长休 | 两版都不能自动判断坐骑是否可用 |
| 载具 | 陆上载具选步速；水上不吃效果 | 载具不选步速 | 需要玩家显式输入，不能从步速推 |

### 2.4 现行 CLI 的世界时钟能力（实跑 + 源码定位）

| 能力 | 现状 | 证据 |
| --- | --- | --- |
| 启用/关闭 | `time enable` / `time disable`；关闭保留数据；重复执行不写不记 | 实跑；`tools/talkdnd/src/worldtime.rs:587-624` |
| 日期/时段标签 | `time set --date D [--phase P]`；空日期拒绝（退出 1） | 实跑；`worldtime.rs:625-651` |
| 推进单位 | `--days/--hours/--minutes/--seconds`，至少一个且合计 > 0 | 实跑；`worldtime.rs:653-700` |
| 精确时钟 | 首次用分钟/秒（或已有 `clock`）时进入 v2：`elapsed_seconds` 为权威，`elapsed_days` 由秒换算 | 实跑（5400s→16200s）；`tools/combat-sim/src/campaign_time.rs:133-163` |
| 旧天数兼容 | v1 只存 `elapsed_days`，`--hours` 按 h/24 四舍五入到 9 位 | 实跑 2h→0.083、6h→0.333；`worldtime.rs:684-696` |
| 展示 | `time show` 在 v2 同时显示「已过天数」「已过秒数」；v1 只显示天数 | 实跑；`worldtime.rs:538-580` |
| 续档摘要 | `start` 的「世界时间」节只显示日期、时段、已过天数；**不显示秒** | 实跑；`worldtime.rs:811-834`、`tools/talkdnd/src/start.rs:818-819` |
| 只按显式命令推进 | 叙述、场景、战斗、休息结算都不推进；`start` 只读 | 文档 §4.5 + 源码无隐式调用；实跑中 `start` 前后秒数不变 |
| 写入日志 | 成功写入后追加一行到最新会话日志（本机 `HH:MM`）；没有日志则静默跳过 | 实跑；`worldtime.rs:259-270` |
| 数据文件 | `Saves/<slot>/world-time.yaml`，v1 天数 / v2 秒 + 施法台账 | 实跑（v1→v2）；`campaign_time.rs:10-17` |
| 拒绝语义 | 未启用 → 1；合计 0 → 1；负数/非数字 → 2；超 u32 → 1；未知参数 → 2 | 实跑；`worldtime.rs:155-157, 235-257, 665` |
| 写入锁 | 存在 `world-time.yaml` 时取 `<save>/.cache/.campaign-time.lock`，5 秒超时后 `campaign clock is busy; no changes were made` | 实跑（外部持锁 → 退出 1，文件 sha256 不变）；`tools/talkdnd/src/lib.rs:1393-1416`、`campaign_time.rs:171-197` |
| 完整性 | `integrity.yaml` 在文件存在时跟踪 `world-time.yaml`；手改报 `changed outside the tools` | 实跑；`tools/combat-sim/src/integrity.rs:214-240`（`world-time.yaml` 在 :227） |
| 检查点覆盖 | v1 检查点不包含 `world-time.yaml`；v2（精确时钟）包含并随恢复回滚 | 实跑双向；`tools/talkdnd/src/checkpoint.rs:53-64, 996-1005` |
| 叙事节奏 pace | `settings style set pace slow\|standard\|fast --reason R`，写 `save-meta.yaml` 并记日志；**不碰时钟** | 实跑（设置后仍 0.333 天）；`tools/talkdnd/src/memory.rs:273-310`、[`narration.md`](../../LetsPlay/docs/narration.md)（pace 行在第 39 行） |

### 2.5 已支持 / DM 裁定 / 缺失

| 环节 | 状态 | 说明 |
| --- | --- | --- |
| 推进世界时钟 | 程序已支持 | `time advance`，v1 天数或 v2 整秒 |
| 记录「发生了什么」 | 程序已支持 | `log`、`checkpoint <文本>`、`time advance` 自动行 |
| 跨会话读回 | 程序已支持 | `start` 摘要 + `time show`；秒数只在后者 |
| 手改后的完整性对账 | 程序已支持 | `check` 警告 + `integrity accept --reason` |
| 距离 → 耗时换算 | **缺失** | 无 `travel` 命令；DM 手算后传 `--hours/--minutes` |
| 步速选择与保存 | **缺失** | 无旅行步速字段；叙事 `pace` 不是规则步速 |
| 地形最高步速（2024） | DM 裁定 | 无地形数据源；只能由 DM 读表后换算 |
| 良好道路 / 较慢同行者（2024） | DM 裁定 | 队伍速度减值未建模 |
| 强制/延长行军豁免与力竭 | DM 裁定 | 可算 DC，但程序不自动掷、不自动加力竭 |
| 坐骑、载具、特殊移动 | DM 裁定 | 需要玩家显式提供距离或速度 |
| 日期标签跨日 | DM 裁定 | 程序不做历法算术；跨日必须 `time set` 新标签 |
| 口粮消耗 | 手工（已有物品记账） | `char … item add/remove` 与 2014 长休 `--food-and-water`；旅行不自动扣 |
| 随机遭遇 / 遭遇距离 / 觅食 / 天气 | 缺失 | 本单不设计；见 [#183](https://github.com/ctrlshiftaltdel/TalkDND/issues/183) 与 #406 §2.2 |

## 3. AC-2：两版各一段可复核的合成短旅程

共同前提：临时游玩目录、干净存档、`time enable`、`time set --date "Day 1" --phase morning`。旅程内每一步只用一个现有命令，日志行由 `log` 追加，检查点文本由 `checkpoint` 追加；没有任何新命令。

### 3.1 2014（5e SRD）——18 英里、8 小时

| # | 玩家选择 | 距离 | 步速 | DM 换算 | 命令（实跑） | 退出 | 观察到的状态 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 走大路去渡口 | 6 英里 | Normal 3 英里/时 | 6 ÷ 3 = 2 小时 | `$B time advance --hours 2 --root "$PLAY" --save 2026-11-10-01` | 0 | `已过天数 0 → 0.083（+0.083）`；日志多一行 |
| 2 | 渡口后放慢、留心搜索 | 12 英里 | Slow 2 英里/时 | 12 ÷ 2 = 6 小时 | `$B time advance --hours 6 …` | 0 | `0.083 → 0.333（+0.25）` |
| 3 | 记录当天行程 | — | — | — | `$B log … "Leg 1: 6 mi, normal pace 3 mi/h => 2h (effect: none)"`、`$B log … "Leg 2: 12 mi, slow pace 2 mi/h => 6h (effect: may use stealth)"` | 0 | 会话日志各一行 |
| 4 | 打文字存档点 | — | — | — | `$B checkpoint … "Travel day 1: 18 mi, 8h; camp at dusk"` | 0 | 日志追加 `## 存档点` 小节 |
| 5 | 核对耗时 | — | — | — | `$B time show …` | 0 | `已过天数：0.333`（v1，无秒） |

- 8 小时正好是 SRD 强制行军假设的整日上限；没有超过 8 小时，所以本例不触发体质豁免。
- 会话日志实际顺序：`世界时间：启用` → `日期 … → Day 1；时段 … → morning` → `已过天数 0 → 0.083` → `Leg 1 …` → `已过天数 0.083 → 0.333` → `Leg 2 …` → `## 存档点`。
- `check` 结果：`integrity: OK — files match the last tool writes; value changes are all logged`（退出 0）。

### 3.2 2024（5.5e SRD）——15 英里、4.5 小时（精确时钟）

| # | 玩家选择 | 距离 | 步速 | 换算 | 命令 | 退出 | 观察 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 草地赶路 | 6 英里 | Fast 4 英里/时 | 1.5 小时 = 90 分 | `time advance --minutes 90` | 0 | `已过 5400 秒（新增 5400 秒）`；时钟进入 v2 |
| 2 | 到林边转常速 | 9 英里 | Normal 3 英里/时 | 3 小时 | `time advance --hours 3` | 0 | `已过 16200 秒（新增 10800 秒）` |
| 3 | 记录行程 | — | — | — | `log … "Leg 1 … fast … 1.5h …"`、`log … "Leg 2 … 9 mi … 3h …"` | 0 | 日志两行 |
| 4 | 文字存档点 | — | — | — | `checkpoint … "Travel: 15 mi, 4.5h; reached the waystation"` | 0 | 追加小节 |
| 5 | 核对 | — | — | — | `time show` | 0 | `已过天数：0.188`、`已过秒数：16200` |
| 6 | 下一场读回 | — | — | — | `start --no-pdf2md` | 0 | 摘要「世界时间」节：日期 Day 1、时段 morning、已过天数 0.188 |

- 2024 的 Fast 代价是感知/生存与隐匿劣势、Normal 是隐匿劣势；程序不自动施加，日志里只写提醒文本，实际检定仍走 `check` 并由 DM 裁定。
- 地形：本例为草地（Grassland 最高 Fast）。若选 Slow 以外的更高步速，地形钳制由 DM 读 p.192 表判断；程序没有地形输入。
- `check`：同样 `integrity: OK`（退出 0）。

### 3.3 下一场怎样读回同一结果

1. **读时钟**：`talkdnd time show --save <slot> --root <play-root>`。v2 同时给天数与秒；v1 只有天数。这是唯一能无歧义核对「4.5 小时」的入口。
2. **读摘要**：`talkdnd start --save <slot> --no-pdf2md` 生成并打印 `Saves/<slot>/digest.md`；「世界时间」节回显日期/时段/天数（**无秒**），「最后存档点」节回显最后一段 `checkpoint` 文本。两版实跑均正确。
3. **读日志**：最新 `Sessions/*.md` 按时间顺序含时钟行与玩家/DM 的 `log` 行；这是「这一步玩家选了什么」的唯一书面记录。
4. **核对完整性**：`talkdnd check` 在 v1/v2 两档都返回 OK；若有人手改 `world-time.yaml`，会得到 `warning: integrity: world-time.yaml: changed outside the tools`（实测），处理后再 `integrity accept --reason`。

### 3.4 同一动作复用了哪些现有 CLI 与状态

| 动作 | 复用 | 新增状态 |
| --- | --- | --- |
| 玩家选步速 | 口头/桌面选择；不写存档 | 无（建议首包也不持久化，见 §4.6 D-3） |
| 距离换算 | DM 按 SRD 表口算，或后续 `travel plan` | 无 |
| 时间推进 | `time advance --hours/--minutes/--seconds` | `world-time.yaml`（v1→v2 由程序自动升级） |
| 记一行「发生了什么」 | `log` | 会话日志追加 |
| 交接快照 | `checkpoint <文本>` | 会话日志 `## 存档点` 小节 |
| 整档回退 | `checkpoint snapshot/restore` | `checkpoints/<id>/`；v2 才含时钟 |
| 下一场 | `start`（只读时钟）+ `time show` | `digest.md`（派生缓存） |
| 对账 | `check` / `integrity accept` | `integrity.yaml` 自动更新 |

**口粮边界**：口粮现在是物品记账（`char <who> item add/remove --qty N`，2024 物品名含 `Rations`），2014 长休降低力竭时还要 DM 用 `--food-and-water` 确认进食饮水（[`combat-conditions.md`](../../LetsPlay/docs/combat-conditions.md) 第 34 行）。旅行首包**不应**自动扣口粮、自动抽取口粮事件或把「没带口粮」变成失败；自动扣除与事件抽取是另行候选，需要所有者先定产品范围。

## 4. AC-3：取消、无效距离、重试与已存档后续读

### 4.1 取消（三条不同路径，不能合并成一个「cancel」语义）

1. **下命令前取消**：玩家改主意、不出门。没有命令、没有写入、没有日志行。这是当前唯一「零痕迹取消」；抽样实测（合计 0、负值、`--miles`、v3、持锁）都保持 `world-time.yaml` 的 sha256 不变，`--hours 0` 的会话日志保持 14 行不变。
2. **拒绝式取消**：命令已发出但不合法（未启用、合计 0、负值、空日期、版本不支持）。退出码 1 或 2，`world-time.yaml` 不变、不创建、不记日志。实跑逐条见 §5。
3. **旅程中途取消**：已经提交的前几段**不会回滚**；没有 `time undo`，`time --help` 只有 show/enable/disable/set/advance/casting/event。恢复只能靠：(a) v2 `checkpoint restore` 回到快照（时钟一起回滚）；(b) v1 只能手改 `world-time.yaml` 再 `integrity accept` 或按日志逐段反向 `advance`——但这会把「已过去的时间」再写一遍日志，留下两段相反记录。

**结论**：首包要把「计划」和「提交」分开，取消发生在计划阶段 = 零写入；提交阶段必须一次成型（一段一条命令、一个日志行），不做「多段事务」。跨日多段旅程应由 DM 分段提交，任一段失败/取消只回滚到上一段已确认的检查点。

### 4.2 无效距离

今天**没有距离输入**：`time advance --miles 6` 被 clap 拒绝（退出 2，提示 `--minutes` 相近参数）。所以「无效距离」目前完全落在 DM 的算术与口头裁定里，程序无法发现「6 英里 / 0 英里/时」这类错误。

拟议的校验边界（供后续实现 AC 采用，**未实现、未批准**）：

| 输入 | 期望 |
| --- | --- |
| `--miles` 缺失或 ≤ 0 | 退出 1，不写任何文件 |
| 非数字 / 单位错误 | 退出 2（沿 clap 用法错误口径） |
| 步速不在 fast/normal/slow | 退出 2 |
| 秒数 < 1 或 > 7 天 | 退出 1，提示拆段（避免一次提交吞掉整周） |
| 2014 传入 `--terrain` | 退出 1，并说明 2014 SRD 无旅行地形表 |
| 2024 地形导致的步速钳制 | 计划输出中标明「实际步速 = X（地形上限）」，不静默改玩家选择 |

### 4.3 重试

`time advance` 是**纯加法，没有幂等键**。实跑：2014 探针存档在 0.333 天后重跑同一条 `--hours 6`，得到 0.583；命令退出 0，日志再多一行。也就是说网络/终端重试、或 DM 误重发，都会把时间加两次。

| 恢复手段 | 实测结果 |
| --- | --- |
| v1 快照（0.333 天）→ 重试到 0.583 → `checkpoint restore --yes` | 恢复替换 3 个文件，时钟**仍 0.583**（v1 检查点不含 `world-time.yaml`） |
| v2 快照（16200 秒）→ +2h 到 23400 → `restore --yes` | 恢复替换 4 个文件，时钟**回到 16200**，`time show` 同步 |

**结论**：旅行首包应让每次旅行都经过精确时钟（v2），使「取消/重试」有可靠回退点；如果要更强的幂等，需要一个新的提交令牌与持久化位置（新增状态，须所有者批准），不能只在日志里猜。首版建议：**计划命令只读**、提交命令一次一段，并在输出里回显「本次新增秒数 + 提交后总秒数」，让 DM 能在日志里核对是否重复。

### 4.4 已存档后续读

- 进程重启后 `time show` 与 `start` 都能读回同一结果（两版各实测一次），不依赖聊天记忆。
- 差异只在展示粒度：`start` 摘要只有三位小数的天数（0.333 / 0.188），`time show` 才有秒（16200）。0.188 反推 4.5 小时需要乘法；若旅行时长不是整小时且下一场只读摘要，会丢失可核对性。
- 检查点覆盖差异（§4.3）会让「昨天存档、今天重试」在 v1 存档上失去时钟回退能力；v2 存档没有这个问题。

### 4.5 现行写入锁、日志与完整性证据能否支持一个动作

| 证据面 | 能否支持 | 实测 |
| --- | --- | --- |
| 写入锁 | 能，单存档互斥 | 外部进程持 `.cache/.campaign-time.lock` 12 秒，`time advance` 等 5 秒后退出 1 `campaign clock is busy; no changes were made`；文件 sha256 不变 |
| 日志 | 能，成功才记 | 成功推进/设置各自一行；抽样拒绝（`--hours 0`、未启用）不记（日志行数不变） |
| 完整性 | 能，跟踪 `world-time.yaml` | `integrity.yaml` 含 `world-time.yaml: fnv1a64:…`；手改后 `check` 警告；`integrity accept` 记录接受 |
| 原子写 | 能，单文件原子写 | `WorldTime::store` 走 `atomic_write`；中断不会留下半行 YAML（源码语义，未做断电演练） |
| 事务性 | **不能** | 一次命令只原子写一个文件 + 追加一行日志；没有「时间 + 日志 + 进度」多文件事务。日志追加失败时的回滚行为未测 |

### 4.6 未测项与需要项目所有者批准的实质行为

| ID | 问题 | 现状 / 建议 |
| --- | --- | --- |
| D-1 | 地形最高步速与良好道路是否进首包？ | 2024 SRD 有表，但没有结构化地形数据源；建议首包只做 DM 输入/提示，不建地形库。需所有者确认「提示」是否足够。 |
| D-2 | 延长旅行（>8h）是否自动掷豁免、自动加力竭？ | 现在完全 DM 裁定。自动掷会牵动 `check`/骰子日志与角色状态，属于产品行为变化，需单独批准。 |
| D-3 | 步速是否持久化到存档（例如 `save-meta` 新字段）？ | 建议**不持久化**：步速是每段旅程的临时选择，持久化会引入新 schema 与第二事实源。需所有者确认。 |
| D-4 | 跨日旅程如何改日期标签？ | 程序不做历法算术；建议工具只提示「已跨过 8 小时/跨日边界」，由 DM `time set` 新标签。需所有者确认是否接受手工标签。 |
| D-5 | 口粮、随机遭遇、觅食、天气是否进旅行命令？ | 本单明确不做；#406 已列为缺失。留给 #183 后续主题。 |
| D-6 | 2014 是否允许用 2024 地形表（桌规变体）？ | 默认**不**：两版隔离优先。若桌面想用，必须由 DM 明确声明并记日志，程序不提供开关。 |
| 未测 | 断电/磁盘满时 `atomic_write` 的最终一致性；多进程同时 `time advance` 的真实竞争（只做了持锁拒绝，没有做双进程同时成功/失败的采样）；macOS/Linux 上的锁行为；`start` 在真实规则书与长篇日志下的性能 | 均标 `NOT_RUN`，不作为通过依据。 |

### 4.7 拟后续实现 AC（草案，仅供所有者拆分，本单不实现）

**AC-T1（只读计划）**：`talkdnd travel plan --pace <fast|normal|slow> --miles M [--terrain T]` 输出：实际步速、精确秒数与 h/m、规则来源（2014/2024 表位置）、该版效果提醒；2024 应用地形上限与良好道路；2014 拒绝 `--terrain`；M ≤ 0 / 非数字 / 秒数越界的退出码遵循 §4.2；命令不写任何文件，不改叙事 pace，`git status` 与 `time show` 前后不变。

**AC-T2（一次提交 + 一行日志）**：`talkdnd travel commit …`（或 `time travel`）在启用时钟的存档上恰好执行一次 `advance_seconds`，并恰好追加一行含「起点→终点、英里、步速、新增秒数、提交后总秒数」的会话日志；时钟未启用 → 退出 1 且不建文件；>8 小时只打印两版对应的 DC 提醒，不掷骰、不加力竭；重复执行不自动去重，但输出必须能让 DM 从日志识别重复（或在所有者批准后引入提交令牌）。

**AC-T3（续档可核对 + 回退）**：`start` 的「世界时间」节在 v2 存档上增加「已过秒数」与最近一次旅行摘要（只读，沿用玩家可见性）；`checkpoint snapshot` 对 v2 存档包含 `world-time.yaml`，`restore` 后 `time show` 回到快照秒数；新增回归覆盖：v1→v2 首次分钟推进、v2 快照/恢复、v1 快照不含时钟的既有行为不被误改。

## 5. 证据索引（命令 / 退出码 / 观察）

`$PLAY` = 临时游玩目录；`$B` = `LetsPlay/bin/talkdnd.exe`（1.8.0，build-artifacts `46543706281` / `c821674b`）。

| # | 命令 | 退出 | 观察 |
| --- | --- | --- | --- |
| 1 | `$B time show --root "$PLAY" --save 2026-11-10-01`（未启用） | 0 | `世界时间：未启用` |
| 2 | `$B time advance --hours 2 …`（未启用，新档 `2026-11-12-01`） | 1 | 拒绝；`world-time.yaml` 不存在 |
| 3 | `$B time enable …` | 0 | 创建 `world-time.yaml`，日志一行 |
| 4 | `$B time set --date "Day 1" --phase morning …` | 0 | 日志一行 |
| 5 | `$B time advance --hours 2 …` | 0 | `0 → 0.083（+0.083）` |
| 6 | `$B time advance --hours 6 …` | 0 | `0.083 → 0.333（+0.25）` |
| 7 | `$B time show …` | 0 | `已过天数：0.333`（v1 无秒） |
| 8 | `$B log … "Leg 1 …"` / `$B log … "Leg 2 …"` | 0 | 各一行 |
| 9 | `$B checkpoint … "Travel day 1 …"` | 0 | 追加 `## 存档点` |
| 10 | `$B check …` | 0 | `integrity: OK` |
| 11 | `$B start --no-pdf2md …` | 0 | 摘要「世界时间」= Day 1 / morning / 0.333 |
| 12 | `$B time advance --minutes 90 …`（2024 档） | 0 | `已过 5400 秒`；进入 v2 |
| 13 | `$B time advance --hours 3 …` | 0 | `已过 16200 秒（新增 10800）` |
| 14 | `$B time show …` | 0 | `0.188` / `16200` |
| 15 | `$B start --no-pdf2md …` | 0 | 摘要 = Day 1 / morning / 0.188 |
| 16 | `$B time advance --hours 0 …` | 1 | 拒绝；日志行数 14→14 |
| 17 | `$B time advance --hours=-1 …` | 2 | `--hours 不能是负数` |
| 18 | `$B time advance --hours -1 …` | 2 | clap：`unexpected argument '-1'` |
| 19 | `$B time advance --miles 6 …` | 2 | clap：`unexpected argument '--miles'`（提示 `--minutes`） |
| 20 | `$B time advance --pace fast …` | 2 | clap 拒绝；证明旅行步速未进时钟 |
| 21 | `$B time advance --days 4294967296 …` | 1 | 超 32 位；存档未改动 |
| 22 | `$B time set --date "" …` | 1 | 空日期拒绝 |
| 23 | 手改 `version: 3` 后 `$B time show --save 2026-11-03-01` | 1 | 点名不支持 v3；sha256 前后一致 |
| 24 | 外部持 `.cache/.campaign-time.lock` + `$B time advance --hours 1 …` | 1 | `campaign clock is busy; no changes were made`；sha256 不变 |
| 25 | 手改 `world-time.yaml` + `$B check …` | 0 | `warning: integrity: world-time.yaml: changed outside the tools` |
| 26 | `$B integrity accept --reason …` | 0 | 接受 1 个文件变更 |
| 27 | v1 快照 → 重试 `--hours 6`（0.333→0.583）→ `checkpoint restore --yes` | 0 | 恢复 3 文件；时钟仍 0.583 |
| 28 | v2 快照 → `--hours 2`（16200→23400）→ `checkpoint restore --yes` | 0 | 恢复 4 文件；时钟回到 16200 |
| 29 | `$B settings style set pace fast --reason …` | 0 | 叙事 pace=fast；`time show` 仍 0.333 |

**证据矩阵**：九字段矩阵按 Issue 正文验收表在 PR 评论发布（`ac_id` / `method` / `expected` / `actual` / `status` / `environment` / `commit_sha` / `evidence_ref` / `notes`），`commit_sha` 绑定本报告所在提交的完整 head SHA；本报告只提供可复现的命令、退出码与观察，不另立字段定义。

## 6. 风险、回退与决策请求

- **回退**：本单只新增本文件，回退即删除/还原单文件；不改规则、存档 schema、源码或章程。
- **风险 1（文档漂移）**：`LetsPlay/docs/world-time.md` 与 `campaign-continuity.md` §5.4 的命令表未列 `--minutes/--seconds`，而代码已支持（§2.4、§5 #12–13）。若不修订，玩家与 DM 会低估「精确核时」能力。建议在旅行实现任务同 PR 修正文档（本单禁改）。
- **风险 2（检查点覆盖差异）**：v1 存档回退不含时钟（§4.3 #27）。若首包继续用整小时推进，会让「取消/重试」在旧档上不可靠；建议首包强制精确时钟或至少在文档中写明 v1 的快照不含时间。
- **风险 3（同名 pace 误用）**：`settings style pace`（叙事）与旅行步速同名。实现时不得把叙事 pace 当旅行步速读取或反向写入；日志与输出必须写「旅行步速」。
- **需要所有者决定**：D-1 地形是否进首包；D-2 延长旅行是否自动化；D-3 步速是否持久化；D-4 跨日日期标签是否保持手工；D-5 口粮/遭遇/天气是否合并；D-6 2014 是否允许桌规借用 2024 地形表。推荐默认：全部保持 DM 裁定与手工输入，首包只做「计划 + 一次提交 + 日志 + 读回」。
