# CLI 最终版 · Linux 两版 SRD 的 Cure Wounds 治疗、非法请求与短休长休闭环（#456）

> 任务：[#456](https://github.com/ctrlshiftaltdel/TalkDND/issues/456)。补 [#435](2026-12-02-cli-final-release-acceptance.md) R2 留白的既有治疗法术运行证据：在同一 `main` SHA 的 Linux x86_64 制品与干净导出上，为 2014 与 2024 SRD 各建一个独立合成遭遇，用当前已支持的 Cure Wounds 治疗受伤同伴，记录掷骰、加值、HP 上限、行动与法术位消耗；再实测缺槽与其他明确非法的治疗请求，并核对短休、长休经正常入口对法术位与同伴状态的实际影响，最后由新进程回读。
> 口径：一个平台（Linux x86_64）、两个规则集（`5e-srd` / `5.5e-srd`）、两个互不相干的原创合成档、各两名 1 级 PC、2014 一场与 2024 两场临时遭遇（第二场只用于核对动作预算）、各一组拒绝用例、各一次短休与长休、各一次新进程回读。报告中的数据全部来自所有者授权 Linux 测试机上的一次独立重测；先前在其它环境跑出的结果已作废，不作为验收证据。**不**推断其它平台、FULL 书 pack、真实存档、高环升环、其它职业或 DM 同伴，也不把「Cure Wounds 能治」外推为「治疗资源闭环已全覆盖」。角色、冒险名与性格全部为自创合成事实；不含版权文本、真实存档、DM 秘密或私有材料。
> 结论：两版都按各自的规则层结算 Cure Wounds（2014 `1d8+调整值` 且叠加 Life 领域 Disciple of Life，2024 `2d8+调整值` 不叠加），HP 都被正确夹在上限；法术位按环扣除并写进 `party-state.yaml`。八条非法治疗请求（非施法者回合、同回合第二个动作法术、2024 同回合第二个用槽法术、两版各两条缺槽路径）全部以退出码 1 拒绝，且**逐例**核对了拒绝前后的战斗状态文件 SHA-256、日志行数、目标 HP 与施法者法术位，四组前后完全一致。短休**消耗** 1 个生命骰换回 HP，既不消耗也不恢复法术位；长休把 HP、生命骰与法术位都恢复到上限；两个休息入口（`combat-sim party rest` 与 `talkdnd char … rest`）的资源变化逐项列出；新进程读回与退出前一致。另记录 6 项观察（其中 1 项为文档与实际的落差：`char … rest short` 自称 `rolls logged`，但生命骰掷骰只进会话日志、不进 `rolls.log`），均未修改产品代码。

## 1. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Ubuntu 22.04.5 LTS，x86_64，kernel `5.15.0-191-generic`，glibc 2.35 |
| 资源 | 2 vCPU；根分区余量 27 GB；临时工作目录内未安装软件包、未改系统配置与规则数据 |
| 执行方式 | 在所有者授权的 Linux 测试机上直接运行官方制品；每条命令的退出码与输出逐条记录，回读在独立进程中进行（`pgrep -c talkdnd` 前后均为 `0`） |
| 动态链接器提示 | 制品的符号表把 `GLIBC_2.39` 记为 **WEAK** 版本依赖，测试机 glibc 为 2.35，因此加载器在每次启动时打印一行 `weak version 'GLIBC_2.39' not found`；下文引用产品输出时已单独剔除该加载器行。这一条属于环境事实，不是产品行为 |
| 制品 / 导出基线 | `main` = `b57b3828dea89fc56bda94ecd9d7ef6d80115723`。制品与干净导出取自**同一** SHA，二者成对使用，不混用其它 SHA 的二进制或规则数据 |
| 制品 workflow | `build-artifacts` → [run 46824802589](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46824802589)，`head_sha` = `b57b3828…`，`status=completed`、`conclusion=success` |
| 制品 | `talkdnd-x86_64-unknown-linux-gnu`，12,838,008 B，SHA-256 `e7c2648e382fc451639f8d0d6ed550c83929042abee840bdce14ce280430e003`；`combat-sim-x86_64-unknown-linux-gnu`，7,560,208 B，SHA-256 `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434` |
| 版本 | `talkdnd 1.8.0`、`combat-sim 1.8.0`（`--version`，rc=0） |
| 干净导出 | `git archive --format=tar.gz -o letsplay-b57b3828.tar.gz b57b3828 LetsPlay`，1,710,372 B，SHA-256 `9e3d9f68c64688c526dea7d5af4c85b3d72b2149339bc7680b15229b611be27a`，144 个条目；书籍与存档目录只有 `README.md` |
| 规则数据自检 | 2014：`content check: 0 error(s), 315 warning(s)`（rc=0）；2024：`0 error(s), 347 warning(s)`（rc=0）；本报告只记录计数，不分类统计 warning |

获取与核对（逐条真实执行）：

```bash
gh run view 46824802589 --json headSha,status,conclusion   # b57b3828…, completed, success
gh run download 46824802589 -n talkdnd-x86_64-unknown-linux-gnu -D dl/talkdnd
gh run download 46824802589 -n combat-sim-x86_64-unknown-linux-gnu -D dl/combat-sim
git archive --format=tar.gz -o letsplay-b57b3828.tar.gz b57b3828 LetsPlay
sha256sum dl/talkdnd/talkdnd dl/combat-sim/combat-sim letsplay-b57b3828.tar.gz
```

测试机上重新计算哈希与上表一致；导出里 `Adventures/`、`Rules/2014/`、`Rules/2024/`、`Saves/` 都只有 `README.md`：

```text
e7c2648e…e003  talkdnd
6c0d9e2f…1434  combat-sim
9e3d9f68…6a27  letsplay-b57b3828.tar.gz
```

### 1.1 证据重采说明（本轮退回续修）

- 本轮按 Master 退回意见重采 AC-2 证据：从 GitHub 重新下载同一 `build-artifacts` 运行的制品，三个哈希与上表逐字节一致；用同一 `git archive` 导出重建游玩目录（`LetsPlay/.talkdnd-root` 标记在，`bin/` 内为本轮放入的两个二进制，哈希同上），再按固定顺序重跑建档、治疗、拒绝、休息与回读。合成档从 `new` 起重建，运行前 `combat/` 下没有任何状态文件，因此本轮没有手工改文件或删状态文件——两次 `talkdnd check` 都是 `integrity: OK`。
- 分支已合入最新 `origin/main`（`f88f10aa`）。自制品基线 `b57b3828` 以来，`tools/combat-sim/src` 与 `LetsPlay/Rules` **无任何变更**，`tools/talkdnd/src` 只有 `chargen.rs`（建卡起始武器命名提示）变化；本报告的治疗、休息与回读证据走的是 `combat-sim` 引擎与 `talkdnd` 的 party / rest 路径，不涉及该文件。`git diff --stat b57b3828..origin/main -- tools/combat-sim/src tools/talkdnd/src LetsPlay/Rules/combat` 只列出 `tools/talkdnd/src/chargen.rs`。

两个存档由 `new` 建在同一个干净导出里，互不相干：

```bash
./bin/talkdnd new --ruleset 5e-srd   --scope 0 --date 2026-11-30   # → Saves/2026-11-30-01（2014）
./bin/talkdnd new --ruleset 5.5e-srd --scope 0 --date 2026-12-01   # → Saves/2026-12-01-01（2024）
```

清单里的实际规则层：`ruleset: "5e-srd"` 与 `ruleset: "5.5e-srd"`；`talkdnd start` 的接档摘要分别打印「**5e SRD**（2014；引擎只读 `Rules/2014/`…）」与「**5.5e SRD**（2024；…`Rules/2024/`）」。

## 2. AC-1：两版独立合成遭遇与 Cure Wounds

### 2.1 两名角色（每档各两名 1 级 PC）

| 项 | 2014 档 | 2024 档 |
|---|---|---|
| 施法者 | Mira：human cleric（life）1 | Nell：human cleric 1 |
| 属性 | `str 13 dex 14 con 15 int 11 wis 16 cha 9` | `str 12 dex 13 con 15 int 10 wis 17 cha 9` |
| HP / AC / 熟练 | 10 / 18 / +2 | 10 / 16 / +2 |
| 资源 | hit-dice 1/1、spell-slot-1 2/2 | hit-dice 1/1、spell-slot-1 2/2 |
| 治疗对象 | Bran：human fighter 1，HP 12 / AC 19 | Tob：human fighter 1，HP 12 / AC 17 |
| 法术 | `cure wounds`、`healing word`、`bless`、`shield of faith` + 3 戏法 | 同左 |
| 建档校验 | `0 error(s), 1 warning(s)`（冒险无起始等级数据） | `0 error(s), 3 warning(s)`（起始等级数据、fighter 的 `athletics` 与背景重复、`subclass none` 无特性数据） |

两人 HP、AC、属性、资源都不同，满足「状态可区分」。建档命令全部 rc=0；warning 不影响确认。

### 2.2 实际加载的治疗数据（两版真的分开了）

`Rules/combat/<edition>/spells.yaml` 手写层里的同一条 `cure-wounds`：

| 字段 | 2014 | 2024 |
|---|---|---|
| `effects.heal.dice` | `1d8+{spell_mod}` | `2d8+{spell_mod}` |
| `activation` / `cost` | `action` / `{resource: spell-slot-1, amount: 1}` | 同左 |
| `spell.school` | `evocation` | `abjuration` |
| `slot_level` / `range` | 1 / 5 | 1 / 5 |
| 层文件 SHA-256 | `14df06cbd8a74ddfde81211570b835552a92eb6049a707dd766f95e3748cc446` | `02cd089bdae3144dce31f5a16a3747570bed0631139ccd5326d641d28e5e5907` |

两版的 `srd/*-spells.pack.json` 里 `cure-wounds` 各出现 4 次，但都只是文本条目；本次结算走的是上面的手写结构化层，`source` 字段分别写 `SRD 5.1: touch, 1d8 + spellcasting modifier` 与 `PHB 2024: 2d8 + spellcasting modifier (abjuration)`。

### 2.3 2014 档：治疗、行动与法术位

遭遇 `heal2014`（`quick --foe guard:1 --distance 30 --seed 11`，SRD 5.1 Guard AC 16 / HP 11），`init --seed 11` 后先攻 **Bran 14 → Mira 8 → Guard 6**。人工推进步骤：DM 用 `damage` 造成伤害，用 `next` 空过 Bran 与 Guard 的回合（两者本回合不行动），把回合推到 Mira。

```text
>>> combat-sim --state heal2014 damage Bran 6
Bran takes 6 damage (6 untyped (6))                      # Bran 12 → 6
>>> combat-sim --state heal2014 --seed 21 cast mira cure-wounds bran
Mira spends 1 spell-slot-1                               # 2 → 1
Mira uses Cure Wounds                                    # 消耗一个动作
Bran regains 6 HP (1d8(7)+3=10 +3[Disciple of Life])     # 原始 13，夹到上限 12
>>> status
14 Bran party HP 12/12 … | 8 Mira party HP 10/10 … spell-slot-1 1/2 …
```

- **掷骰与加值**：`1d8(7)` + 感知调整值 `+3` = 10，再叠加 Life 领域 `Disciple of Life` 的 `2 + 法术环级` = `+3`，理论治疗 13。
- **HP 上限**：Bran 6/12 只差 6 点，实际回 6 点并夹在 12/12；日志同时保留原始 13 与 `+3[Disciple of Life]`，可以直接核对「治疗量算对了、上限夹对了」。
- **行动**：施法占用本回合动作（同一回合第二次施放被拒，见 3.1 CASE-2）。
- **法术位**：`spell-slot-1` 2 → 1，`party show` 同步为 `spell-slot-1 1/2`，并写入 `combat/party-state.yaml`（该文件 SHA-256 由 `2ac17228…878f` 变为 `3669baa9…d2cb`）。

第三轮把最后一个槽也花掉（`damage Bran 5` 后 `--seed 31`：`1d8(2)+3=5 +3[Disciple of Life]` = 8，实回 5 夹到 12/12，槽 1 → 0），作为 3.1 缺槽两例的前置。

### 2.4 2024 档：治疗、行动与法术位

遭遇 `heal2024`（同样 `--foe guard:1 --distance 30`，`--seed 12`），先攻 **Tob 15 → Nell 11 → Guard 10**。

```text
>>> combat-sim --state heal2024 damage Tob 8
Tob takes 8 damage (8 untyped (8))                       # Tob 12 → 4
>>> combat-sim --state heal2024 --seed 51 cast nell cure-wounds tob
Nell spends 1 spell-slot-1                               # 2 → 1
Nell uses Cure Wounds
Tob regains 8 HP (2d8(8,3)+3=14 )                        # 原始 14，夹到上限 12
```

- **掷骰与加值**：`2d8(8,3)` + 感知 `+3` = 14；2024 没有 Disciple of Life（子职在 3 级），日志里也没有该加成，与数据层一致。
- **HP 上限**：Tob 4/12 只差 8 点，实际回 8 点并夹到 12/12。
- **法术位**：`spell-slot-1` 2 → 1（`party-state.yaml` SHA-256 由 `bd3bbf25…3eba` 变为 `eae261ba…8d99`）。
- **行动**：施法占用本回合动作。第二个遭遇 `heal2024b` 专门核对这一点：Nell 施法后同回合再放一个不占槽的戏法 `cast nell sacred-flame guard` → `` Error: `Nell` has already used an action this turn ``（rc=1，状态文件与日志未变，见 3.1 CASE-6），说明带环法术与戏法共用同一个动作预算；该场随后 `encounter close` + `party rest long all` 把存档恢复到 10/10、12/12、`spell-slot-1 2/2`。
- 第二轮把最后一个槽花掉（`damage Tob 5` 后 `--seed 61`：`2d8(4,6)+3=13`，实回 5 夹到 12/12，槽 1 → 0），作为 3.1 缺槽两例的前置。

两版对照可以直接看出区别：同一句 `cast <cleric> cure-wounds <ally>`，2014 出 `1d8+3` 且多一个 `+3[Disciple of Life]`，2024 出 `2d8+3`；`content check` 的 warning 计数也不同（315 / 347）。因此「同时存在两套规则层、引擎按清单 `ruleset` 选一套」有正面证据，不是同一份数据换个标签。

## 3. AC-2：非法请求、短休与长休

### 3.1 拒绝用例：八例逐例前后对照

八条用例分布在两个档、四类拒绝原因。每一例都在命令前后各取一次快照：`status`（目标 HP、施法者法术位、回合）、`log --tail 3`、`sha256sum combat/<state>.state.json`、该状态文件 `log` 数组的行数、`sha256sum combat/party-state.yaml`。快照命令只读，不改变战斗状态。

| # | 用例 | 命令（含 seed） | rc | 目标 HP 前→后 | 施法者法术位 前→后 | 状态文件 SHA-256（前 = 后） | 日志行数 前→后 |
|---|---|---|---|---|---|---|---|
| CASE-1 | 2014 非施法者回合（Guard 的回合） | `--state heal2014 --seed 20 cast mira cure-wounds bran` | 1 | Bran 6/12 → 6/12 | Mira 2/2 → 2/2 | `7b97d2398c676938218497a42fca67dcf1c0ad8909e7be19367a6f81a5b80145` | 9 → 9 |
| CASE-2 | 2014 同回合第二个动作法术 | `--state heal2014 --seed 22 cast mira cure-wounds bran` | 1 | Bran 12/12 → 12/12 | Mira 1/2 → 1/2 | `1720d16d9ba1f53cab57dd6b4e2e4d3cd9b59b6035a3032cd4601072f217ace7` | 14 → 14 |
| CASE-3 | 2014 缺槽（`cast` 路径） | `--state heal2014 --seed 41 cast mira cure-wounds bran` | 1 | Bran 9/12 → 9/12 | Mira 0/2 → 0/2 | `89b6fb7383014f218c63572a1632bdaf02b9696911e83d353aa551d849443935` | 25 → 25 |
| CASE-4 | 2014 缺槽（`heal --slot` 路径） | `--state heal2014 --seed 42 heal bran 1d8+3 --from mira --slot 1` | 1 | Bran 9/12 → 9/12 | Mira 0/2 → 0/2 | `89b6fb7383014f218c63572a1632bdaf02b9696911e83d353aa551d849443935` | 25 → 25 |
| CASE-5 | 2024 同回合第二个用槽法术 | `--state heal2024 --seed 52 heal tob 1d4 --from nell --slot 1` | 1 | Tob 12/12 → 12/12 | Nell 1/2 → 1/2 | `5a959756673f5ad2d2f73937368675ea32f969deb33d6c72ed19b4288250ce00` | 11 → 11 |
| CASE-6 | 2024 同回合第二个动作（戏法） | `--state heal2024b --seed 72 cast nell sacred-flame guard` | 1 | Tob 12/12 → 12/12 | Nell 1/2 → 1/2 | `7d2436c3812a8c426bf4a13e9088e65f32796d9974becc9d9734df01d2b6b9cd` | 12 → 12 |
| CASE-7 | 2024 缺槽（`cast` 路径） | `--state heal2024 --seed 62 cast nell cure-wounds tob` | 1 | Tob 9/12 → 9/12 | Nell 0/2 → 0/2 | `21b73301f02c8b6dabe40b3d55a87fb21a9c7894990f89047224a5420149ecaf` | 22 → 22 |
| CASE-8 | 2024 缺槽（`heal --slot` 路径） | `--state heal2024 --seed 63 heal tob 1d4 --from nell --slot 1` | 1 | Tob 9/12 → 9/12 | Nell 0/2 → 0/2 | `21b73301f02c8b6dabe40b3d55a87fb21a9c7894990f89047224a5420149ecaf` | 22 → 22 |

拒绝前后 `combat/party-state.yaml` 的 SHA-256 也逐一相同（同一组内的前值与后值相等）：

| 覆盖用例 | `party-state.yaml` SHA-256（前 = 后） |
|---|---|
| CASE-1 | `2ac17228a955a43234c7653410d7b3859025c6937dcc7b632de4b8ed4d49878f` |
| CASE-2 | `3669baa92b5a4caba29c0b224e0783496b2e15644c919e29bd65aab1d439d2cb` |
| CASE-3、CASE-4 | `127fbbf6a01b976a726611cf840bf93a319c012189beee721a88d4a49f7757f7` |
| CASE-5、CASE-6 | `eae261ba79eba2cd39785ec853a00e782814400cf477a2ed0cd07209d9308d99` |
| CASE-7、CASE-8 | `72b3be066beac85e8dd1d49730a271bea818a4b36e38a3d5fee683e8dbed05bc` |

错误文本逐条：

| # | 实际输出 |
|---|---|
| CASE-1 | `Error: Mira cannot use cure-wounds now: it is Guard's turn (round 1). Only reactions work out of turn. Run `next` first, or add --force for a readied action or DM ruling` |
| CASE-2 | `` Error: `Mira` has already used an action this turn `` |
| CASE-3 | `` Error: `Mira` cannot afford 1 spell-slot-1 `` |
| CASE-4 | `` Error: `Mira` has no level 1 spell slot left `` |
| CASE-5 | `Error: 2024 allows expending only one spell slot to cast a spell on the same turn` |
| CASE-6 | `` Error: `Nell` has already used an action this turn `` |
| CASE-7 | `` Error: `Nell` cannot afford 1 spell-slot-1 `` |
| CASE-8 | `` Error: `Nell` has no level 1 spell slot left `` |

**比较范围与强度**：上表比较的是**整份战斗状态文件的 SHA-256**（其中包含完整日志数组）与日志行数，因此「前后哈希相同」等价于该状态文件逐字节未变，包括战斗日志的每一行——这比只比日志尾部更强。未比较的是状态文件之外的派生视图（`status` / `log` 的渲染输出逐行 diff）：同一份状态渲染出的文本在前后快照中目视一致，但本报告不以渲染文本作为判据。

两条缺槽路径给出不同错误文本（`cannot afford` / `has no level 1 spell slot left`），但都 rc=1、都不扣资源、都不写日志。2024 的「同回合第二个用槽法术」是版本特有限制，错误文本直接点名 2024，2014 档没有这条规则。

### 3.2 短休（`combat-sim party rest short`，2014）

先结束遭遇（`encounter close`），再把 Mira 压到 6/10；此时 Mira 的法术位是上一段战斗花完的 0/2。两人各花 1 个生命骰：

```text
>>> party rest short all --hd 1
Bran takes a short rest
Bran spends a Hit Die: d10 1 +2 = 3
Bran regains 3 HP (12/12)                  # 9/12 + 3 = 12，夹到上限
Mira takes a short rest
Mira spends a Hit Die: d8 2 +2 = 4
Mira regains 4 HP (10/10)                  # 6/10 + 4 = 10，夹到上限
```

| 项 | 短休前 | 短休后 |
|---|---|---|
| Bran HP / hit-dice / second-wind | 9/12 / 1/1 / 1/1 | 12/12 / **0/1** / 1/1 |
| Mira HP / hit-dice / spell-slot-1 | 6/10 / 1/1 / 0/2 | 10/10 / **0/1** / **0/2** |

- 短休**消耗** 1 个生命骰（`1/1 → 0/1`），换回的是 **HP**，不是生命骰；
- 生命骰掷骰 + 体质调整值，恢复量同样夹在 maxHP；
- 法术位**既不消耗也不恢复**：本档短休前后都是 0/2（同一结论在 3.4 的 2024 档由 2/2 → 2/2 再验证一次）；
- `short` 充能的 `second-wind` 在短休后仍是 1/1（Bran 本就没花）。

### 3.3 长休（`combat-sim party rest long`，2014）

```text
>>> party rest long all
Bran takes a long rest / Mira takes a long rest
```

| 项 | 长休前 | 长休后 |
|---|---|---|
| Bran HP / hit-dice / second-wind | 12/12 / 0/1 / 1/1 | 12/12 / 1/1 / 1/1 |
| Mira HP / hit-dice / spell-slot-1 | 10/10 / 0/1 / 0/2 | 10/10 / 1/1 / **2/2** |

法术位从 0/2 回到 2/2、生命骰从 0/1 回到 1/1、HP 保持满值，两人状态与上限一致。

### 3.4 2024 档：两组休息与第二个休息入口

**`combat-sim party rest short`（Nell 6/10、Tob 9/12 起，法术位 2/2）**：

```text
Nell spends a Hit Die: d8 8 +2 = 10 → Nell regains 4 HP (10/10)
Tob  spends a Hit Die: d10 5 +2 = 7 → Tob  regains 3 HP (12/12)
```

| 项 | 短休前 | 短休后 |
|---|---|---|
| Nell HP / hit-dice / spell-slot-1 | 6/10 / 1/1 / 2/2 | 10/10 / **0/1** / **2/2** |
| Tob HP / hit-dice / second-wind | 9/12 / 1/1 / 2/2 | 12/12 / **0/1** / 2/2 |

`party rest long all` 后：Nell 10/10、`hit-dice 1/1`、`spell-slot-1 2/2`；Tob 12/12、`hit-dice 1/1`。

**第二个休息入口 `talkdnd char … rest`**（同一存档，先把 Nell 与 Tob 都压到 5）：

| 步骤 | Nell | Tob |
|---|---|---|
| 起（`set-hp` 后） | HP 5/10，hit-dice 1/1，slot 2/2 | HP 5/12，hit-dice 1/1，second-wind 2/2 |
| `char nell rest short --hd 1` | `spends a Hit Die: d8 3 +2 = 5` → **HP 10/10**，hit-dice **0/1**，slot **2/2 不变** | **完全未变**：HP 5/12，hit-dice 1/1 |
| `char all rest long` | HP 10/10，hit-dice **1/1**，slot 2/2 | HP **12/12**，hit-dice **1/1**，second-wind 2/2 |

即：`char <id> rest short` 是**单人**操作，只改该角色的 HP 与生命骰（生命骰 -1、HP 按掷骰 + 体质回补并夹上限），不改法术位、不碰另一名角色；`char all rest long` 才把两人一起回满（HP、生命骰、法术位）。两个入口（`combat-sim party rest` 与 `talkdnd char … rest`）在「短休消耗生命骰换 HP、不回法术位」这一点上结论相同。

### 3.5 新进程回读

每次回读都在新的进程中进行，回读会话前后 `pgrep -c talkdnd` / `pgrep -c combat-sim` 都是 `0`：

| 项 | 2014（`--save 2026-11-30-01`） | 2024（`--save 2026-12-01-01`） |
|---|---|---|
| `talkdnd start` 规则集 | 5e SRD（2014） | 5.5e SRD（2024） |
| `content check` | `0 error(s), 315 warning(s)` | `0 error(s), 347 warning(s)` |
| `party show` | Bran 12/12 hit-dice 1/1；Mira 10/10 slot 2/2 | Nell 10/10 slot 2/2；Tob 12/12 |
| `char <角色>` | `Mira HP 10/10｜AC 18｜法术位 1:2/2`、`Bran HP 12/12｜AC 19` | `Nell HP 10/10｜AC 16｜法术位 1:2/2`、`Tob HP 12/12｜AC 17` |
| `talkdnd check` | `integrity: OK — files match the last tool writes; value changes are all logged` | 同左 |

### 3.6 观察到的偏差与落差（未改产品代码）

- **D1（文档与实际的落差，建议登记）**：`talkdnd char <id> rest short --hd 1` 的帮助文本写 `(spends Hit Dice, rolls logged)`，`LetsPlay/docs/dice.md` 也把 `rest` 列进「掷骰行会追加到 `rolls.log`」的命令表；实测生命骰掷骰只出现在命令输出与会话日志，`rolls.log` 里没有任何短休行（2014 档 6 行、2024 档 9 行，全部是起始金币、先攻与治疗）。玩家若只查 `rolls.log` 会缺这一掷。最小复验：`char <id> rest short --hd 1` 后 `grep -i rest Saves/<slot>/rolls.log`。
- **D2（时间戳口径不一致）**：同一份 `rolls.log` 里，`chargen` 的起始金币行写本地时间（`16:18`），战斗行写 UTC（`08:19`）——同一任务内相差 8 小时。不影响结算，但会让人误判事件顺序。
- **D3（第二次 `chargen` 复用状态，已见于 #452-D2，本次补充）**：同一存档第二次建卡沿用同一份 `chargen.json`：`skills`、`subclass` 会带到新角色，`set class fighter` 之后每条 `set` 都先报旧错误直到逐项覆盖；`subclass` 无法清空，只能写成字面量 `none`，随后 `sheet` 打印 ``warning: subclass `none` of `fighter` has no feature data``。本次两人数据未串写（属性、HP、AC、资源都按各自设定落地），但多角色建档没有专用入口。
- **D4（日志格式，纯外观）**：2024 的治疗行是 `Tob regains 8 HP (2d8(8,3)+3=14 )`，加值段后多一个空格（因为该版没有 Disciple of Life 一类的追加项），2014 行则是 `…+3[Disciple of Life]`。不影响数值核对。
- **D5（用法观察，非缺陷）**：`talkdnd start` / `char` 默认取「最新存档」；同一游玩目录里有两个合成档时，不带 `--save` 会落到 2024 档。本次回读因此显式带 `--save`，未把它当成产品问题。
- **D6（发布打包观察）**：Linux 制品把 `GLIBC_2.39` 记为 **WEAK** 版本依赖（`readelf -V` 可见 `GLIBC_2.39 … Flags: WEAK`），因此在 glibc 2.35 的机器上，加载器每次启动都打印 `weak version 'GLIBC_2.39' not found`。本次所有命令仍返回 0，治疗、休息、回读结果与规则一致；但玩家若在 22.04 一类较旧的发行版上运行，会看到这行警告，容易误判成程序损坏。是否把 Linux 制品的构建基线降到更老的 glibc，由所有者/Master 决定。

### 3.7 兼容性证据：正常命令与负例分开

上文的退出码不能混读。**正常入口一律 rc=0**，只有下列八条负例是 rc=1：

| 类别 | 命令（示例） | rc |
|---|---|---|
| 建档（2014 两条 PC 全流程） | `talkdnd new` / `chargen set …` / `validate` / `sheet` / `confirm` | 0 |
| 战斗推进与伤害 | `quick` / `init` / `next` / `damage` / `status` / `log` / `encounter close` | 0 |
| 合法治疗 | `cast mira cure-wounds bran`（CASE-1 之后的那次）、`cast nell cure-wounds tob`（`heal2024` 与 `heal2024b` 各一次） | 0 |
| 休息（两个入口） | `party rest short all --hd 1` / `party rest long all` / `char nell rest short --hd 1` / `char all rest long` | 0 |
| 回读 | `start` / `party show` / `char` / `check` / `content check` | 0 |
| 八条负例 | 见 3.1 的 CASE-1…CASE-8 | **1** |

未测边界：只 Linux x86_64、只 1 级、每档两名 PC、2014 一场与 2024 两场临时遭遇；**治疗对象是队伍里的第二名 PC，不是 `controller: dm` 的 DM 同伴**；未测升环（1 级无 2 环槽，`--slot 2` 无法构造）、`healing word` 的附赠动作与 2014「附赠动作法术后只能戏法」的双向限制、战斗中 `combat-sim rest short`（只在战斗外与 `char` 入口测了休息）、其它职业/子职的恢复能力、FULL 书 pack、真实存档、并发写入与崩溃恢复。2014 长休「恢复生命骰总数一半（至少 1）」在 1 级只有 1 个生命骰，实测只能观察到 1/1，无法区分「一半」与「全部」——需要 2 级以上才能验证。生命骰掷骰不受 `--seed` 控制，每次重跑的具体点数会变（本轮 2014 `d10 1` / `d8 2`，2024 `d8 8` / `d10 5`，`char` 入口 `d8 3`），本报告只记录实际观察值，不把它当作可复现常数。

## 4. 证据矩阵与 CI

完整 4.1 九字段矩阵、矩阵声明的 `commit_sha` 与同 head 的项目 CI 运行发布在本 PR 评论；矩阵的 `commit_sha` 绑定该 PR 的最终 head。运行时证据来自 `build-artifacts` run 46824802589（源码 `b57b3828…`）的 Linux 制品与同 SHA 的 `LetsPlay` 干净导出；PR head 只在 `origin/main` 之上新增本报告，不改变任何运行时行为。

## 5. 范围与回退

- 本任务只新增本文件；不改代码、规则数据、存档 schema、发布配置或玩家资料，也不把合成存档、运行日志或制品提交进仓库。
- 回退方式：撤销本文件与对应 PR 即可，不涉及迁移或数据变更。
- 发现的偏差已写在 3.6，是否立项由所有者 / Master 决定；执行会话不改产品代码。
