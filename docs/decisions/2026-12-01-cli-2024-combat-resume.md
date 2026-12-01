# CLI 最终版 · Linux 2024 SRD 战斗待决反应的跨会话实测（#433）

> 任务：[#433](https://github.com/ctrlshiftaltdel/TalkDND/issues/433)。补 [#427](2026-12-01-cli-long-campaign-continuity.md) 的 2024 SRD 跨会话战斗盲区：在一份原创合成 `5.5e-srd` 存档上，把一场正常 CLI 战斗推进到「玩家反应待决」，退出进程后从同一存档恢复，核对回合、关联行动、骰值与资源，并分别验证明确确认、隔离副本中的明确放弃，以及重复确认被拒绝且不二次结算。
> 口径：一次合成交战、一个规则集（2024 SRD / `5.5e-srd`）、一个角色（玩家 sorcerer 1 级）、一个 Linux x86_64 环境。**不**推断其它规则集、其它平台、崩溃恢复或长期战役。所有内容为自创合成事实；不含版权文本、真实存档、DM 秘密或私有材料。
> 结论：2024 SRD 的 Shield 玩家反应在本环境可跨进程续档；确认与放弃都按玩家决定结算，旧 ID 再次确认被拒绝且状态不变。唯一额外边界是：待决命令绑定原始存档路径，普通路径副本会被拒绝，隔离副本需通过同路径绑定实现（见 §4.2）。

## 1. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Debian GNU/Linux 13 (trixie)，x86_64，kernel `6.12.118+deb13-amd64` |
| 资源 | 8 vCPU / 11,866 MB；`/tmp` 为 `tmpfs`（5.6 G） |
| 执行方式 | 所有者已有的 Linux 虚拟机，经 Proxmox `qm guest exec` 驱动；未安装任何软件包，未改系统配置 |
| 规则集 | `5.5e-srd`（2024 SRD 层）；`content check：0 error(s), 347 warning(s)` |
| 程序来源 | `build-artifacts` 运行 [46670892719](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46670892719)（`success`，head `25b100f88ed7fa4cf803fb6f1d98a65925625fd5`，2026-12-01T14:44:38Z）的 `talkdnd-x86_64-unknown-linux-gnu` 与 `combat-sim-x86_64-unknown-linux-gnu` 制品，用 `gh run download 46670892719 -n <artifact>` 取得 |
| 二进制校验 | `talkdnd` sha256 `a14fcce0cda93c344fa37afb9ddd8abf155ce77a5bc3d8646cc83c71e8da9e74`（12,838,272 B）；`combat-sim` sha256 `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434`（7,560,208 B）；两者 `--version` 均为 `1.8.0` |
| 干净导出 | `git archive 25b100f88ed7fa4cf803fb6f1d98a65925625fd5 LetsPlay`，118 个跟踪文件，tar sha256 `eb92a62d957c53c590832fe9a23a1fddc3e62608be58e0eb27753924720deaef`；二进制放入 `bin/` |
| 制品对应 CI | [46670892331](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46670892331)（`success`，head `25b100f8…`）：content、lint、deps、markup、kit-leaks、pdf2md ×3、test ×3，共 11 个 job 全部通过 |

本报告的验收证据矩阵以**证据 head** `25b100f88ed7fa4cf803fb6f1d98a65925625fd5` 记账；PR #434 的最终 head 与同 head CI 见 PR 评论。

存档、战斗状态与运行日志只留在隔离临时目录，不提交、不写入 Issue/PR。

## 2. 合成存档与交战设置

- 存档：`Saves/2026-12-02-01`，`talkdnd new --ruleset 5.5e-srd --scope 0 --date 2026-12-02`；偏离度 `scope 0`（只补空白）。
- 角色：Riva（`riva`），`human` / `sorcerer` 1 级 / `acolyte`；标准数组 `str 8 dex 14 con 13 int 10 wis 12 cha 15`，背景 `+2 cha / +1 int`，最终 `cha 17`；HP 7，AC 12；法术含 `shield` 与 `magic-missile`，法术位 `spell-slot-1 2/2`。`chargen validate` 为 `0 error(s), 1 warning(s)`（合成冒险名无起始等级数据，按 DM 指定 1 级）。
- 敌人：SRD 2024 `guard`（AC 16，HP 11，`spear +3`，`1d6+1`，触及 5 尺）。
- 交战：`combat-sim --state fight quick --foe guard:1 --distance 5 --seed 100`；`init --seed 100` 得 Guard 先攻 17、Riva 15，进入 **Round 1 - Guard's turn**。
- 触发：Guard 用 `attack Guard Riva spear --seed 3` 攻击。待决状态保存的 d20 为 **13**，攻击总值 `13+3=16`，命中 AC 12；Shield 的 `+5` 会把 AC 变为 17，因此确认与放弃会产生不同结果。

## 3. AC-1：待决反应与跨进程恢复

### 3.1 建立待决状态（进程树 A）

```sh
# <play> 为同一 SHA 的干净导出目录；CS=bin/combat-sim，T=bin/talkdnd
export COMBAT_SIM_CAMPAIGN="$PWD/Saves/2026-12-02-01/combat/campaign.yaml"
$T start --no-pdf2md                              # RC 0
$T check                                          # RC 0，integrity: OK
$CS --state fight quick --foe guard:1 --distance 5 --seed 100   # RC 0
$CS --state fight init --seed 100                 # RC 0；Guard 17，Riva 15，Round 1 - Guard's turn
$CS --state fight attack Guard Riva spear --seed 3 # RC 0，进入待决
```

`attack` 输出与 `status`：

```text
Riva can use Shield. Resolve with `reaction 0ab3ec8778046abe-1 take` or `reaction 0ab3ec8778046abe-1 pass`.

Round 1 - Guard's turn
> 17 Guard enemy HP 11/11 AC 16 far (2,0) | conditions: none | resources: none | saves: -
  15 Riva party HP 7/7 AC 12 near (0,0) | conditions: none | resources: hit-dice 1/1, innate-sorcery 2/2, spell-slot-1 2/2 | saves: 0S/0F
Riva can use Shield. Resolve with `reaction 0ab3ec8778046abe-1 take` or `reaction 0ab3ec8778046abe-1 pass`.
```

状态文件中的待决记录（摘要，不是存档正文）：

```json
"command": {"Attack": {"attacker": "Guard", "target": "Riva", "attack": "spear"}},
"seed": 3,
"rolls": [{"sides": 20, "value": 13}],
"window": {"id": "0ab3ec8778046abe-1", "who": "Riva", "reaction": "Shield", "rolls_used": 1}
```

待决状态文件 sha256：`1c3d37d9980966df3f6f1ca47118cbeba55abf8df89fa339582aa40732b44877`。

### 3.2 退出与重启（进程树 B）

每条 CLI 调用都是独立进程。phase 1 结束与 phase 2 开始时，`ps -eo pid,comm` 中 `talkdnd` / `combat-sim` 的进程数均为 **0**；没有常驻进程，也没有使用 `kill -9`（这是正常退出后的续档，不是崩溃恢复测试）。随后在同一 `<play>`、同一存档上重新进入：

```sh
$T start --no-pdf2md                 # RC 0；摘要仍为 Riva HP 7/7、spell-slot-1 2/2
$CS --state fight status --json      # RC 0；pending_reaction.id 仍为 0ab3ec8778046abe-1
```

重启前后待决状态文件 sha256 都是 `1c3d37d9980966df3f6f1ca47118cbeba55abf8df89fa339582aa40732b44877`——只读查询与 `start` 都没有改写待决状态。

### 3.3 复核结果

| 核对项 | 待决时 | 重启后 | 判定 |
|---|---|---|---|
| 回合 | Round 1，Guard 的回合（turn 0） | Round 1，Guard 的回合 | 一致 |
| 先攻 | Guard 17 / Riva 15 | 同上 | 一致 |
| 关联行动 | `Attack`：Guard → Riva，`spear` | 同一 `pending_command.command` | 一致 |
| 骰值 | `1d20(13)`，总值 16 vs AC 12 | 同一 `rolls[0] = {sides:20, value:13}` | 一致 |
| 可见资源 | HP 7/7，AC 12，`spell-slot-1 2/2`，待决 | 同上；待决未提前扣费 | 一致 |
| 待决 ID | `0ab3ec8778046abe-1` | 同 ID | 一致 |

**AC-1 通过。**

## 4. AC-2：明确确认、明确放弃与重复确认

### 4.1 玩家明确确认（take）

```sh
$CS --state fight reaction 0ab3ec8778046abe-1 take --seed 999   # RC 0
```

故意传 `--seed 999`，输出仍使用待决时保存的骰值：

```text
Guard attacks Riva with Spear: 1d20(13)+3=16 vs AC 12 HIT
Riva spends 1 spell-slot-1
Riva uses Shield (reaction)
Riva is now shielded; source: Riva
Guard now misses: 16 vs AC 12+5[shielded]=17 MISS
```

`status` 与 `party show`：

```text
15 Riva party HP 7/7 AC 17 near (0,0) | conditions: shielded(until Riva starts next turn) | resources: hit-dice 1/1, innate-sorcery 2/2, spell-slot-1 1/2 | saves: 0S/0F
Riva `riva`: HP 7/7 | resources: hit-dice 1/1, innate-sorcery 2/2, spell-slot-1 1/2 | conditions: -
```

- 骰值：沿用待决的 `13`，未接受新 seed。
- HP：`7/7`，Shield 把命中改为未命中，没有伤害。
- 资源：`spell-slot-1 2/2 → 1/2`；日志写明消耗 1 个法术位并 `uses Shield (reaction)`；其他资源不变。
- 回合：仍在 Round 1，Guard 的回合，没有推进。
- 确认后状态 sha256：`e9ca85725509bde2b53522307d21fe1fe3ec475fb805f5b2ed57b6e966620051`。

### 4.2 隔离副本中的明确放弃（pass）

待决命令绑定原始存档路径。第一次把整个游玩目录复制到新路径后直接 `reaction pass`，被明确拒绝：

```text
Error: use the same save or campaign context as the original combat command
RC=1
```

这是同存续语境校验，不是缺陷；它意味着不能靠“换个目录打开同一 pending 文件”绕过。因此隔离放弃使用**独立私有 mount namespace + bind mount**：副本数据在独立目录，探测进程里把副本绑定到原存档路径，原存档数据不被读写。

```sh
unshare -m --propagation private /bin/sh -c '
  mount --bind <copy> <play>
  cd <play>
  export COMBAT_SIM_CAMPAIGN="$PWD/Saves/2026-12-02-01/combat/campaign.yaml"
  bin/combat-sim --state fight reaction 0ab3ec8778046abe-1 pass
'
```

副本进入时仍是同一待决状态（sha256 `1c3d37…`，同 ID、同 `rolls[0]=13`）。放弃结果：

```text
Guard attacks Riva with Spear: 1d20(13)+3=16 vs AC 12 HIT
Riva takes 2 damage (2 piercing (1d6(1)+1=2))
```

```text
15 Riva party HP 5/7 AC 12 near (0,0) | conditions: none | resources: hit-dice 1/1, innate-sorcery 2/2, spell-slot-1 2/2 | saves: 0S/0F
Riva `riva`: HP 5/7 | resources: hit-dice 1/1, innate-sorcery 2/2, spell-slot-1 2/2 | conditions: -
```

- 骰值：仍使用待决的 `13`；伤害 `1d6(1)+1=2`。
- HP：`7/7 → 5/7`；没有 `shielded`。
- 资源：`spell-slot-1` 保持 `2/2`；日志没有 `uses Shield`。
- 反应是否保留：CLI `status` 不单独暴露 reaction 计数；可观察证据是未扣法术位、无 `shielded`、日志无 Shield。保留语义以 `LetsPlay/docs/combat-ready.md`「`pass` 保留这次尚未消耗的反应」为准，本条 CLI 证据不把它单独升级为已验证。
- 副本放弃后 sha256：`80449ee3de336f0667e445a8c9915ec088f4fca1bb73bfba4252cc0b02efbe14`；主存档在副本操作前后仍是 `e9ca857…`，证明隔离未触主存档。

### 4.3 重复确认被拒绝且不二次结算

在主存档与副本各自已结算后，用旧 ID 再执行：

| 操作 | 退出码 | 输出 | 状态 sha256 |
|---|---|---|---|
| 主存档：`reaction <ID> take` 第二次 | 1 | `Error: no player reaction is pending` | `e9ca857…`（不变） |
| 主存档：`reaction <ID> pass` | 1 | 同上 | `e9ca857…`（不变） |
| 副本：`reaction <ID> pass` 第二次 | 1 | 同上 | `80449ee…`（不变） |
| 副本：`reaction <ID> take` | 1 | 同上 | `80449ee…`（不变） |

旧 ID 不再进入任何结算路径；没有再扣法术位、没有再造成伤害、没有推进回合。

### 4.4 完整性检查

主存档与隔离副本在各自结算后都运行 `talkdnd check`：

```text
integrity: OK — files match the last tool writes; value changes are all logged
```

**AC-2 通过。**

## 5. 证据矩阵

矩阵 head SHA 为证据 head `25b100f88ed7fa4cf803fb6f1d98a65925625fd5`；PR #434 最终 head 与同 head CI 见 PR 评论。

| ac_id | method | expected | actual | status | environment | commit_sha | evidence_ref | notes |
|---|---|---|---|---|---|---|---|---|
| AC-1 | 从 `build-artifacts` 46670892719 下载 Linux 制品；`git archive 25b100f8 LetsPlay`；记录二进制与导出 tar 的 sha256 | 制品与跟踪文件均来自同一 main SHA | 制品 head `25b100f8…`；`talkdnd` `a14fcce0…`、`combat-sim` `6c0d9e2f…`、导出 tar `eb92a62d…`，118 个文件 | PASS | Linux x86_64 / Debian 13 | 25b100f88ed7fa4cf803fb6f1d98a65925625fd5 | 本文 §1 | 制品运行 `success`；CI 46670892331 的 12 个 job 全绿 |
| AC-1 | Guard 攻击触发 Shield 待决；退出进程树后在同一存档 `start` + `status --json` | 待决状态、回合、行动、骰值、资源可核对且不变 | 待决 ID `0ab3ec8778046abe-1`、Round 1 Guard 回合、`Attack` Guard→Riva spear、`1d20(13)`、HP 7/7、slot 2/2；重启前后状态 sha256 均为 `1c3d37d9…` | PASS | Linux x86_64 / 同存档 | 25b100f88ed7fa4cf803fb6f1d98a65925625fd5 | 本文 §3 | 进程数前后均为 0；未用 `kill -9` |
| AC-2 | `reaction <ID> take --seed 999`；核对日志、HP、资源、回合 | 玩家确认生效；沿用原骰值；只扣一次资源 | 日志 `1d20(13)+3=16`、`spends 1 spell-slot-1`、`Shield`、`16 vs 17 MISS`；HP 7/7、AC 17、slot 1/2；回合不变；sha256 `e9ca8572…` | PASS | Linux x86_64 / 主存档 | 25b100f88ed7fa4cf803fb6f1d98a65925625fd5 | 本文 §4.1 | 新 seed 999 未改变原骰值 |
| AC-2 | 隔离副本（私有 mount namespace + bind 到原路径）执行 `reaction <ID> pass` | 玩家放弃生效；资源不扣；主存档不受影响 | 日志 `1d20(13)+3=16 HIT`、`takes 2 damage (1d6(1)+1=2)`；HP 5/7、AC 12、slot 2/2、无 `shielded`；副本 sha256 `80449ee3…`；主存档仍 `e9ca8572…` | PASS | Linux x86_64 / 隔离副本 | 25b100f88ed7fa4cf803fb6f1d98a65925625fd5 | 本文 §4.2 | 普通路径副本被 `use the same save or campaign context` 拒绝（RC 1），故用同路径绑定 |
| AC-2 | 结算后再次用旧 ID take/pass；比较状态 hash | 可判定拒绝；状态不重复推进/扣费 | 四个旧 ID 调用均 RC 1 `no player reaction is pending`；主/副本 hash 分别保持 `e9ca8572…` / `80449ee3…` | PASS | Linux x86_64 / 主与副本 | 25b100f88ed7fa4cf803fb6f1d98a65925625fd5 | 本文 §4.3 | 无二次扣费或伤害 |
| AC-2 | 主存档与副本结算后各跑 `talkdnd check` | 完整性通过 | 两处均 `integrity: OK — files match the last tool writes; value changes are all logged` | PASS | Linux x86_64 | 25b100f88ed7fa4cf803fb6f1d98a65925625fd5 | 本文 §4.4 | — |
| AC-3 | `git diff --name-only` / PR changed files | 只新增本报告 | 仅 `docs/decisions/2026-12-01-cli-2024-combat-resume.md` | PASS | 任务 Worktree | 25b100f88ed7fa4cf803fb6f1d98a65925625fd5 | 本文 §8；PR #434 | 不改源码、规则数据、发布配置或其它报告 |
| AC-3 | 证据 head 的 CI 与制品 | 同 head CI 全绿 | `ci` 46670892331 `success`（11/11 job）；`build-artifacts` 46670892719 `success` | PASS | GitHub Actions | 25b100f88ed7fa4cf803fb6f1d98a65925625fd5 | 本文 §1；PR 评论 | PR #434 最终 head 的同 head CI 另记于 PR 评论 |

## 6. 能力边界、DM 决断与未验证项

**实测**：上述确认、放弃、重复确认、跨进程续档、状态 hash、`talkdnd check` 都是实际命令与真实输出。

**DM 决断 / 合成内容**：冒险名 `The Sunken Bell`、角色 Riva 的种族/职业/属性/法术选择、敌人 `guard` 与距离 5 尺都是本次合成设定；程序不替玩家做这些选择。反应 take/pass 是玩家决定。

**能力边界**：

- 待决反应绑定原始存档路径。普通路径副本会以 `RC 1` 拒绝（`use the same save or campaign context as the original combat command`）；本次用独立 mount namespace + bind 在副本上完成隔离放弃。若产品需要“任意新路径直接继续待决反应”，需要显式的路径迁移/重绑定入口；本次未实现、未验证。
- CLI `status` 不单独展示 reaction 剩余次数；take 的资源证据是日志与法术位，pass 的“反应保留”以文档语义为准，未单独升级为 CLI 已验证事实。
- 本次只触发 Shield 的 `on_hit_taken` 分支；未测魔法飞弹的 `on_targeted_spell`、借机攻击、Ready 动作或其它反应。

**未验证**：

- 其它规则集（2014 / FULL）、其它平台（Windows、macOS）、多角色队伍、多人并发。
- 崩溃、掉电、`kill -9`、写入中断后的恢复；本次是正常退出后的续档。
- 长期战役、跨章节连续性、真实玩家桌面节奏。
- 存档 schema 迁移、成长协议、复制到任意新路径后的重绑定。
- 一次合成交战不能推断整体游玩质量或发布覆盖率。

## 7. 取证命令与实际退出码（摘录）

所有命令在临时 Linux 导出目录 `<play>` 内执行；`T=bin/talkdnd`，`CS=bin/combat-sim`；`Saves/2026-12-02-01` 为合成存档。

| # | 命令（摘要） | 退出码 | 关键输出 |
|---|---|---|---|
| 1 | `gh run download 46670892719 -n talkdnd-x86_64-unknown-linux-gnu` / `-n combat-sim-…` | 0 | 解出两个 Linux 二进制；sha256 见 §1 |
| 2 | `git archive 25b100f8 LetsPlay` | 0 | 118 个跟踪文件；tar sha256 `eb92a62d…` |
| 3 | `T new --ruleset 5.5e-srd --scope 0 --date 2026-12-02` | 0 | 创建 `Saves/2026-12-02-01`，偏离度 `scope 0` |
| 4 | `T chargen …`（species/class/level/array/assign/background/asi/skills/languages/tools/class-equipment/background-equipment/spells/name/traits/…） | 0（逐条） | `validate`：`0 error(s), 1 warning(s)`；HP 7，AC 12 |
| 5 | `T chargen sheet --player …` / `T chargen confirm` | 0 / 0 | 写卡并确认；Riva `riva`，sorcerer 1 |
| 6 | `CS content check` | 0 | `0 error(s), 347 warning(s)` |
| 7 | `T start --no-pdf2md`（phase 1） | 0 | 接档摘要；party HP 7/7、slot 2/2 |
| 8 | `T check`（phase 1） | 0 | `integrity: OK` |
| 9 | `CS --state fight quick --foe guard:1 --distance 5 --seed 100` | 0 | 2 个战斗者 |
| 10 | `CS --state fight init --seed 100` | 0 | Guard 17、Riva 15；Round 1 Guard |
| 11 | `CS --state fight attack Guard Riva spear --seed 3` | 0 | Shield 待决；ID `0ab3ec8778046abe-1` |
| 12 | 待决状态 `sha256sum` | 0 | `1c3d37d9…` |
| 13 | `ps -eo pid,comm`（phase 1 末/phase 2 初） | 0 | `talkdnd` / `combat-sim` 进程数 0 |
| 14 | `T start --no-pdf2md`（phase 2） | 0 | 同存档摘要；party 仍 7/7、2/2 |
| 15 | `CS --state fight status --json`（重启后） | 0 | 同 ID、同 `rolls[0]=13`；状态 hash 不变 |
| 16 | `CS --state fight reaction 0ab3ec8778046abe-1 take --seed 999` | 0 | `1d20(13)+3=16 HIT`；`spends 1 spell-slot-1`；`Shield`；`16 vs 17 MISS` |
| 17 | `CS --state fight status` / `log --tail 12`（take 后） | 0 | HP 7/7、AC 17、slot 1/2、`shielded`；日志同 #16 |
| 18 | `CS --state fight reaction 0ab3ec8778046abe-1 take`（重复） | **1** | `no player reaction is pending`；hash 不变 |
| 19 | `CS --state fight reaction 0ab3ec8778046abe-1 pass`（重复） | **1** | 同上；hash 不变 |
| 20 | `CS --state fight reaction <ID> pass`（普通路径副本） | **1** | `use the same save or campaign context as the original combat command` |
| 21 | `unshare -m` + `mount --bind <copy> <play>` 后 `CS --state fight reaction <ID> pass` | 0 | `HIT`；`takes 2 damage (1d6(1)+1=2)`；HP 5/7、slot 2/2 |
| 22 | 副本重复 `pass` / `take` | **1** / **1** | `no player reaction is pending`；hash 不变 |
| 23 | `CS party show`（主存档 / 副本） | 0 / 0 | HP 7/7 slot 1/2 / HP 5/7 slot 2/2 |
| 24 | `T check`（主存档 / 副本） | 0 / 0 | 两处 `integrity: OK` |

## 8. 范围与回退

- 本任务只新增本文件；不改程序源码、规则数据、存档 schema、发布配置、`#427` / `#428` 报告或其它跟踪文件。
- 合成存档、战斗状态、运行日志、副本与取证日志都留在隔离临时目录，不提交、不入 Issue/PR/CI。
- 回退方式：撤销本文件与对应 PR 即可，不涉及迁移、数据删除或不可逆动作。
