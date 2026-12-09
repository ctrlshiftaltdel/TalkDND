# 世界时间与预定事件（`talkdnd time`）

> 本文件是 `AGENTS.md` 的参考章节，按需查阅。数据契约见 `docs/campaign-continuity.md` §2.4/§4.1/§4.5/§5.4。

## 这是什么

`talkdnd time` 给存档加一个**可选**的游戏内时钟与预定事件表，数据存在 `Saves/<slot>/world-time.yaml`。v1 只保存 `elapsed_days`；首次按分钟或秒推进（或首次登记长施法）后升级为 v2，保存整秒时钟 `clock.elapsed_seconds`，`elapsed_days` 由整秒换算。

- **默认关闭**：没有 `world-time.yaml` 或 `enabled: false` 时，功能就是关的；写命令一律退出码 1，文件不会被创建或改动。
- **只按显式命令推进**：探索中的世界时钟只由 `time set` / `time advance` 改。叙述、场景切换、普通战斗、休息结算、`start` 都不直接推进，也绝不写 `world-time.yaml`。唯一例外是长施法的遭遇接管：接管期间时间由遭遇按轮（每轮 6 秒）记录，DM 显式执行 `time casting leave` 交还探索时一次性合并回世界时钟（沿用 `docs/campaign-continuity.md` §4.5，不是新行为）。
- **不做历法算术**：日期和时段是自由文本标签（如 `1 Hammer`、`黄昏`），程序不推断月长、闰年或标签先后。v1 只累计 `elapsed_days`（`--hours` 按 h/24 折算）；v2 以整秒为准，`elapsed_days` 只是 `elapsed_seconds ÷ 86400` 的显示值。
- **到期只按标签相等**：事件的 `due` 与当前 `date` 相同且状态是 `pending`，就算「今天到期」；`done` / `skipped` 后不再提示。事件不自动改数值或剧情。
- `talkdnd check`（不带参数）会以 `cross-ref:` 警告提示 `status: pending` 且 `due` 等于当前 `date` 的事件；世界时间未启用但存在这类事件时也如实提示（注明「世界时间未启用」）。只提示，不改任何数据；详见 `table-integrity.md` 第 4 节。

## 命令

| 命令 | 说明 |
|---|---|
| `time show` | 显示启用状态、历法、日期、时段、已过天数与事件计数（未启用也可用）；启用且已转 v2 时另显示**已过秒数**（关闭后只显示已过天数）；事件计数为玩家可见数，不含 dm_only |
| `time enable` | 开启（幂等；重复执行不写文件、不记日志） |
| `time disable` | 关闭；日期/时段/事件/已过天数保留（幂等） |
| `time set --date D [--phase P]` | 设当前日期标签；`--phase` 可选，`--phase ""` 清空时段；未启用拒绝 |
| `time advance --days N / --hours N / --minutes N / --seconds N` | 推进时钟：四个单位可组合，至少给一个且合计必须 >0，只接受非负整数；纯加法。v1 下只给天/小时时按天数累加并保持 v1；首次给分钟或秒（或存档已是 v2）时按整秒推进，v1 的旧天数先四舍五入成整秒 |
| `time event add --due 标签 --title T [--dm-only] [--note N]` | 新增事件，id 从 EV-001 递增、永不复用；`--note` 可文本引用实体 id（不做外键校验） |
| `time event list [--all]` | 列事件；`due` 等于当前日期且 pending 的标「今天到期」 |
| `time event done <id>` / `time event skip <id>` | 标记完成/跳过；未知 id 或已是终态时退出码 1 |

长施法：`time casting start <施法者> <法术>` 的施法者可以写角色卡上的**显示名**，与 `char`/`check` 一样大小写不敏感，也接受唯一的名字前缀；优先按 `Characters/`、`NPCs/` 里的角色卡解析，找不到再按战役数据里的精确 creature id 解析，未知名字会列出已知角色。`time casting leave` 的参数形状不变。

可见性（2026-10-25 项目所有者决定）：`time event list` 默认只列非 `dm_only` 事件（玩家视图）；`--all` 是 DM 视图，全部事件都列出，`dm_only` 行首标 `[DM]`。`start` 摘要只提示玩家可见的今天到期事件。`time show` 的事件计数（总数与待发生）也只统计玩家可见事件（不含 dm_only），玩家不能从计数推断隐藏事件的存在；DM 看全部仍用 `time event list --all`。`--all` 的输出是 DM 视图，不要进入玩家可看材料（见 `docs/campaign-continuity.md` §6.2 与 guard）。

