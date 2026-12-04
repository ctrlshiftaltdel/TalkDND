# CLI 最终版 · 实测 2014 SRD 推撞与动作预算（#443）

> 任务：[#443](https://github.com/ctrlshiftaltdel/TalkDND/issues/443)。补 [#406](2026-12-01-cli-final-playability-audit.md) A4 与 [#435](https://github.com/ctrlshiftaltdel/TalkDND/issues/435) 矩阵里“2014 推撞因动作预算用尽而未实测”的空白：用同一基线 SHA 的 Linux x86_64 `build-artifacts` 制品和干净游玩导出，在隔离的原创 2014 SRD 合成遭遇里，分别实测 `shove --mode away` 成功、`shove --mode knock-down` 成功、对抗失败，以及耗尽攻击动作预算后再推撞的拒绝与次回合恢复。
> 口径：一个平台（Linux x86_64）、一个规则集（5e SRD / `5e-srd`）、一个原创合成遭遇、一个 1 级战士 Riva 对 SRD 5.1 Guard。**不**推断 2024 规则、FULL 书 pack、其它平台、正式发布资产或长期战役。所有角色、场景与冒险名均为自创合成事实；不含版权文本、真实存档、DM 秘密或私有材料。
> 结论：2014 `contest` 路径的推开、击倒、对抗失败结果与日志一致；失败不改变目标位置或条件，但按 RAW 消耗本次攻击；动作预算耗尽后的再次推撞以退出码 `1` 拒绝，且状态文件字节不变、目标位置/条件/资源与掷骰日志均未变化；结束并推进到 Riva 的下一回合后，同一命令恢复正常并实际推开目标。未发现行为偏差。

## 1. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Debian GNU/Linux 13（trixie），x86_64，kernel `6.12.118+deb13-amd64` |
| 资源 | 8 vCPU / 11,966 MB；隔离目录 `/tmp/443/`，未安装软件包，未改系统配置 |
| 执行方式 | 所有者已有的 Linux 虚拟机，经 Proxmox `qm guest exec` 驱动；所有游玩命令在该 VM 内执行 |
| 基线 | `main` = `98693d297250ea4a85530fd8f503acb244033d76`（等于派发时的 `origin/main`，也是本任务 Worktree 的基线） |
| 制品来源 | `build-artifacts.yml` 在基线 SHA 上的运行 [46818826770](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46818826770)，`success`；`x86_64-unknown-linux-gnu` / `x86_64-pc-windows-msvc` / `aarch64-apple-darwin` 三个 job 全 `success` |
| Actions 制品 | `combat-sim-x86_64-unknown-linux-gnu`，3,010,725 B；`talkdnd-x86_64-unknown-linux-gnu`，5,118,427 B |
| 二进制 | `bin/combat-sim` 7,560,208 B，SHA-256 `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434`；`bin/talkdnd` 12,838,008 B，SHA-256 `e7c2648e382fc451639f8d0d6ed550c83929042abee840bdce14ce280430e003`；两者 `--version` 均为 `1.8.0` |
| 干净游玩导出 | 基线 SHA 的 `git archive ... LetsPlay`（只含跟踪文件，不含书、存档或本地缓存），1,710,391 B，SHA-256 `3cf7dc07c3ffb5ce173ca40adc91ba955f6203aa8863d1a7a1552977d98b5416`；解包后放入两个二进制 |

获取与核对（在隔离目录执行）：

```bash
gh run download 46818826770 -n combat-sim-x86_64-unknown-linux-gnu -D artifact/combat-sim
gh run download 46818826770 -n talkdnd-x86_64-unknown-linux-gnu -D artifact/talkdnd
sha256sum artifact/combat-sim/combat-sim artifact/talkdnd/talkdnd   # 与上表一致
git archive --format=tar.gz 98693d297250ea4a85530fd8f503acb244033d76 LetsPlay > letsplay-98693d29.tar.gz
```

VM 内：

```bash
mkdir -p /tmp/443/play && cd /tmp/443/play
tar -xzf /tmp/443/letsplay-98693d29.tar.gz
mkdir -p LetsPlay/bin && cp /tmp/443/combat-sim /tmp/443/talkdnd LetsPlay/bin/
chmod +x LetsPlay/bin/*
cd LetsPlay && ./bin/combat-sim --version && ./bin/talkdnd --version   # 1.8.0 / 1.8.0
```

规则与内容自检（`COMBAT_SIM_CAMPAIGN` 指向本存档的清单）：

```text
$ ./bin/combat-sim content check
content check: 0 error(s), 315 warning(s)
rc=0
```

315 条警告是 2014 SRD 法术数据既有的 upcast / metadata 提示，与推撞无关；本报告不改变规则数据。

## 2. AC-1：原创 2014 SRD 合成遭遇与两组独立成功状态

### 2.1 合成遭遇与角色

原创场景（`/tmp/443/fixture.yaml`，未入库）用 5×5 网格：左列 `n` 是 near 区，中间两列 `f` 是 far 区，右侧两列 `.` 是空地；Guard 放在 far 区的第一个空格 `(1,0)`，因此与 `(0,0)` 的 Riva 相邻 5 尺，且右侧还有可退的空格。

```yaml
scenes:
  - id: shove443-yard
    name: Shove 443 yard
    mode: grid
    light: bright
    grid:
      cell: 5
      legend:
        ".": {}
        "n": {zone: near}
        "f": {zone: far}
      rows:
        - "nff.."
        - "nff.."
        - "nff.."
        - "nff.."
        - "nff.."
encounters:
  - id: shove443
    name: Shove 443 synthetic encounter
    scene: shove443-yard
    party_zone: near
    members:
      - {creature: guard, count: 1, zone: far}
```

角色由 `talkdnd new --ruleset 5e-srd --scope 0` 与 `chargen` 生成并完成：人类 1 级战士 Riva，`str 16 dex 15 con 14 int 9 wis 13 cha 11 | HP 12 AC 12 prof +2`，技能 `athletics,perception`，战斗风格 `defense`，起始装备选 `gold`（100 gp），`chargen confirm` 后 `chargen status` 的全部选项为 `[x]`。因此 Riva 的运动是 `+3(Str)+2(熟练)=+5`。

目标为跟踪的 SRD 5.1 Guard（`LetsPlay/Rules/combat/2014/monsters/guard.yaml`）：AC 16、HP 11、Str 13（运动 `+1`）、Dex 12（特技 `+1`），未熟练这两项技能。

适用的 RAW 数据是 `LetsPlay/Rules/combat/2014/rules.yaml:15-18`：

```yaml
    shove:
      resolution: contest
      attacker_skill: athletics
      defender_skills: [athletics, acrobatics]
```

即 2014 推撞是攻击动作中的一次攻击，攻击者运动对抗目标运动或特技；引擎在 `tools/combat-sim/src/engine/actions.rs:546-620` 选择防御、在 `:618-619` 取得并消耗攻击动作槽，再由 `:621-631` 的 `contest` / `save` 分支结算。日志的 `PASS (defender wins ties)` 表示攻击者对抗成功、平局归防御方。玩家手册中的对应说明见 `LetsPlay/docs/combat-actions.md:10`、`:19-22`、`:40`。

### 2.2 推开成功（独立状态 `shove-away`）

```text
$ ./bin/combat-sim --adventure /tmp/443/fixture.yaml --state shove-away new --encounter shove443 --party riva
Created Shove 443 synthetic encounter with 2 combatants
rc=0
$ ./bin/combat-sim --state shove-away init --set "Riva=20" --set "Guard=1"
Round 1 - Riva's turn
rc=0
$ ./bin/combat-sim --state shove-away shove Riva Guard --mode away --seed 1
Guard chooses Athletics (+1) to defend
Riva Athletics contest: 1d20(17)+5=22 vs Guard Athletics contest: 1d20(20)+1=21 — PASS (defender wins ties)
Guard is moved to far
Riva pushes Guard 5 ft away
rc=0
```

| 核对项 | 推撞前 | 推撞后 |
|---|---|---|
| 实际骰值 | — | 攻击者 `1d20(17)+5=22`，防御者 `1d20(20)+1=21` |
| Guard 位置 | `(1,0)` | `(2,0)`（推开 5 尺） |
| Riva 条件 | none | none |
| Guard 条件 | none | none |
| Riva 资源 | hit-dice 1/1、second-wind 1/1 | 同值 |
| 状态文件 SHA-256 | `c5473c915b12debc3d79564ee079a34e2f2d8482618c9a0f2db8b4f4911aa9d0` | `af1f2807ec8a04cabf18c23d090fc8469ed903c3428df76689de88a021488bde` |

动作预算：这是 Riva 本回合第一次攻击动作，`begin_attack_slots` 分配 `1 + extra_attacks = 1` 个槽，本次推撞消耗该槽。动作槽以 `turn:attack-action:slot:<n>` 记在回合状态里；§3 的 `shove-budget2` 状态文件中实测可 grep 到 1 个 `"turn:attack-action:slot:1"` 标记。

### 2.3 击倒成功（独立状态 `shove-prone`）

```text
$ ./bin/combat-sim --adventure /tmp/443/fixture.yaml --state shove-prone new --encounter shove443 --party riva
rc=0
$ ./bin/combat-sim --state shove-prone init --set "Riva=20" --set "Guard=1"
rc=0
$ ./bin/combat-sim --state shove-prone shove Riva Guard --mode knock-down --seed 1
Guard chooses Athletics (+1) to defend
Riva Athletics contest: 1d20(17)+5=22 vs Guard Athletics contest: 1d20(20)+1=21 — PASS (defender wins ties)
Guard is now prone; source: Riva
Riva shoves Guard down: Guard is prone (shoved down by Riva)
rc=0
```

推撞后 `status`：Guard `HP 11/11 AC 16 far (1,0) | conditions: prone(permanent)`；位置不变（击倒不位移），Riva 条件与资源不变。状态文件 SHA-256 由 `00740722b102f37b1f252da7d2f1357b8e780e5ca031ea6116a7239bad523d5e` 变为 `779e962d15026d6922a5ba02a74826b5f43f88114f36bb75d18a0eb480767989`。`permanent` 表示该条件不会按回合自动过期，直到被明确移除或起身。

### 2.4 对抗失败（独立状态 `shove-fail`）

```text
$ ./bin/combat-sim --adventure /tmp/443/fixture.yaml --state shove-fail new --encounter shove443 --party riva
rc=0
$ ./bin/combat-sim --state shove-fail init --set "Riva=20" --set "Guard=1"
rc=0
$ ./bin/combat-sim --state shove-fail shove Riva Guard --mode away --seed 2
Guard chooses Athletics (+1) to defend
Riva Athletics contest: 1d20(2)+5=7 vs Guard Athletics contest: 1d20(6)+1=7 — FAIL (defender wins ties)
Riva fails to shove Guard; no effect
rc=0
```

| 核对项 | 失败后的实测 |
|---|---|
| 实际骰值 | 攻击者 `1d20(2)+5=7`，防御者 `1d20(6)+1=7`；平局归防御方，判定 `FAIL` |
| Guard 位置 | 仍为 `(1,0)`，未移动 |
| 双方条件 | Riva none；Guard none（未施加 prone） |
| Riva 资源 | hit-dice 1/1、second-wind 1/1（未额外扣资源） |
| 状态文件 SHA-256 | `7a3bb013df3d359bc995f581304512c8f4e6ea89b2e18c0521fa3d4ad373a8f7` → `12182c85c7eb2e8b4e962c4e940a754a78399f54f12874bdaa113e493305619c` |

失败仍按 RAW 消耗本次攻击：紧接着在同一回合再执行 `shove` 得到 `Error: 'Riva' has no Attack action attacks left this turn`，退出码 `1`，状态文件 SHA 保持 `12182c85...` 不变。这一点与“非法尝试不消耗攻击”不同：合法但失败的对抗会花掉那次攻击。

## 3. AC-2：耗尽预算后再推撞、拒绝副作用与次回合恢复

### 3.1 为什么用第二个 Guard

先用单 Guard 复现时，第一次成功推开会把 Guard 移到 10 尺外；同回合第二次 `shove` 会先因 `Guard is out of reach (10 ft; reach 5)` 被拒绝，无法单独观测预算门。为把“预算耗尽”与“目标仍在触及内”同时满足，本项改用同一场景的 2 个 Guard：`Guard 1` 在 `(1,0)`，`Guard 2` 在 `(2,0)` 占住推开方向，`shove --mode away` 对抗成功但强制移动被占位阻挡，目标留在原地且仍可再次尝试。

```yaml
members:
  - {creature: guard, count: 2, zone: far}
```

### 3.2 第一次推撞：成功但被占位阻挡，槽已消耗

```text
$ ./bin/combat-sim --adventure /tmp/443/fixture-budget.yaml --state shove-budget2 new --encounter shove443 --party riva
Created Shove 443 synthetic encounter with 3 combatants
rc=0
$ ./bin/combat-sim --state shove-budget2 init --set "Riva=20" --set "Guard 1=2" --set "Guard 2=1"
Round 1 - Riva's turn
rc=0
$ ./bin/combat-sim --state shove-budget2 shove Riva "Guard 1" --mode away --seed 1
Guard 1 chooses Athletics (+1) to defend
Riva Athletics contest: 1d20(17)+5=22 vs Guard 1 Athletics contest: 1d20(20)+1=21 — PASS (defender wins ties)
Guard 1 cannot be pushed further (blocked by a wall, occupied space or the scene boundary)
rc=0
```

| 核对项 | 第一次推撞前 | 第一次推撞后 |
|---|---|---|
| 实际骰值 | — | `1d20(17)+5=22` vs `1d20(20)+1=21`，`PASS` |
| 强制移动 | — | 被 `(2,0)` 的 Guard 2 占位阻挡，日志说明原因 |
| Guard 1 位置 / 条件 | `(1,0)` / none | `(1,0)` / none |
| Riva 资源 | hit-dice 1/1、second-wind 1/1 | 同值 |
| 状态文件 SHA-256 | `9d76dab1de043048d45ecbeb8ac660d6c3ba8185025f7f59273aba0ef53677b6` | `738f7f1c4cd43d6c7b0ce88bbd9767400fea036d705b48d4be7459bd6bd51c22` |
| `Saves/2026-12-02-01/rolls.log` 行数 | 36 | 37（新增 1 行，本次对抗） |

成功的对抗已消耗本回合唯一的攻击槽；目标因阻挡留在触及内，满足下一项的前置条件。

### 3.3 预算耗尽后再次推撞：明确拒绝且无副作用

```text
$ ./bin/combat-sim --state shove-budget2 shove Riva "Guard 1" --mode knock-down --seed 3
Error: `Riva` has no Attack action attacks left this turn
rc=1
```

| 核对项 | 拒绝前 | 拒绝后 |
|---|---|---|
| 退出码 | — | `1` |
| 错误信息 | — | `` `Riva` has no Attack action attacks left this turn `` |
| 状态文件 SHA-256 | `738f7f1c4cd43d6c7b0ce88bbd9767400fea036d705b48d4be7459bd6bd51c22` | 同值（字节不变） |
| `rolls.log` 行数 | 37 | 37（未新增掷骰） |
| Guard 1 位置 / 条件 | `(1,0)` / none | `(1,0)` / none |
| Guard 2 位置 / 条件 | `(2,0)` / none | `(2,0)` / none |
| Riva 条件 / 资源 | none；hit-dice 1/1、second-wind 1/1 | 同值 |

拒绝发生在任何掷骰与写盘之前：状态文件保持不变、没有新增日志行、没有重复扣资源，也没有把 `knock-down` 的 prone 条件写到 Guard 1。

### 3.4 次回合恢复

```text
$ ./bin/combat-sim --state shove-budget2 next
Round 1 - Guard 1's turn
rc=0
$ ./bin/combat-sim --state shove-budget2 next
Round 1 - Guard 2's turn
rc=0
$ ./bin/combat-sim --state shove-budget2 move "Guard 2" --to 3,0
Guard 2 moves far -> open (5 ft)
rc=0
$ ./bin/combat-sim --state shove-budget2 next
Round 2 - Riva's turn
rc=0
$ ./bin/combat-sim --state shove-budget2 shove Riva "Guard 1" --mode away --seed 3
Guard 1 chooses Athletics (+1) to defend
Riva Athletics contest: 1d20(13)+5=18 vs Guard 1 Athletics contest: 1d20(2)+1=3 — PASS (defender wins ties)
Guard 1 is moved to far
Riva pushes Guard 1 5 ft away
rc=0
```

`next` 到 Guard 2 的回合后把它移到 `(3,0)` 只是为了让推开方向空出来，不影响 Riva 的预算。回到 Riva 的 Round 2 后，同一个 `shove` 命令退出码 `0`，Guard 1 从 `(1,0)` 移到 `(2,0)`，条件仍为 none，Riva 资源仍为 hit-dice 1/1、second-wind 1/1；状态文件 SHA-256 由 `ca7497fe02c433e2b1921692130a7d26d706880fd706f065a3322bc90cda7b92` 变为 `b1c465739b865397a9ac37debd4232b11e90529220b0d18848a48dc6f4d06d1f`。

### 3.5 与 #410 的关系

[#410](https://github.com/ctrlshiftaltdel/TalkDND/issues/410)（PR #413，合并提交 `c821674b`）修的是 **2024** 的 `resolution: save` 分支：`tools/combat-sim/src/engine/actions.rs:621-631` 里把“目标豁免成功”反转为“推撞成功”。本任务的 `5e-srd` 走 `resolution: contest` 分支（`LetsPlay/Rules/combat/2014/rules.yaml:15-18`），既不经过那段 save 取反，也不证明 2024 的任何行为。2024 的回归证据仍以 #410 的 PR/测试为准；本报告不外推到 2024、FULL 或其它规则集。

## 4. AC-3：范围、检查与证据位置

- 本任务只新增本报告一个跟踪文件；没有修改 `tools/`、`LetsPlay/Rules/`、`scripts/`、`tests/`、workflow、发布配置或存档 schema。
- 合并门要求的项目检查（在本任务 Worktree 真实执行，命令与退出码）：

| 检查 | 命令 | 退出码 |
|---|---|---|
| 套件就绪 | `uv run --no-project python scripts/validate_kit.py --project-ready` | `0` |
| 套件 unittest | `uv run --no-project python -m unittest discover -s tests` | `0` |
| 版权泄漏 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- check-leaks` | `0` |
| 游玩目录自洽 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- check-letsplay` | `0` |

- 逐条验收的九字段证据矩阵、PR 的完整 head SHA 与对应 CI 运行发布在 PR 评论；矩阵 `commit_sha` 绑定该 PR 的最终 head。本文件不内嵌会随提交变化的 SHA。

## 5. 边界与未验证

- 只测 Linux x86_64 制品与 `5e-srd`（2014 SRD 数据）；未测 macOS、Windows、`5e-full` / `5.5e-*`、完整书 pack、真实冒险文本或发布归档。
- 只测 1 级战士（1 个攻击槽）；未测 `Extra Attack` 角色的多槽分配、剩余攻击与推撞混用，也未测 `--defense acrobatics` 显式指定路径（本组日志均为目标自动选择运动）。
- `shove --mode away` 的阻挡场景只覆盖“目标格被另一个生物占用”；墙体/场景边界只在日志文案层面出现，未单独构造。
- 遭遇、角色与冒险名均为原创合成内容；未使用任何版权书页、真实存档或 DM 秘密。VM 内临时目录与存档不进入仓库。
