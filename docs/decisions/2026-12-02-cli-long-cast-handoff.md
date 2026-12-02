# CLI 最终版 · 长施法跨探索与战斗交接实测（#439）

> 任务：[#439](https://github.com/ctrlshiftaltdel/TalkDND/issues/439)。补 [#406](2026-12-01-cli-final-playability-audit.md) 与验收草案里「长施法跨探索和战斗」缺的实测：用 `main` 同源 SHA 的 Linux x86_64 制品加干净跟踪文件导出，在隔离合成 SRD 档里走正常 CLI，核对一次长施法的探索进度、遭遇交接、战斗回合、重启恢复、完成与中断的资源边界。
> 口径：一次实测、一个平台（Linux x86_64）、一个规则集（5.5e SRD / `5.5e-srd`，即 2024 层）、一个实际支持的施法（Mending）。**不**推断 2014 层、其它平台、真实存档、并发、崩溃恢复或 DM 手动效果。全部内容为自创合成事实；不含版权文本、真实存档、DM 秘密或私有材料。
> 结论：已支持的长施法在同源 Linux 制品上完成全流程：探索 30 秒 → 战斗推进到 42/60 秒（第 2 回合、Guard 的回合）→ 战斗中重启 → 继续到 60/60 秒并完成 → 回到探索（战斗合计 5 回合）。施法 ID 全程一致、进度 60/60 秒且只计一次，世界时钟 60 秒没有双计；中断、提前完成、重复结算与「每次施法至多扣一次」都有可判定的负向结果。本次核对的两版手写层里唯一发布的分钟级长施法 Mending 是零耗槽戏法，因此另用明确标注的合成能力补了扣费支持案例；2014 层未实测。

## 1. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Debian GNU/Linux 13.8，x86_64，kernel `6.12.118+deb13-amd64` |
| 资源 | 8 vCPU / 11,966 MB；`/tmp` 为 `tmpfs`（5.6 G，可用约 4.9 G） |
| 执行方式 | 所有者已有的 Linux 虚拟机，经 Proxmox `qm guest exec` 驱动；隔离目录 `/tmp/439/`，未安装软件包，未改系统配置 |
| 基线 | `main` = `458431a8b4a6af2481831eea9b0be02a7c358831`（等于派发时的 `origin/main`） |
| 制品 workflow | `build-artifacts` → [run 46800041687](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46800041687)，`success`；head `458431a8…`；三个平台 job 全 `success` |
| 制品 | `talkdnd-x86_64-unknown-linux-gnu`（12,838,008 B，SHA-256 `e7c2648e382fc451639f8d0d6ed550c83929042abee840bdce14ce280430e003`）；`combat-sim-x86_64-unknown-linux-gnu`（7,560,208 B，SHA-256 `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434`） |
| 干净跟踪文件导出 | `git archive --format=tar.gz -o letsplay-458431a8.tar.gz HEAD LetsPlay NOTICE LICENSE`，1,712,916 B，SHA-256 `0eebb11f7296b7837c8286a444b52be7c7279dd07222bed8e5d1fd86f95cfb43`；含 116 个 tracked `LetsPlay/` 文件 + `NOTICE` + `LICENSE` |
| 版本 | `talkdnd 1.8.0`、`combat-sim 1.8.0`（两者 `--version`，rc=0） |

获取与组装：

```bash
gh run download 46800041687 -n talkdnd-x86_64-unknown-linux-gnu -D artifact/talkdnd
gh run download 46800041687 -n combat-sim-x86_64-unknown-linux-gnu -D artifact/combat-sim
git archive --format=tar.gz -o letsplay-458431a8.tar.gz HEAD LetsPlay NOTICE LICENSE
# 传入虚拟机后在 /tmp/439 解包：
mkdir -p pkg && tar -xzf letsplay-458431a8.tar.gz -C pkg
mkdir -p pkg/LetsPlay/bin && cp bin/talkdnd bin/combat-sim pkg/LetsPlay/bin/
```

制品与导出在虚拟机内重新 `sha256sum` 与上表一致；两个二进制可执行位为 `-rwxr-xr-x`。跟踪导出里的书与存档目录只有 README：

```bash
tar -tzf letsplay-458431a8.tar.gz | grep -E 'LetsPlay/(Saves|Rules/2014|Rules/2024|Adventures)/' | grep -v '/$'
# LetsPlay/Adventures/README.md
# LetsPlay/Rules/2014/README.md
# LetsPlay/Rules/2024/README.md
# LetsPlay/Saves/README.md
```

规则数据自检（2024 层，合成档加载的同一份内容）：

```bash
"$CS" --campaign "$SAVE/combat/campaign.yaml" content check
# content check: 0 error(s), 347 warning(s)   rc=0
```

本次只记录该次 `content check` 的实测计数（0 error / 347 warning），没有对该次输出做分类统计，因此不声明 347 条 warning 的构成。本次长施法使用的 Mending 来自 2024 手写层并带结构化元数据；warning 计数不参与长施法结论。

## 2. 被测路径与结算边界

### 2.1 规则集、法术与材料

- 规则集：`5.5e-srd`（存档 `ruleset` 决定加载 2024 层）。
- 法术：Mending（2024 手写层 `LetsPlay/Rules/combat/2024/spells.yaml`）。戏法、施法时间 1 分钟、V/S/M，材料文本为「two lodestones」。
- 材料：材料没有 `cost_gp`、不是消耗品，按声明制**不需要** `--material`，也不产生 `MATERIAL CONSUMED`。
- 资源：Mending 无 `cost`、无 `slot_level`；`world-time.yaml` 的施法配方记录为 `slot_level: null, cost: null`。因此在本次核对的两版手写层里，发布的分钟级长施法 Mending **本身零耗槽**，扣费另见 §4.3。

本次核对的两版手写层（`LetsPlay/Rules/combat/2014/spells.yaml`、`LetsPlay/Rules/combat/2024/spells.yaml`）里唯一带分钟/小时施法时间的结构化法术就是 Mending（`grep casting_time`：2014 与 2024 各 1 条 `{amount: 1, unit: minute}`），其余都是 1 action / bonus action / reaction。tracked SRD pack 只有自由文本、没有结构化 `spell` 元数据，不在这次结构化长施法核对范围内。这是「所选法术零耗槽」的事实来源，不是本次改动能改变的。

### 2.2 已执行入口

| 工具 | 命令 | 用途 |
|---|---|---|
| `talkdnd` | `time enable` / `time show` / `time advance --seconds N` | 世界时钟与投影 |
| `talkdnd` | `time casting start` / `status` / `enter` / `leave` / `finish` / `interrupt` | 长施法的登记、交接、结清与结算 |
| `talkdnd` | `check`、`integrity accept --reason` | 完整性清单与手改基线（仅合成夹具） |
| `combat-sim` | `quick` / `init` / `status` / `next` / `log` / `damage` / `party show` | 合成遭遇与战斗回合 |
| `combat-sim` | `long-cast continue` / `long-cast finish` | 战斗内每回合推进与完成 |
| `combat-sim` | `content check` | 规则数据自检 |

### 2.3 机器结算与 DM 手动效果

| 环节 | 机器结算 | DM 手动 |
|---|---|---|
| 进度 | 探索按秒推进；战斗每回合 `long-cast continue` 消耗动作并加 6 秒；`leave` 把战斗秒数结清进世界时钟 | 探索中的专注中断由 DM 判定后用 `time casting interrupt` 记录 |
| 资源 | `finish` 按配方扣一次资源，并把施法 ID 写入 `completed_casts` 收据 | 材料是否真实可用、库存与手部状态由 DM 裁定 |
| 法术效果 | 只记录 `MANUAL CONFIRMED` 并结束专注 | Mending 修好哪件物品、修复叙事由 DM 处理 |
| 完整性 | `talkdnd check` 对照清单与日志 | 手改角色卡后用 `integrity accept` 记原因 |

## 3. AC-1：探索 → 战斗交接、重启恢复与完成

命令前缀：`T=…/LetsPlay/bin/talkdnd`、`CS=…/LetsPlay/bin/combat-sim`、`SAVE=…/LetsPlay/Saves/2026-12-02-01`（合成档，角色 `riva`，2024 术士 1 级，已知 mending / fire bolt / light / prestidigitation / shield / magic-missile）。

### 3.1 探索阶段

```bash
"$T" time enable                       # rc=0
"$T" time casting start riva mending   # rc=0；长施法 92c2048bb774a8537793285d6c32eb93：riva 开始 mending（60 秒）
"$T" time casting status               # 92c2048b… riva mending 0/60 秒 casting   rc=0
"$T" time advance --seconds 30         # 世界时间：已过 30 秒（新增 30 秒）      rc=0
"$T" time casting status               # 92c2048b… riva mending 30/60 秒 casting  rc=0
"$T" time show                         # 已过秒数：30                            rc=0
```

### 3.2 遭遇接管与战斗回合

```bash
"$CS" --state s1 quick --foe guard:1                        # rc=0；Riva + Guard
"$CS" --state s1 init --set "Riva=20" --set "Guard=1"       # Round 1 - Riva's turn   rc=0
"$T" time casting enter s1                                  # 长施法进度已交接给遭遇   rc=0
"$T" time casting status                                    # 92c2048b… 30/60 秒 casting（同一 ID）
"$CS" --state s1 long-cast continue 92c2048b…               # 36 of 60 seconds        rc=0
"$CS" --state s1 next                                       # Round 1 - Guard's turn  rc=0
"$CS" --state s1 next                                       # Round 2 - Riva's turn   rc=0
"$CS" --state s1 long-cast continue 92c2048b…               # 42 of 60 seconds        rc=0
"$CS" --state s1 next                                       # Round 2 - Guard's turn  rc=0
"$T" time show                                              # 已过秒数：42（30 + 2 回合投影）
```

`combat-sim status` 显示 `Riva … CONCENTRATING | conditions: concentrating`；战斗日志逐回合记录 `continues … (36/42 of 60 seconds)`。

### 3.3 战斗中重启后的恢复与完成

顺序：探索推进 30 秒后交接；战斗推进到 42/60 秒（第 2 回合、Guard 的回合）时重启；重启后继续到 60/60 秒，在战斗中完成并返回探索（战斗合计 5 回合）。下面是重启后的独立 SSH 会话（新进程、新 shell）重新读取状态：

```bash
"$T" time casting status      # 92c2048b… riva mending 42/60 秒 casting   rc=0
"$CS" --state s1 status       # Round 2 - Guard's turn；Riva CONCENTRATING  rc=0
"$T" time show                # 已过秒数：42                             rc=0
# 第 3–5 回合各继续一次
"$CS" --state s1 long-cast continue 92c2048b…   # 48 → 54 → 60 of 60 seconds
"$T" time casting status      # 92c2048b… 60/60 秒 ready
"$T" time show                # 已过秒数：60（战斗回合投影）
"$CS" --state s1 long-cast finish 92c2048b… --confirm-manual
# Riva's concentration ends / MANUAL CONFIRMED: completed long casting `92c2048b…`   rc=0
"$T" time casting leave       # 长施法进度已回到探索，战斗计入 30 秒   rc=0
"$T" time casting status      # 92c2048b… riva mending 60/60 秒 completed   rc=0
"$T" time show                # 已过秒数：60（没有变成 90）
```

### 3.4 单一结算与不双计核对

| 核对项 | 实测 | 判定 |
|---|---|---|
| 施法 ID | 从 `start` 到 `completed` 始终是 `92c2048bb774a8537793285d6c32eb93` | 一致 |
| 进度 | 探索 30 + 战斗 5 回合 × 6 秒 = 60 秒；`elapsed_seconds: 60`，没有重复累加 | 不双计 |
| 世界时钟 | 交接中 `time show` 投影 42 → 60；`leave` 只把 30 秒战斗时间结清一次，最终 `elapsed_seconds: 60` | 不双计 |
| 结算收据 | `party-state.yaml` 的 `completed_casts` 只有 `92c2048b…` 一条 | 单次 |
| 重复完成 | 战斗内再次 `long-cast finish` → `Error: this encounter's long casting handoff is no longer active`，rc=1 | 拒绝 |
| 重复推进 | 战斗内再次 `long-cast continue` → 同一错误，rc=1 | 拒绝 |
| 探索重复完成 | `time casting finish … --confirm-manual` → `该长施法未完成持续时间，或已经结束`，rc=1 | 拒绝 |
| 重复中断 | `time casting interrupt …` → `该长施法已经结束`，rc=1 | 拒绝 |
| 完成后交接 | `time casting enter s1` → `there are no active long castings to hand off`，rc=1 | 拒绝 |
| 完整性 | `talkdnd check` → `integrity: OK — files match the last tool writes; value changes are all logged`，rc=0 | 通过 |
| 资源 | `combat-sim party show` → `spell-slot-1 2/2`（Mending 零耗槽） | 未扣，符合数据 |

## 4. AC-2：中断、提前完成、重复结算与扣费

三个独立合成档：`2026-12-02-02`（Nia，中断）、`2026-12-02-03`（Tova，完成）、`2026-12-02-04`（Sable，扣费支持案例）。三者都由 `talkdnd new --ruleset 5.5e-srd` 新建，互不共享状态。

### 4.1 中断夹具（`2026-12-02-02`）

探索中断：

```bash
"$T" --save 2026-12-02-02 time casting start nia mending   # ID c41e4174f40082ee733374783509f07e
"$T" --save 2026-12-02-02 time advance --seconds 20        # 20/60
"$T" --save 2026-12-02-02 time casting interrupt c41e…     # 长施法 … 已中断，未消耗法术资源   rc=0
"$T" --save 2026-12-02-02 time casting status              # 20/60 秒 interrupted
"$T" --save 2026-12-02-02 time casting finish c41e… --confirm-manual
# error: 该长施法未完成持续时间，或已经结束   rc=1
"$T" --save 2026-12-02-02 time casting interrupt c41e…
# error: 该长施法已经结束   rc=1
```

战斗内因专注失败中断：

```bash
"$T" --save 2026-12-02-02 time casting start nia mending   # ID 0da85bd4d36a9b76cdb08a1443ebaf17
"$T" --save 2026-12-02-02 time advance --seconds 10        # 10/60
"$CS" --state i1 quick --foe guard:1 && "$CS" --state i1 init --set "Nia=20" --set "Guard=1"
"$T" --save 2026-12-02-02 time casting enter i1            # rc=0
"$CS" --state i1 long-cast continue 0da8…                  # 16 of 60 seconds
"$CS" --state i1 next && "$CS" --state i1 next             # Round 2 - Nia's turn
"$CS" --seed 2 --state i1 damage Nia 1
# Nia concentration save: 1d20(2)+3=5 vs DC 10 FAIL
# Nia's long casting is interrupted without spending its slot
"$T" --save 2026-12-02-02 time casting status              # 0da8… 16/60 秒 interrupted
"$T" --save 2026-12-02-02 time casting leave               # 战斗计入 6 秒   rc=0
"$T" --save 2026-12-02-02 time show                        # 已过秒数：36（20 + 10 + 6）
"$CS" --campaign …/2026-12-02-02/combat/campaign.yaml party show
# spell-slot-1 2/2 —— 中断没有消耗资源
```

`--seed 2` 只用于让这次专注豁免可复现地失败；引擎日志本身记录了 `1d20(2)+3=5 vs DC 10 FAIL`，不是手工改状态。

中断后重试从零开始（同一夹具，先恢复倒地角色）：

```bash
"$CS" --campaign …/2026-12-02-02/combat/campaign.yaml party set-hp nia 7   # rc=0
"$T" --save 2026-12-02-02 time casting start nia mending   # 新 ID 42e5b4c15d5859cee89b94fca84d0026
"$T" --save 2026-12-02-02 time casting status              # 42e5… 0/60 秒 casting（旧 ID 仍是 interrupted）
```

附带观察：Nia 在 0 HP 时 `time casting start` 以 `施法者无法开始长施法`、rc=1 拒绝，恢复 HP 后才允许重试。

### 4.2 完成夹具（`2026-12-02-03`）

```bash
"$T" --save 2026-12-02-03 time casting start tova mending   # ID 41e0a19582d78a2c8a78d6c549014ccf
"$T" --save 2026-12-02-03 time advance --seconds 30        # 30/60
"$T" --save 2026-12-02-03 time casting finish 41e0… --confirm-manual
# error: 该长施法未完成持续时间，或已经结束   rc=1（提前完成被拒，状态仍是 30/60 casting）
"$T" --save 2026-12-02-03 time advance --seconds 30        # 60/60 ready
"$T" --save 2026-12-02-03 time casting finish 41e0…
# error: 先用 --confirm-manual 确认由 DM 结算法术效果   rc=1（状态仍是 ready，未扣资源）
"$T" --save 2026-12-02-03 time casting finish 41e0… --confirm-manual
# MANUAL CONFIRMED：长施法 41e0… 完成   rc=0
"$T" --save 2026-12-02-03 time casting status              # 60/60 秒 completed
"$T" --save 2026-12-02-03 time casting finish 41e0… --confirm-manual
# error: 该长施法未完成持续时间，或已经结束   rc=1（重复结算被拒）
"$T" --save 2026-12-02-03 time casting interrupt 41e0…     # error: 该长施法已经结束   rc=1
```

结果：世界时钟 `elapsed_seconds: 60`；`completed_casts` 只有 `41e0a195…`；`spell-slot-1 2/2`（Mending 零耗槽）；`talkdnd check` rc=0。随后 `start` 得到新 ID `a24538925f630cb6408373d1f406a92e`（0/60），`interrupt` 后状态为 interrupted，证明重试不是复用旧 ID。

### 4.3 扣费支持案例（`2026-12-02-04`，明确标注为合成能力）

本次核对的两版手写层里，发布的分钟级法术只有零耗槽的 Mending，无法直接证明扣费路径。为了不让「至多扣费一次」只停留在空话，本夹具在合成角色卡里加了一条**明确标注为合成**的内联能力 `synthetic-slow-mend`（1 分钟施法、`cost: {resource: spell-slot-1, amount: 1}`），只用于验证引擎的扣费与幂等路径，**不是**规则数据或已发布法术：

```yaml
  - id: synthetic-slow-mend
    name: "Synthetic Slow Mend"
    activation: action
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    range: 5
    target: {type: self}
    spell:
      level: 1
      school: transmutation
      casting_time: {amount: 1, unit: minute}
      components: {verbal: true}
      ritual: false
      classes: [sorcerer]
      range_text: Touch
      duration_text: Instantaneous
```

手改后按文档用 `integrity accept` 记原因（`accepted 1 file change(s)`），`talkdnd check` 恢复 rc=0。然后：

```bash
"$T" --save 2026-12-02-04 time casting start sable synthetic-slow-mend   # ID a7b2da32034265369b93a4f6c53e5ba1
"$T" --save 2026-12-02-04 time advance --seconds 60                      # 60/60 ready
"$T" --save 2026-12-02-04 time casting finish a7b2… --confirm-manual     # rc=0
"$CS" --campaign …/2026-12-02-04/combat/campaign.yaml party show
# spell-slot-1 1/2 —— 完成时恰好扣 1 格
"$T" --save 2026-12-02-04 time casting finish a7b2… --confirm-manual
# error: 该长施法未完成持续时间，或已经结束   rc=1（重复结算不再扣费）
"$CS" … party show                                                        # 仍是 1/2
# 第二次施法（新 ID daacfcc9dd9d57a4c6655fa284a52c4a）完成 → 0/2
"$T" --save 2026-12-02-04 time casting start sable synthetic-slow-mend
# error: 施法者缺少该法术所需的资源   rc=1（第三次被资源检查拒绝）
```

`party-state.yaml` 的 `completed_casts` 恰好有两条（每次施法一条），`world-time.yaml` 的两条配方都记录 `slot_level: 1` 与 `cost: {resource: spell-slot-1, amount: 1}`，`elapsed_seconds` 各 60。结论：每次完成扣一次、同一 ID 重复结算不再扣、资源不足时开始即拒绝。

### 4.4 零耗槽说明

- 本次核对的两版手写层里，发布的分钟级长施法 Mending 是戏法，配方 `slot_level: null, cost: null`；本次实测中它完成前后 `spell-slot-1` 都是 `2/2`。
- 「确认后至多扣费一次」在本次核对的发布数据上只能验证到「零耗槽没有可重复扣除的资源」；扣费路径由 §4.3 的合成能力补证，并明确标注为合成夹具，不冒充规则法术。
- 没有把 2014 层或任何未实测规则集写成通过。

## 5. AC-3：范围、检查与 CI

- 变更范围：本文件一个新增文件（`docs/decisions/2026-12-02-cli-long-cast-handoff.md`）；不改源码、规则数据、workflow、发布配置、真实存档或私有材料。
- 基线同步：PR 分支已普通合并最新 `origin/main`（`741af8ee`，其中 #437 的增量只有 `docs/decisions/2026-12-02-cli-linux-release-rehearsal.md` 一个新增文件）；本 PR 相对 main 的 Diff 仍只有本报告，实测制品保持 `build-artifacts` run 46800041687 / 源码 `458431a8…` 不变。
- 回退：撤销本文件即可；没有运行时或数据迁移副作用。
- 本文件里的命令都在同一 Debian 13.8 虚拟机内真实执行，退出码见各节；制品与导出哈希见 §1。
- 九字段证据矩阵与当前 PR head 的 CI 运行记录发布在本 PR 评论；矩阵 `commit_sha` 绑定该 head。运行时证据使用的是 `build-artifacts` run 46800041687（源码 `458431a8…`）的制品，PR head 只在其上增加本报告，不改变任何运行时行为。

## 6. 边界与未验证

- 未实测 2014 层（`5e-srd`）、Windows / macOS 制品、真实存档、完整书 pack、PDF 转换、并发或崩溃恢复；这些不因本次实测而被声明通过。
- DM 手动效果（Mending 修哪件物品、探索中的专注裁定）不在程序断言范围内，本次只验证到 `--confirm-manual` 的确认与日志。
- `--seed` 是测试用参数，只用于让一次专注豁免可复现；正式游玩不依赖它。
- 观察到的非缺陷行为：合成档 `2026-12-02-03` 没有遭遇文件时，`time casting enter c1` 先报 `inspect the casting encounter: No such file`（rc=1），而不是「没有活动长施法」；两种情况下都拒绝且不改状态。`combat-sim party …` 需要 `--campaign` 才能定位 party-state（否则 rc=1 并提示），与长施法无关。
- 本次没有新增任何产品行为、规则支持或用户决定，因此不触发章程 Decision Log 更新。