## start 摘要

`talkdnd start` 只在 `enabled: true` 时出现「世界时间」节：当前日期、时段（设置了才显示）、已过天数，以及玩家可见的今天到期事件列表。关闭或没有到期事件时相应内容不出现。**摘要只给已过天数，不给已过秒数**；要看秒数用 `time show`。

## 边界与错误

- 退出码统一约定：0 成功；1 拒绝（状态或数值不允许，存档不改动）；2 命令行用法错误（参数形态不对）。
- 未启用时 `set` / `advance` / `event add` / `event done` / `event skip` 一律退出码 1，且不创建、不改动 `world-time.yaml`。
- `advance` 不给任何单位，或四个单位合计为 0（如 `--days 0 --hours 0 --minutes 0 --seconds 0`），退出码 1；单个值超出 32 位整数范围退出码 1；负值、非整数或未知参数是用法错误，退出码 2。以上拒绝与用法错误都不改动存档。
- v1 的 `elapsed_days` 每次写入按 9 位小数四舍五入（24 次 `--hours 1` 显示 `1`）；v2 以 `clock.elapsed_seconds` 整秒为准，`elapsed_days` 是秒数 ÷ 86400 的派生值，不再单独舍入。两者显示都最多 3 位小数并去尾零，`time show` 在 v2 另显示整秒 `已过秒数`。
- `world-time.yaml` 非法 YAML、`version` 高于 2，或 v2 的 `elapsed_days` 与 `clock.elapsed_seconds` 不一致时，命令退出码 1 并点名文件与版本；v1 与 v2 都受支持。
- 程序写入会自动更新校验清单；手改会被 `talkdnd check` 报告为「changed outside the tools」，按桌规处理（见 `docs/table-integrity.md`）。

## 检查点与恢复

- 世界时钟是否进检查点取决于快照时的状态：只有**已带 v2 时钟**的存档，快照才把 `world-time.yaml` 纳入覆盖范围（manifest `version: 2`，`files` 含 `world-time.yaml`）。v1 快照（`version: 1`）不含 `world-time.yaml`，因此**不含时钟**。
- 恢复 v1 快照不会改动 `world-time.yaml`，时钟保持恢复前的值。只有含 `world-time.yaml` 的 v2 快照，才在 DM 显式执行 `checkpoint restore <id> --yes` 时把整秒时钟恢复到快照值；不带 `--yes` 的恢复一律退出码 1 且不改动存档。
- 遭遇计时接管期间暂停快照与恢复；存档已有长施法记录时只接受含精确时钟的检查点（见 `docs/campaign-continuity.md` §4.1）。

## 推进纪律

开团时由 DM 决定何时 `time advance`：长休、赶路、过夜这类「时间过去了」的时刻才推进；场景内推进（一场普通的战斗、一段对话）不推进；长施法的遭遇接管是例外，交还时合并，见上一条与 `docs/campaign-continuity.md` §4.5。事件到期只是提示——按剧情处置，处置结果（改数值、触发遭遇、改场景）由 DM 显式操作，程序不自动做任何事。需要按步速与地形换算行程耗时并推进整秒时钟时，使用 `talkdnd travel plan|commit`，详见 `docs/travel.md`。

## 补给、同调与休整台账（`talkdnd supplies` / `talkdnd downtime`）

队伍的口粮、饮水、弹药、消耗品、魔法物品同调槽位与休整期活动记在 `Saves/<slot>/supplies.yaml`（version 1，已纳入完整性校验与结构化检查点）：

| 命令 | 说明 |
|---|---|
| `supplies show [--json]` | 只读查看当前补给、同调与休整汇总（不创建文件） |
| `supplies set [--rations N] [--water N] [--ammo kind=N] [--consumable name=N]` | 直接设定对应存量（`--ammo` / `--consumable` 可重复） |
| `supplies use [--rations N] [--water N] [--ammo kind=N] [--consumable name=N]` | 扣减存量；任一项不足时原子拒绝（退出码 1，不写文件） |
| `supplies attune <角色> "<物品>" [--notes "..."]` / `unattune <角色> "<物品>"` | 登记或解除魔法物品同调，严格强制每名角色最多 3 个同调槽位 |
| `downtime list [--json]` | 列出全部休整/制作/研究项目及其进度与花费 |
| `downtime log <角色> <活动> "<目标>" --days N [--required M] [--gold G]` | 记录休整天数与金币花费；累计天数达到 `--required` 时自动标记完成 |
