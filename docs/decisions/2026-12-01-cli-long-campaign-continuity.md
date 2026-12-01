# CLI 最终版 · Linux 三会话长战役连续性实测（#427）

> 任务：[#427](https://github.com/ctrlshiftaltdel/TalkDND/issues/427)。依据 `docs/PLAN.md`「体验验收方向」与 [#406 审计](2026-12-01-cli-final-playability-audit.md) 的 A8「长战役连贯」，在 Linux 干净导出上跑一场原创合成 SRD 战役的三场连续会话，为「多会话记忆、世界事件、章节预算、等级 3+」四项各给 CLI 实测结论或明确缺口。
> 结论口径：一次合成战役、一个规则集（2014 SRD）、一个角色、三场会话。它证明的是「这条路径今天能走通到哪，哪里需要 DM」，**不能**推断长期游玩质量、其它规则集或发布覆盖率。所有内容为自创合成事实，不含任何版权文本、真实存档或私有材料。

## 1. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Debian GNU/Linux 13 (trixie)，x86_64，kernel `6.12.118+deb13-amd64` |
| 资源 | 8 vCPU / 11,866 MB；`/tmp` 与存档目录均为 `tmpfs`（5.6 G） |
| 执行方式 | 所有者已有 Linux 虚拟机，经 Proxmox `qm guest exec` 驱动；未安装任何软件包，未改系统配置 |
| 规则集 | `5e-srd`（2014 SRD 层）；`content check：0 error(s), 315 warning(s)`，与 #406 审计一致 |
| 程序来源 | `build-artifacts` 运行 [46615130539](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46615130539)（head `29dd848586af2191cd59068759d51f25b4dd4ed1`）的 `talkdnd-x86_64-unknown-linux-gnu`、`combat-sim-x86_64-unknown-linux-gnu` 制品 |
| 二进制校验 | `talkdnd` sha256 `9b9a3d189fa24140ac34e91eebc29c5f5b4260545d09288ecf02a9c60322eb7d`；`combat-sim` sha256 `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434`；两者 `--version` 均为 `1.8.0` |
| 游玩目录 | 同一 SHA 的 `git archive … LetsPlay` 导出（118 个跟踪文件），tar.gz sha256 `bfc47385a8f952d182c158754bf3b8e1257ea4fea34bd29ee51450e8dbc12a84`，二进制放入 `bin/` |

存档与运行日志留在隔离环境的临时目录，不提交、不进 Issue/PR。

## 2. 三场会话的进程模型

同一存档 `Saves/2026-12-01-01`，三场会话由三次独立进程树驱动，场间没有任何存活的 `talkdnd` 进程：

| 会话 | 开始（UTC） | 与上一场间隔 | 会话前/后存活 `talkdnd` 进程 |
|---|---|---|---|
| 1 | 2026-12-01T11:25:40Z | — | 0 / 0 |
| 2 | 2026-12-01T11:26:59Z | 79 s | 0 / 0 |
| 3 | 2026-12-01T11:28:22Z | 83 s | 0 / 0 |

每场以 `start --no-pdf2md` 接档，结束时 `check` 与 `start` 复核；场间间隔同时用于验证章节正典计数的时间边界（见 3.3）。

合成战役：Bram（human fighter 3，champion，acolyte；2014 SRD），偏离度 `scope 2 / ratio 20%`。合成专名全部自创（Thistlewick、Sister Mara、Odo、The Ashen Chain、Miller's Crossing、The Ashen Mill、Greyholt）。三章进度轨由 DM 手工写进 `progress.yaml` 的 `track:` 并 `integrity accept --reason` 留痕（见 3.3 的人工部分）。

## 3. A8 四项分项结果

### 3.1 多会话记忆（CLI 实测）

- 会话 1 写入 M-001/M-002（`player-confirmed`）与 M-003（`manual`，DM 用）。
- 会话 2、3 的 `start`「关键记忆」节都恢复出 **M-001、M-002**，内容与标签一致；`memory list` 只列这两条。
- 玩家视图不透出 M-003：`memory list`（默认）2 条，`memory list --all` 3 条并标 `［manual］`；`start` 的关键记忆节同样没有 M-003。
- 负向核对：`memory list --tag absent-tag` 返回 0 条；对从未登记的事实执行 `reveal check "The mill is haunted"` 返回 `NOT REVEALED`，即程序不会把 DM 口头叙述当成已持久化事实。

结论：关键记忆跨进程恢复，玩家/DM 视图分离符合契约 §4.2、§6.1。CLI 实测通过。

### 3.2 世界时间与跨场事件（CLI 实测）

| 会话 | `time show` | 事件 |
|---|---|---|
| 1 结束 | 3 Frost / dusk / elapsed 2 | EV-001（公开）、EV-002（`dm_only`）均 pending |
| 2 开始 | 3 Frost / dusk / elapsed 2（恢复一致） | — |
| 2 中 | 5 Frost / morning / elapsed 3 | `time event list`：EV-001 标「今天到期」；`--all` 才出现 `[DM] EV-002` |
| 2 末 | `time event done EV-001` | EV-001 → done |
| 3 开始 | 5 Frost / morning / elapsed 3（恢复一致） | EV-001 done；EV-002 仍 pending |
| 3 末 | 25 Frost / dawn / elapsed 23 | 玩家视图 1 条（待发生 0），`--all` 2 条 |

- 跨场事件：EV-001「Caravan reaches Greyholt」在会话 2 到期、置 done，会话 3 仍可查询且不再提示到期——写入结果跨进程保留。
- 玩家/DM 过滤：`time show` 的计数只统计玩家可见事件（3 末为「1 条，待发生 0」），`dm_only` 的 EV-002 只出现在 `--all`。
- 非阻断观察：会话 3 的 `start` 在「警告」节以 `cross-ref: 世界时间事件 EV-002 今日到期（due 5 Frost，pending）` 点名了一个 `dm_only` 事件的存在（无标题）。契约 §4.5 要求玩家不能从计数推断隐藏事件，而 `start` 摘要按 §2.5/§6 定位为 DM 与接档 agent 的读物；这是否算玩家可见面需要所有者裁定，本次只登记现象，不判缺陷。

结论：世界时间与跨场事件在后续会话实际恢复并可查询。CLI 实测通过。

### 3.3 章节偏离预算（CLI 实测 + DM 人工设定）

CLI 实测算术与拒绝（`original status` / `original add`）：

| 章节（队伍等级） | 本章正典 | 原创 | CLI 判定 |
|---|---|---|---|
| Ch1 The Granary Road（3） | 10（6 经验 + 4 揭示） | 2 → 16.7% | 第 3 项被拒：`本章原创预算已满…回到主线`（rc 1）；同章 `rare` 物品被拒：稀有度上限 `uncommon`（rc 1） |
| Ch2 The Toll Bridge（4） | 6（里程碑 1 + 2 经验 + 3 揭示） | 1 → 14.3% | 登记成功 |
| Ch3 The Ashen Mill（5） | 1 → 6（里程碑 1 + 3 揭示 + 2 经验） | 1 → 14.3% | 第 1 项在正典 1 时被提示 0 项可登记；补正典后登记成功；第 2 项被拒 `25%`（rc 1）；此时上限升为 `rare`，`rare` 物品被接受 |

- CLI 实测：章节取「低于/等于队伍等级的最后一段进度轨」，本章正典按「最近一次 major 里程碑起」重算，比例用整数算术判定，拒绝信息点名当前占比与上限——与 `LetsPlay/docs/deviation.md` §4 一致。
- DM 人工部分：本战役无出版冒险书，`track:`（3 章、期望等级 3/4/5）是 DM 手工写进 `progress.yaml` 的一行后经 `integrity accept --reason` 接受（M3.5 受审计手改）；章节切换本身由 `level-up --milestone` + 等级推进触发，不需要另写章节命令。
- 缺口：出版冒险模式下的章节来源（书/冒险进度轨）本次未验证（无版权书，按仓库政策不入库）。另一个已观察的时间粒度行为：正典计数以分钟为界，若里程碑与新章节记录落在同一分钟，之前的记录会被并入新章——首轮热身跑（未计入正式证据）在 60 秒内跨章时，会话 1 的 4 条揭示被算进 Ch2；正式跑用 >75 秒场间隔后 Ch1/Ch2/Ch3 计数干净分离。

结论：两章推进到第三章所需的预算核对由 CLI 完成并给出可判定的拒绝；章节身份来自 DM 维护的进度轨。CLI 实测通过，出版冒险轨未验证。

### 3.4 等级 3+ 角色连续性（CLI 实测 + 人工流程 + 未验证）

CLI 实测：

- 3 级角色跨三场保持：每场 `start` 的「队伍/当前状态」节都显示 `fighter 3 → 4 → 5`、`maxHP 28 → 36 → 44`、`AC 19`，`char bram` 与 `combat/party-state.yaml` 一致。
- `level-up bram --milestone --reason …` 两次：3→4（`HP 28 → 36`，`prof +2`，提示 ASI/专长由玩家选）、4→5（`HP 36 → 44`，`prof +3`，新增 `Extra Attack`）；XP 台账 `600 → 2700 → 6500 → 6700`。
- 派生证据：`snapshot diff 20261201-192541-end-of-session-1 current` 输出 `HP: bram 28 → 44`、`等级: bram 3 → 5`、`XP: bram 600 → 6700`、`资源: bram hit-dice 3/3 → 3/5`。
- 三场结束后的 `check` 均为 `integrity: OK`。

人工流程（CLI 明确交给 DM/玩家，不是缺口）：

- `level-up` 不改写角色卡散文（标题、特性、法术段），提示「update it with the player; then `combat-sim party sync`」。本次合成跑没有改散文，因此卡片散文仍是 3 级文本。
- 4 级与 5 级的 ASI/专长选择是玩家决定，本次未选。

未验证 / 缺口：

- 受保护的成长提交（schema 11 + D 协议）本次不可用：`start` 每场提示「存档 schema 10：… 成长身份未完成」；`migrate --dry-run` 列出两条 `--confirm-binding` 前像；`advancement identity-preview` 返回 `review_required`、`一致性未验证 · 可写性未验证`；`advancement submit` 要求 schema 11 且准入本地 Linux ext4，而本次存档为 schema 10、目录是 tmpfs。这与 #406 的 B2 与 #334 的平台证据一致，本报告不据此推断受保护提交已可用。
- 最小复验入口：在 ext4 的 Linux 上把该合成存档迁移到 schema 11，按 `migrate` 给出的两条 `--confirm-binding` 完成绑定，再跑 `advancement identity-preview` 与一次 `advancement submit`（预览摘要 → 提交 → `recover` 核对）。

结论：3 级以上的等级、HP、熟练与资源跨会话连续可用；成长叙事与 ASI 选择是人工流程；受保护提交通道本环境未验证。

## 4. 阻断与最小复验入口

| # | 现象 | 类型 | 最小复验入口 |
|---|---|---|---|
| 1 | 无出版冒险书时章节 `track:` 由 DM 手写并 `integrity accept` | DM 人工流程（政策允许，M3.5） | 放入一本授权的冒险书，用书自带进度轨重跑 `original status` 与章节切换 |
| 2 | 同分钟内的记录并入新章的正典计数 | CLI 行为（契约 §4 的近似规则） | 以 >60 秒间隔重跑章节里程碑与首条新章记录；或改用真实游玩节奏 |
| 3 | 受保护成长提交（schema 11 / ext4）未验证 | 未验证 | 见 3.4 的最小复验入口 |
| 4 | `start` 警告节点名 `dm_only` 事件存在 | 待所有者裁定 | 让一个 `dm_only` 事件到期后看 `start` 输出是否应过滤 |

以上均未阻断三场会话；没有出现崩溃、锁被占、`integrity` 未解释变化或需要重开存档的情况。

## 5. 未验证项（明确不计为通过）

- 只有一个规则集（2014 SRD）、一个职业、一个角色；2024 规则集与多角色队伍未跑。
- 三场会话都以探索与社交为主，没有跨会话的长时间战斗、长休资源消耗战或 `combat-sim` 接管。
- 没有测试进程被强杀（`kill -9`）、掉电或写入中断后的恢复；`checkpoint restore` 未执行（只用了 `snapshot`/`list`/`diff`）。
- 没有测试跨月/跨历法的日期标签、`time disable` 后再启用、或 `dm_only` 事件在玩家视图的边界。
- 一次模拟不足以推断长期游玩质量或 90% 体验覆盖率；A8 仍只是「有证据的窄路径」。

## 6. 取证命令与实际退出码（摘录）

所有命令在 `<play>` 内执行（`<play>` 为当次临时导出目录），`T=<play>/bin/talkdnd`。

| # | 命令（摘要） | 退出码 | 关键输出 |
|---|---|---|---|
| 1 | `T new --ruleset 5e-srd --scope 2 --ratio 20 --date 2026-12-01` | 0 | 创建 `Saves/2026-12-01-01`，偏离度锁定 |
| 2 | `T chargen …`（建卡序列，含 `set adventure "The Granary Road"`、`level 3`、`subclass champion`、`validate`、`sheet`、`confirm`） | 0（逐条） | `validate` 0 error / 1 warning（未命名军用武器）；`confirm` 写卡 |
| 3 | `T integrity accept --reason "synthetic campaign track and canon setup (DM, outside CLI)"` | 0 | 接受 DM 手写的 `track:` 与 `canon.md` |
| 4 | `T memory add …` ×3（2×`player-confirmed`、1×`manual`） | 0 | M-001…M-003 |
| 5 | `T time enable` / `time set` / `time advance --days 2` / `time event add` ×2 | 0 | 3 Frost、elapsed 2、EV-001/EV-002 |
| 6 | `T original add …`（2 项合法 + `rare` + 第 3 项） | 0 / 0 / **1** / **1** | 稀有度上限与本章预算两条拒绝 |
| 7 | `T checkpoint snapshot --reason end-of-session-1` | 0 | 检查点 `20261201-192541-end-of-session-1`（9 个文件） |
| 8 | `T start --no-pdf2md`（会话 1 末） | 0 | 关键记忆 M-001/M-002、世界时间 3 Frost、偏离度 16.7% |
| 9 | `T memory list` / `memory list --all` / `memory list --tag absent-tag`（会话 3） | 0 / 0 / 0 | 2 条 / 3 条含 manual / 0 条 |
| 10 | `T reveal check "The mill is haunted"` | 0 | `NOT REVEALED` |
| 11 | `T time event list` / `--all`（会话 2、3） | 0 / 0 | EV-001 今天到期→done；`[DM] EV-002` 只在 `--all` |
| 12 | `T level-up bram --milestone --reason …` ×2 | 0 / 0 | 3→4（HP 28→36，prof +2）、4→5（HP 36→44，prof +3，Extra Attack） |
| 13 | `T snapshot diff 20261201-192541-end-of-session-1 current` | 0 | HP 28→44、等级 3→5、XP 600→6700 |
| 14 | `T check`（每场末） | 0 | `integrity: OK`（三场一致） |
| 15 | `T migrate --dry-run`（副本） | 0 | 两条 `--confirm-binding` 前像 |
| 16 | `T advancement identity-preview`（副本） | 0 | `review_required`、一致性/可写性未验证 |

## 7. 范围与回退

- 本任务只新增本文件；不改代码、存档 schema、规则数据或发布配置，也不把合成存档、运行日志或产物提交进仓库。
- 回退方式：撤销本文件与对应 PR 即可，不涉及迁移或数据变更。
