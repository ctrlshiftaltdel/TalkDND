# CLI 最终版 · Linux 2014/2024 SRD 规则层隔离实测（#451）

> 任务：[#451](https://github.com/ctrlshiftaltdel/TalkDND/issues/451)。补 [#435](2026-12-02-cli-final-release-acceptance.md) 矩阵 **A9-05** 缺少的发行制品证据：`content check` 是否按 campaign 的 `ruleset` 只读对应 edition 层，两版是否互不混用。
> 口径：一个平台（Linux x86_64）、两个规则集（`5e-srd` / `5.5e-srd`）、两份同一套建卡步骤（同名 1 级战士 Riva + 同一 SRD Guard）的原创合成档、一个同名动作（擒抱/grapple）。**不**推断 WIN/macOS、FULL 规则集、真实存档、长期战役或对抗性（篡改规则层）场景。全部角色、存档与场景均为自创合成事实；不含版权正文、真实存档、DM 秘密或私有材料。
> 结论：两份合成档分别声明 `ruleset: 5e-srd` 与 `5.5e-srd` 后，`content check` 只读取 `Rules/combat/common/` 加对应 edition 层——2014 档的 315 条告警全部来自 `2014/`，2024 档的 347 条全部来自 `2024/`，两份输出对另一版目录的引用计数均为 **0**。同名 `grapple` 在 2014 档走 **Athletics 对抗**，在 2024 档走 **STR/DEX 豁免 vs DC**，且 `--defense` 的合法取值集合按版本互相排斥。单版内容（`branding-smite` 仅 2014、`hex` 与 weapon mastery 仅 2024）正反向查询成立，共用层（`prone`）两版返回同一 payload；`14→24→14→24→14→24` 交替运行计数稳定、规则目录哈希不变、两份档的 state 文件互不写入。未发现规则层串用缺陷。

## 1. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Debian GNU/Linux 13.8，x86_64，kernel `6.12.118+deb13-amd64` |
| 资源 | 8 vCPU / 11,966 MB；隔离目录所在文件系统为内存盘（5.6 G）；未安装软件包、未改规则数据；传输凭据只为本次取证使用，结束后撤销 |
| 执行方式 | 隔离 Debian 13.8 x86_64 VM；命令由宿主触发在 VM 内以独立进程执行；制品与导出经安全通道传入隔离目录 |
| 基线 | `main` = `b57b3828dea89fc56bda94ecd9d7ef6d80115723`（派发时 `origin/main`，与 Issue 候选基线一致，也是本任务 Worktree 基线） |
| 制品 workflow | `build-artifacts` → [run 46824802589](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46824802589)，`head_sha` = `b57b3828…`，`status=completed`、`conclusion=success` |
| 制品 | `combat-sim-x86_64-unknown-linux-gnu`，7,560,208 B，SHA-256 `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434`；`talkdnd-x86_64-unknown-linux-gnu`，12,838,008 B，SHA-256 `e7c2648e382fc451639f8d0d6ed550c83929042abee840bdce14ce280430e003` |
| 版本 | `combat-sim 1.8.0`、`talkdnd 1.8.0`（`--version`，rc=0） |
| 干净导出 | `git archive --format=tar.gz -o letsplay-b57b3828.tar.gz b57b3828 LetsPlay NOTICE LICENSE`，1,712,908 B，SHA-256 `1ecc2b2130d0989997c4eba888f2d8278c9a79207d35ec1254e3a92c0a8089af`，146 个条目；书与存档目录只有 `README.md` |

获取与核对（本机）：

```bash
gh run download 46824802589 -n combat-sim-x86_64-unknown-linux-gnu -D dl/combat-sim
gh run download 46824802589 -n talkdnd-x86_64-unknown-linux-gnu -D dl/talkdnd
gh api repos/ctrlshiftaltdel/TalkDND/actions/runs/46824802589 \
  --jq '{id,head_sha,status,conclusion}'   # 46824802589 / b57b3828… / completed / success
git archive --format=tar.gz -o letsplay-b57b3828.tar.gz \
  b57b3828 LetsPlay NOTICE LICENSE
sha256sum letsplay-b57b3828.tar.gz dl/combat-sim/combat-sim dl/talkdnd/talkdnd
```

> 证据基线：本报告的环境与运行证据全部产生于 `b57b3828dea89fc56bda94ecd9d7ef6d80115723` 的同一套制品与干净导出。此后的提交只做公开报告的文字脱敏，未新增或重跑运行时取证；4.1 矩阵与新 head 绑定的是“报告文字 + 同 head CI”，运行结果仍归属该基线。

VM 内重新计算哈希与上表一致；导出里的书与存档只有 README：

```text
$ tar -tzf letsplay-b57b3828.tar.gz | grep -E '^LetsPlay/(Saves|Rules/2014|Rules/2024|Adventures)/' | grep -v '/$'
LetsPlay/Adventures/README.md
LetsPlay/Rules/2014/README.md
LetsPlay/Rules/2024/README.md
LetsPlay/Saves/README.md
```

两份档由同一批命令生成，只有 `--ruleset` 不同（`--scope 0`，无冒险书）：

```bash
bin/talkdnd new --ruleset 5e-srd   --scope 0 --date 2026-12-02 --save 2026-12-02-01
bin/talkdnd new --ruleset 5.5e-srd --scope 0 --date 2026-12-02 --save 2026-12-02-02
# chargen：人类、1 级战士 Riva、array 15/14/13/12/10/8、战斗风格 defense、
#           技能 perception+acrobatics、背景 soldier、spells none、sheet、confirm
```

两版 `combat/campaign.yaml` 的差异只有 `ruleset`（`library` 同为 `../../../Rules/combat`）：

```text
Saves/2026-12-02-01/combat/campaign.yaml: ruleset: "5e-srd"
Saves/2026-12-02-02/combat/campaign.yaml: ruleset: "5.5e-srd"
```

角色数值（`chargen validate`）：2014 `str 16 dex 15 con 14 int 11 wis 13 cha 9 | HP 12 AC 19`；2024 `str 16 dex 15 con 14 int 10 wis 12 cha 8 | HP 12 AC 17`。差异来自两版人类加值与背景装备差异，与规则层选择无关；擒抱判定的观察点（2014 对抗加值 `+3`/`+1`、2024 豁免 `+1` 与 DC `8+3+2=13`）在两档中都成立。

## 2. AC-1：按 campaign 的 ruleset 选择规则层

### 2.1 `content check` 只读对应 edition 层

```bash
bin/combat-sim --campaign Saves/2026-12-02-01/combat/campaign.yaml content check
bin/combat-sim --campaign Saves/2026-12-02-02/combat/campaign.yaml content check
```

| 存档 | ruleset | 结果 | rc | 告警来源（按文件计数） | 对另一版目录的引用 |
|---|---|---|---|---|---|
| `2026-12-02-01` | `5e-srd`（2014） | `content check: 0 error(s), 315 warning(s)` | 0 | `2014/srd/srd-spells.yaml` 308；`2014/spells.yaml` 7 | `/Rules/combat/2024/` = **0** |
| `2026-12-02-02` | `5.5e-srd`（2024） | `content check: 0 error(s), 347 warning(s)` | 0 | `2024/srd/srd-5.2.1-spells.pack.json` 332；`2024/spells.yaml` 7；`2024/features.yaml` 2；`2024/monsters/{allosaurus,guard,mimic}.yaml` 各 2 | `/Rules/combat/2014/` = **0** |

计数与 [#435](2026-12-02-cli-final-release-acceptance.md) 矩阵 A9-01（2014 315 告警）与 A9-02（2024 347 告警）一致。**本次只记录计数与来源文件分布，没有对告警内容分类**；不声明这些告警与擒抱/推撞有关，也不改变任何规则数据。

`talkdnd start` 的接档摘要独立复述了同一选择（`--no-pdf2md`，rc=0）：

```text
2026-12-02-01 → 规则集：**5e SRD**（2014；只用 SRD 层；引擎只读 Rules/2014/、Rules/combat/2014/…）
                content check：0 error(s), 315 warning(s)
2026-12-02-02 → 规则集：**5.5e SRD**（2024；只用 SRD 层；引擎只读 Rules/2024/、Rules/combat/2024/…）
                content check：0 error(s), 347 warning(s)
```

代码依据：`tools/combat-sim/src/content/loader.rs:938-943` 把 `5e-srd`/`5e-full` 映射为 `2014`、`5.5e-srd`/`5.5e-full` 映射为 `2024`；`loader.rs:1074-1087` 的 `expand_layers` 在分层目录（含 `common/`）上只返回 `common/` 加 `<edition>/`，不存在的另一版目录不会被加入。玩法说明的口径见 `LetsPlay/docs/layout.md`「规则集（`ruleset`）」表。

### 2.2 同名动作：`grapple` 在两版走不同路径

同一 SRD 动作在共用层只保留网格与条件数据，结算方式由 edition 层决定：

```yaml
# LetsPlay/Rules/combat/2014/rules.yaml:11-14
    grapple:
      resolution: contest
      attacker_skill: athletics
      defender_skills: [athletics, acrobatics]
# LetsPlay/Rules/combat/2024/rules.yaml:11-14
    grapple:
      resolution: save
      save_abilities: [str, dex]
      dc: "8+{str}+{prof}"
# LetsPlay/Rules/combat/common/rules.yaml:18-20（两版共用）
    grapple:
      max_size_difference: 1
      condition: grappled
```

引擎在 `tools/combat-sim/src/engine/actions.rs:473-495` 按 `ActionResolution::Contest` / `::Save` 分派；CLI 帮助文本也写明差异（`tools/combat-sim/src/cli.rs:191`）。

每个案例都用独立 state：`quick --foe guard --distance 5` → `init --seed 7` → `next` → `move riva --to 1,0` → `grapple riva guard --seed <n>`。四例实测：

| 版本 | seed | 输出（原文摘要） | rc | Guard 条件（`status`） |
|---|---|---|---|---|
| 2014 | 3 | `Guard chooses Athletics (+1) to defend` / `Riva Athletics contest: 1d20(13)+3=16 vs Guard Athletics contest: 1d20(2)+1=3 — PASS (defender wins ties)` → `Riva grapples Guard; … (escape: action, Athletics or Acrobatics contest vs Athletics +3)` | 0 | `grappled(permanent)` |
| 2014 | 2 | `Riva Athletics contest: 1d20(2)+3=5 vs Guard Athletics contest: 1d20(6)+1=7 — FAIL (defender wins ties)` → `Riva fails to grapple Guard; no condition applied` | 0 | `none` |
| 2024 | 3 | `Guard chooses a STR save (+1) to defend` / `Guard STR save: 1d20(13)+1=14 vs DC 13 (8+3+2) PASS` → `Riva fails to grapple Guard; no condition applied` | 0 | `none` |
| 2024 | 11 | `Guard STR save: 1d20(5)+1=6 vs DC 13 (8+3+2) FAIL` → `Riva grapples Guard; … (escape DC 13: action, Athletics or Acrobatics check)` | 0 | `grappled(permanent)` |

两版都在成功时写入同一个共用条件 `grappled`，但**判定机制、日志措辞与逃脱规则不同**（2014 对抗 vs 2024 豁免 DC），说明读到的确实是不同 edition 层，而不是同一份数据换了标签。

`--defense` 的合法集合按版本互斥，用新鲜 state 各测一次：

| 存档 | 参数 | 结果 | rc |
|---|---|---|---|
| 2024 | `--defense athletics` | `Error: \`athletics\` is not a legal save ability; choose one of str, dex` | 1 |
| 2024 | `--defense acrobatics` | 同上（`acrobatics` 不是合法豁免） | 1 |
| 2024 | `--defense dex` | `Guard DEX save: 1d20(13)+1=14 vs DC 13 (8+3+2) PASS` | 0 |
| 2014 | `--defense str` | `Error: \`str\` is not a legal defense; choose one of athletics, acrobatics` | 1 |
| 2014 | `--defense acrobatics` | `… vs Guard Acrobatics contest: 1d20(2)+1=3 — PASS (defender wins ties)` | 0 |

## 3. AC-2：单版内容正反向、共用内容、交替运行

### 3.1 单版可查询内容（经数据与代码确认属于单一版本）

版本集合差异先由 pack 索引核对（数据自检，不参与产品判定）：2014 法术 319 条、2024 法术 339 条；仅 2014 有 2 条（含 `branding-smite`），仅 2024 有 22 条（含 `hex`）。再用真实 CLI 正反向查询：

| 内容 | 2014 档结果 | 2024 档结果 |
|---|---|---|
| `content show branding-smite` | rc=0，`source` = `Rules/combat/2014/srd/srd-spells.yaml` | rc=1，`Error: no content item with id \`branding-smite\`` |
| `content show hex` | rc=1，`Error: no content item with id \`hex\`` | rc=0，`source` = `Rules/combat/2024/srd/srd-5.2.1-spells.pack.json` |
| `content list --kind masteries` | rc=0，**0 行**（2014 层无 `masteries.yaml`） | rc=0，**8 行**，全部 `source` = `Rules/combat/2024/masteries.yaml`（`cleave/graze/nick/push/sap/…`） |

### 3.2 共用层在两版都可用

`content show prone`（`Rules/combat/common/conditions.yaml`）：

| 存档 | rc | `source` |
|---|---|---|
| 2014 | 0 | `…/Rules/combat/common/conditions.yaml` |
| 2024 | 0 | `…/Rules/combat/common/conditions.yaml` |

两份 JSON 的 `item` 对象逐字段相等（脚本比较 `item_equal=True`）；文件 SHA-256 不同只是因为 `source` 字符串嵌了各自存档目录，不是内容差异。

### 3.3 交替运行与状态隔离

同一 shell 中按 `14 → 24 → 14 → 24 → 14 → 24` 交替执行 `content check`：

```text
edition=14 rc=0 :: content check: 0 error(s), 315 warning(s)
edition=24 rc=0 :: content check: 0 error(s), 347 warning(s)
edition=14 rc=0 :: content check: 0 error(s), 315 warning(s)
edition=24 rc=0 :: content check: 0 error(s), 347 warning(s)
edition=14 rc=0 :: content check: 0 error(s), 315 warning(s)
edition=24 rc=0 :: content check: 0 error(s), 347 warning(s)
```

交错查询也保持版本正确（`branding-smite`/`hex`/`prone` 在同一 shell 内交叉调用，结果与 3.1/3.2 一致）。全流程前后对 `LetsPlay/Rules/combat` 所有文件做 `sha256sum | sha256sum`，前后哈希相同（`RULES_TREE_UNCHANGED`），说明取证过程没有写入或改写规则层。

状态文件按存档隔离：`Saves/2026-12-02-01/combat/` 只有 `g14*` 的 state，`Saves/2026-12-02-02/combat/` 只有 `g24*` 的 state；两档各自的 `party-state.yaml` 互不共享。没有出现一个档的 state 写进另一个档。

## 4. AC-3：范围、证据与未测边界

### 4.1 变更范围

本 PR 只新增本文件 `docs/decisions/2026-12-02-cli-linux-srd-edition-isolation.md`；未改源码、规则数据、章程、发布配置、其它报告或玩家资料。回退方式：撤销本文件（`git revert` 或关闭 PR）。

### 4.2 真实命令与退出码（全部在隔离 VM 的工作目录内执行）

| 命令（要点） | rc |
|---|---|
| `sha256sum bin/combat-sim bin/talkdnd letsplay-b57b3828.tar.gz` | 0 |
| `tar -tzf letsplay-b57b3828.tar.gz … \| grep …`（书与存档仅 README） | 0 |
| `talkdnd new … --ruleset 5e-srd` / `5.5e-srd`（含 chargen 全流程、`validate`、`sheet`、`confirm`） | 0 |
| `combat-sim --campaign … content check`（两档各一次 + 交替 6 次） | 0 |
| `talkdnd start --save … --no-pdf2md`（两档） | 0 |
| `combat-sim --campaign … quick/init/next/move/grapple`（四例 + 5 次 `--defense` 探测 + 7 个 seed 扫描） | 0 / 1（按预期） |
| `combat-sim --campaign … content show/list`（`branding-smite`、`hex`、`masteries`、`prone`） | 0 / 1（按预期） |

未分类统计的告警只报计数；`content check` 的 315/347 数量与来源文件分布见 2.1。

### 4.3 未测边界

- **平台**：只有 Linux x86_64 的发行制品；Windows / macOS 未在本单取证。
- **规则集**：只测 SRD（`5e-srd` / `5.5e-srd`）。FULL（`5e-full` / `5.5e-full`）需要版权书 pack，未测（同 `#435` A9-04 的 `NOT_RUN` 口径）。
- **对抗性场景**：按 Issue 要求不做对抗测试；没有用 `--lib` 显式指向另一版目录、没有篡改规则层、没有构造畸形 manifest 来“制造差异”。
- **旧值兼容**：没有测 `ruleset: "2014"` / `"2024"` 旧值在写 manifest 时迁移到 `5e-srd` / `5.5e-srd` 的路径。
- **告警内容**：只统计数量与来源文件，未逐条分类或评估严重度；未据此判断规则数据质量。
- **合成资料**：角色与存档均为合成；2024 档未选 weapon mastery（`chargen` 仅给 warning，确认照常完成），本次取证不使用 mastery 效果，只用其可查询性。

### 4.4 观察（不构成规则层缺陷）

- 两份档的 chargen 都有合成夹具告警：2014 报 `background soldier is not in SRD (2014)` 与 `starting equipment {martial weapon}` 未命名；2024 报 `adventure none has no start-level data`。均为建卡输入问题，与规则层选择无关，本报告不改变产品行为。
- 2014 档的 `campaign.yaml` 带 `adventures: [../../../Adventures/none/combat]`（不存在的目录），`content check` 与 `talkdnd start` 均照常 rc=0；这是 `talkdnd new` 在 `adventure none` 下的现有行为，不影响 `library` 分层。
