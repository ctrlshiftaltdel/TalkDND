# CLI 最终版 · Linux 2024 SRD 双角色跨场次续档（#452）

> 任务：[#452](https://github.com/ctrlshiftaltdel/TalkDND/issues/452)。补 [#435](2026-12-02-cli-final-release-acceptance.md) 矩阵 S9 与 [#427](2026-12-01-cli-long-campaign-continuity.md) 都明确留空的「2024 多角色同战役续档」：在同一个 `5.5e-srd` 合成战役里建两名状态可区分的角色，让两人参加同一场战斗并产生可核对的状态变化，再由两个后续独立进程续档核对队伍、个人状态、世界时钟与公开记忆/事件，最后从战斗回到探索并做存档完整性检查，另做拒绝用例核对无串写。
> 口径：一个平台（Linux x86_64）、一个规则集（`5.5e-srd` / 2024 SRD）、一个原创合成档、两名 1 级 PC、一场 4 回合战斗、两次续档进程（另加一次最终完整性进程）。**不**推断 2014、其它平台、完整书 pack、真实存档、长期战役或崩溃恢复。角色、地名、记忆与事件全部为自创合成事实；不含版权文本、真实存档、DM 秘密或私有材料。
> 结论：两名 PC 的个人状态（HP、资源、装备、金钱）在战斗与两次独立进程续档后保持一致且互不串写；世界时钟（`3 Frost / morning / 600 s`）、公开记忆 M-001/M-002 与公开事件 EV-001 正常恢复，`dm_only` 的 M-003 与 EV-002 只在 DM 视图出现。战斗结束后回到探索、`check` 均为 `integrity: OK`。四条拒绝用例都以退出码 `1` 拒绝，六个状态文件 SHA-256 前后完全一致。观察到「同一存档第二次运行 `chargen` 建第二名 PC」的几处粗糙边界（见 §5），没有发现状态串写或存档损坏。

## 1. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Debian GNU/Linux 13，x86_64，kernel `6.12.118+deb13-amd64` |
| 资源 | 8 vCPU / 11,966 MB；`/tmp` 为 `tmpfs`（5.6 G）；隔离目录 `/tmp/452/`，未安装软件包、未改规则数据 |
| 执行方式 | 所有者已有的 Linux VM（Proxmox `mlxdebpc`，vm 110），经 `qm guest exec` 驱动；每次会话是一次独立的 `qm guest exec` 进程树，场间没有存活的 `talkdnd` 进程 |
| 主机时区 | VM 本地 `CST`（UTC+8）；下文的 UTC 时间由 `date -u` 取得 |
| 基线 | `main` = `b57b3828dea89fc56bda94ecd9d7ef6d80115723`（接单时 `origin/main`，与 Issue 记录的候选基线一致；本任务 Worktree 也基于该 SHA） |
| 制品 workflow | `build-artifacts` → [run 46824802589](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46824802589)，`head_sha` = `b57b3828…`，`status=completed`、`conclusion=success` |
| 制品 | `talkdnd-x86_64-unknown-linux-gnu`，12,838,008 B，SHA-256 `e7c2648e382fc451639f8d0d6ed550c83929042abee840bdce14ce280430e003`；`combat-sim-x86_64-unknown-linux-gnu`，7,560,208 B，SHA-256 `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434` |
| 版本 | `talkdnd 1.8.0`、`combat-sim 1.8.0`（`--version`，rc=0） |
| 干净导出 | `git archive --format=tar.gz -o letsplay-b57b3828.tar.gz b57b3828 LetsPlay`，1,710,372 B，SHA-256 `9e3d9f68c64688c526dea7d5af4c85b3d72b2149339bc7680b15229b611be27a`，144 个条目；书籍与存档目录只有 `README.md` |
| 规则数据自检 | `content check: 0 error(s), 347 warning(s)`（rc=0）；只记录计数，本报告不对 347 条 warning 做分类统计 |

获取与核对（本机）：

```bash
gh run download 46824802589 -n talkdnd-x86_64-unknown-linux-gnu -D dl/talkdnd
gh run download 46824802589 -n combat-sim-x86_64-unknown-linux-gnu -D dl/combat-sim
git rev-parse origin/main                              # b57b3828dea89fc56bda94ecd9d7ef6d80115723
git archive --format=tar.gz -o letsplay-b57b3828.tar.gz b57b3828 LetsPlay
sha256sum letsplay-b57b3828.tar.gz dl/talkdnd/talkdnd dl/combat-sim/combat-sim
```

VM 内重新计算哈希与上表一致，导出里的书籍/存档只有 README：

```text
e7c2648e…e003  talkdnd
6c0d9e2f…1434  combat-sim
9e3d9f68…6a4a  letsplay-b57b3828.tar.gz
entries: 144
book/save entries:
LetsPlay/Adventures/README.md
LetsPlay/Rules/2014/README.md
LetsPlay/Rules/2024/README.md
LetsPlay/Saves/README.md
```

## 2. AC-1：同战役双角色建档、同场战斗与两次独立续档

### 2.1 合成战役与两名角色

存档由 `talkdnd new --ruleset 5.5e-srd --scope 0 --date 2026-12-02` 创建为 `Saves/2026-12-02-01`（合成冒险名 `The Sunken Bell`，scope 0）。第二名 PC 通过在同一存档再次运行 `chargen` 建立（见 §5 的边界说明）。`chargen confirm` 后 `combat/campaign.yaml` 的 `party: [riva, sera]`、`ruleset: "5.5e-srd"`，`combat/party-state.yaml` 同时列出两人。

| 项 | Riva（PC1） | Sera（PC2） |
|---|---|---|
| 种族 / 职业 / 等级 | human / fighter 1 | human / cleric 1 |
| 属性 | `str 17 dex 14 con 14 int 10 wis 12 cha 8` | `str 12 dex 13 con 14 int 11 wis 17 cha 8` |
| HP / AC / 熟练 | 12 / 17 / +2 | 10 / 16 / +2 |
| 资源 | hit-dice 1/1、second-wind 2/2 | hit-dice 1/1、spell-slot-1 2/2 |
| 主要装备 | chain mail、greatsword、flail、8 javelins、shortbow、spear | chain shirt、shield、mace、holy symbol |
| 起始金币 | 18 gp（`chargen confirm` 自动写入） | 15 gp（`chargen confirm` 未写入；DM 按手册补记，见 §5-D1） |
| 建档校验 | `0 error(s), 1 warning(s)`（仅“冒险没有起始等级数据”） | `0 error(s), 3 warning(s)`（起始等级数据；cleric 无 Fighting Style） |

两名角色的 HP、AC、资源、装备与金币均不同，满足「状态可区分」。建档命令全部以 rc=0 记录；`chargen validate` 的 warning 不影响确认。

### 2.2 同一场战斗与可核对的状态变化

临时遭遇 `bell-fight`（`quick --foe guard:1 --distance 30 --seed 100`，SRD 5.2.1 Guard：AC 16 / HP 11），`init --seed 100` 后先攻顺序 Sera 20 → Guard 17 → Riva 15。四回合内的真实输出（均为 rc=0）：

```text
Sera cast sacred-flame Guard: Guard DEX save 1d20(5)+1=6 vs DC 13 FAIL
                               Guard takes 3 radiant (1d8(3)=3)          # Guard 11 → 8
Riva attack Guard javelin --dis: 1d20(13,2 dis->2)+5=7 vs AC 16 MISS
Guard move --to 1,0 / attack Sera spear: 1d20(9)+3=12 vs AC 16 MISS
Guard attack Sera spear --seed 13: 1d20(12)+3=15 vs AC 16 MISS
Riva use second-wind: spends 1 second-wind; regains 0 HP (already full)  # second-wind 2 → 1
Riva attack Guard greatsword --seed 5: 1d20(4)+5=9 vs AC 16 MISS
                                      Guard takes 3 slashing (graze)      # Guard 8 → 5
Sera cast bless Sera Riva --material "a holy symbol worth 5 gp":
                                      Sera spends 1 spell-slot-1         # slot 2 → 1
                                      Sera/Riva blessed, Sera concentrating
Guard attack Sera spear --seed 21: 1d20(17)+3=20 vs AC 16 HIT
                                   Sera takes 2 piercing (1d6(1)+1=2)     # Sera 10 → 8
                                   concentration save 10 vs DC 10 PASS
Riva attack Guard greatsword --seed 8: 1d20(8)+5+1d4(3)[blessed]=16 vs AC 16 HIT
                                      Guard takes 14 slashing (2d6(6,5)+3=14); Guard is dead
                                      Outcome: party wins
```

战斗结束后的 `status`：

```text
20 Sera party HP 8/10 AC 16 near (0,1) CONCENTRATING | resources: hit-dice 1/1, spell-slot-1 1/2
17 Guard enemy HP 0/11
15 Riva party HP 12/12 AC 17 | resources: hit-dice 1/1, second-wind 1/2
```

`encounter close --reason "Guard defeated; the brass bell key was recovered"` rc=0。两人的状态变化分别落在独立成员上：Sera 的 HP 与法术位、Riva 的 Second Wind；没有互相覆盖。

### 2.3 两个后续独立进程的续档核对

每次「会话」都是一次单独的 `qm guest exec`（独立进程树）；脚本在会话前后记录 `pgrep -c talkdnd`，两次都是 `0`。

| 会话 | 进程独立性 | 核对结果 |
|---|---|---|
| 会话 2 | 前后 `talkdnd` 进程 0 / 0 | `start --no-pdf2md` 摘要：Riva `HP 12/12, second-wind 1/2`；Sera `HP 8/10, spell-slot-1 1/2`；`3 Frost / morning / 已过 0.007 天`；关键记忆 M-001、M-002；`check` = `integrity: OK` |
| 会话 3 | 前后 `talkdnd` 进程 0 / 0 | `start` 摘要与上面一致（场景已由会话 2 更新为 `The Bell Tower Steps`）；`combat-sim party show` 与 `char riva` / `char sera` 回读同样的 HP/资源；`time show` = `3 Frost / morning / 已过秒数 600`；`memory list` 2 条、`--all` 3 条；`time event list` 1 条、`--all` 2 条；`check` = `integrity: OK` |
| 最终进程 | 前后 `talkdnd` 进程 0 / 0 | 补记 Sera 起始金币后再次 `check` = `integrity: OK`；`start` 摘要仍显示同一队伍状态、同一世界时钟与相同关键记忆 |

关键回读（真实输出；`party show` 在会话 3 带 `--campaign` 执行）：

```text
$ ./bin/combat-sim --campaign Saves/2026-12-02-01/combat/campaign.yaml party show
Riva `riva`: HP 12/12 | resources: hit-dice 1/1, second-wind 1/2 | conditions: -
Sera `sera`: HP 8/10 | resources: hit-dice 1/1, spell-slot-1 1/2 | conditions: -

$ ./bin/talkdnd char riva
Riva HP 12/12 | AC 17
$ ./bin/talkdnd char sera
Sera HP 8/10 | AC 16 | 法术位 1:1/2

$ ./bin/talkdnd time show
- 日期：3 Frost   - 时段：morning   - 已过天数：0.007   - 已过秒数：600   - 事件：1 条（待发生 1）

$ ./bin/talkdnd memory list
固定记忆（2 条；玩家可见的 player-confirmed 条目，`--all` 看 DM 视图）：
- M-001：The party recovered the brass bell key from under the mill wheel（标签：location:the-sunken-bell）
- M-002：Sister Mara asked the party to ring the bell at dawn（标签：npc:sister-mara）

$ ./bin/talkdnd memory list --all
固定记忆（3 条；DM 视图，含全部来源）：
- M-001 …［player-confirmed］
- M-002 …［player-confirmed］
- M-003：The bell's clapper is hidden in the mill pond（标签：location:mill-pond）［manual］

$ ./bin/talkdnd time event list
- EV-001：The caravan reaches Greyholt（到期：5 Frost；pending）
$ ./bin/talkdnd time event list --all
- EV-001：…（pending）
- [DM] EV-002：The bell tower opens at dawn（到期：4 Frost；pending）
```

结论：队伍成员、各自 HP/资源、世界时钟与公开记忆/事件都在两个独立进程里恢复；`dm_only` 的记忆与事件没有进入玩家视图。

### 2.4 自动保存与按手册执行的操作（分开记账）

| 类别 | 操作 | 结果 / 证据 |
|---|---|---|
| 自动保存 | `combat-sim` 的 `cast` / `attack` / `use` / `damage` 等战斗命令 | 每条命令后自动写回 `combat/party-state.yaml`；`status` 与续档摘要显示 Sera `10→8`、slot `2→1`，Riva second-wind `2→1` |
| 自动保存 | `talkdnd start --no-pdf2md` | 每次续档写 `Saves/<存档>/digest.md`；摘要含「当前状态（combat/party-state.yaml，战斗命令自动更新）」与「存档校验」 |
| 自动保存 | `talkdnd checkpoint snapshot --reason end-of-session-1` | 创建 `20261202-205236-end-of-session-1`（12 个文件），后续 `start` 的「最后检查点」可列出并显示「可用」 |
| 玩家/DM 按手册 | 建卡逐项选择（种族、职业、背景、属性、技能、装备、法术、性格） | 全部经 `chargen set` / `assign` / `asi` / `validate` / `sheet` / `confirm` 记录；玩家决定不由 DM 代做 |
| 玩家/DM 按手册 | `time advance --minutes 10` | 结算遭遇占用的世界时间：`已过 600 秒`（新增 600 秒） |
| 玩家/DM 按手册 | `memory add` ×3 | 2 条 `player-confirmed`、1 条 `manual`；玩家视图只显示前两条 |
| 玩家/DM 按手册 | `scene` / `log` / `check <角色> <技能> --dc` | 记录场景、会话日志与两次技能检定（Riva perception 22 vs DC 12 PASS；Sera religion 13 vs DC 10 PASS） |
| 玩家/DM 按手册 | `char sera gold add --gp 15` | 补记第二角色的起始金币（程序未自动发放，见 §5-D1），`loot show` 显示 `riva 18 gp / sera 15 gp` |

## 3. AC-2：拒绝用例、无串写与战斗回到探索

### 3.1 拒绝用例

在会话 3 中，先记录六个状态文件的 SHA-256，再执行四条无效操作，然后重新计算并 `diff`：

| 用例 | 命令 | 实际输出 | 退出码 |
|---|---|---|---|
| 无效角色（改 HP） | `char nobody damage 5` | ``error: no character `nobody`; known: Riva (riva), Sera (sera)`` | 1 |
| 无效角色（检定） | `check nobody perception --dc 10` | 同上 | 1 |
| 无效资源 | `char sera use spell-slot-9` | ``error: Sera has no resource `spell-slot-9` (have: hit-dice, spell-slot-1)`` | 1 |
| 已结束遭遇内的动作 | `combat-sim --campaign … --state bell-fight attack Riva Guard greatsword --seed 5` | `Error: this encounter is closed; create a new encounter to continue combat` | 1 |

拒绝前后六个文件的 SHA-256 **完全相同**（`diff -u` 输出为空，`state_diff_rc=0`）：

```text
8e54b709aad411ac28200ce53b90370514190589ded3944754ec4957a92ac865  combat/party-state.yaml
f20f2563949f35fd5712670cf360add728e70de74597f7d53180d3cfacd970de  sheets/riva.yaml
6f158573da8fc5664556d10d305b57410095a08da42b84fdfd7098c6dc11f68c  sheets/sera.yaml
1eca5878c58a8c0df6712a1694f0967030c3c7d58318d25138b3d70508899729  world-time.yaml
f0f83e0f2ac65a3e2b3affb0245e8a97b7db6f3b948aedffa91c9a921e435227  memory.yaml
3f7df1e57cbb16b44995c27e5b69944c21a0bfc3229066cc049c8d0d0420246f  progress.yaml
```

（`progress.yaml` 在上表之后因 §2.4 的 `scene` 与 Sera 金币补记再次写入，最终哈希为 `6703d5aa…9dbf`；这两次写入都有对应日志，`check` 仍为 OK。上表的比较窗口只覆盖四条拒绝用例本身。）

### 3.2 战斗结束、探索续接与完整性检查

- 战斗：`encounter close` rc=0；`status` 已不能再用该状态继续动作（§3.1 第 4 条）。
- 探索续接：会话 2 `scene "The Bell Tower Steps"`，会话 3 `scene "The Bell Tower Landing"`；两次都在战斗结束后正常写入，`known` 输出队伍为 Riva/Sera 两人。
- 完整性：会话 2、会话 3、最终进程各跑一次 `check`，三次都是 `integrity: OK — files match the last tool writes; value changes are all logged`（rc=0）。
- 检查点：`checkpoint snapshot` 成功；`start` 的「最后检查点」列出该 ID 并标「可用」，「较上次的变化：与最新检查点相比无变化」。

## 4. 证据矩阵（4.1 九字段）

完整九字段矩阵、`commit_sha` 与同 head 的项目 CI 运行发布在本 PR 评论；矩阵的 `commit_sha` 绑定该 PR 的最终 head。运行时证据来自 `build-artifacts` run 46824802589（源码 `b57b3828…`）的 Linux 制品与同 SHA 的 `LetsPlay` 导出；PR head 只在 `b57b3828` 之上新增本报告，不改变任何运行时行为。

## 5. 观察到的缺陷与边界

以下都是本次实测观察，未修改产品代码；是否立项由所有者/Master 决定。

- **D1（多角色建档的起始金币缺口）**：同一存档第二次运行 `chargen` 建第二名 PC 时，`chargen.json` 的 `gold_granted` 仍是第一名的 `true`，因此第二名 PC 的 `chargen confirm` 不发放起始金币。本次 Sera 的 15 gp 是 DM 按手册用 `char sera gold add` 补记的。影响：多角色建档时第二人及以后不会自动得到起始金币；不影响已有角色数据。最小复验：新建存档 → 建 PC1 并 confirm → 再跑 `chargen` 建 PC2 并 confirm → `loot show` 看 PC2 是否 0 gp。
- **D2（第二次 `chargen` 的状态复用）**：第二次运行 `chargen` 会复用同一份 `chargen.json`：确认状态、性格/理想/牵绊/缺点等字段沿用 PC1，直到逐项覆盖；`fighting-style` 也会沿用（本例为 cleric 设成 `none` 后产生两条 warning）；并且确认后再执行任何 `chargen set` 都会打印 `character creation complete`，同时仍会改写 `chargen.json`。影响：没有专用「新增 PC」入口，第二人的建档容易误带第一名文本与战斗风格。本次已逐项覆盖，未造成角色数据串写。
- **D3（观察，非缺陷判定）**：`talkdnd scene` / `known` 的「队伍」行显示角色卡的 HP（Riva 12、Sera 10），不是 `party-state.yaml` 的当前 HP（Sera 8）；当前 HP 只在 `start` 的「当前状态」、`combat-sim party show` 与 `char <角色>` 中体现。手册读者若把 `scene` 的 HP 当作当前值会误读。
- **D4（用法观察）**：在游玩根目录直接运行 `combat-sim party show` 会报 `party state needs a campaign manifest with state_dir`，需要 `--campaign Saves/<存档>/combat/campaign.yaml`；`docs/combat.md` 已给出清单变量用法，本次按该用法执行。

未测边界：只 Linux x86_64、只 2024 SRD、只 1 级两名 PC、只一场 4 回合战斗与两次续档；未测长休/短休后的资源恢复、多场连续战斗、`kill -9`/掉电/写中断恢复、schema 11 成长提交、FULL 书 pack、pdf2md 真实冒险、并发写入、DM 同伴（`controller: dm`）、2014 对照（见 #427）、以及超过两名角色的队伍。一次合成跑不能推断长期游玩质量或发布覆盖率。

## 6. 范围与回退

- 本任务只新增本文件；不改代码、存档 schema、规则数据、发布配置或玩家资料，也不把合成存档、运行日志或制品提交进仓库。
- 回退方式：撤销本文件与对应 PR 即可，不涉及迁移或数据变更。
