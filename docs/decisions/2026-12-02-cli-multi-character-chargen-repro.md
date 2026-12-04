# CLI 最终版 · 同一战役第二名角色建卡与起始金币复现（#455）

> 任务：[#455](https://github.com/ctrlshiftaltdel/TalkDND/issues/455)。核实同一战役连续建两名角色时，新角色是否沿用已确认的草稿与金币发放标记，并给出可评审的最小修复设计。[#452](https://github.com/ctrlshiftaltdel/TalkDND/pull/454) 的 D1/D2 只作复现线索，本次独立复现。
> 口径：一次实测、一个平台（Linux x86_64）、一个规则集（5.5e SRD / `5.5e-srd`，即 2024 层）、同一存档内两名 1 级角色。**不**推断 2014 层、多场次、并发、崩溃恢复或 `FULL` 规则集行为。本任务只交报告，不改建卡源码、钱袋账本、存档 schema 或规则数据；建卡源码由 [#441](https://github.com/ctrlshiftaltdel/TalkDND/issues/441) 占用。
> 全部内容为自创合成事实（合成角色、合成钱袋、合成冒险名），不含版权文本、真实存档、DM 秘密或私有材料。非 CI 测试只在项目所有者指定的 Linux 测试服务器上执行，主机与连接信息只存本地 `.local/`，未写入本文件、Issue、PR、提交信息或 CI 日志。

## 1. 结论

- **D1 复现成立**：同一存档里确认第一名角色后，第二名角色的 `chargen confirm` **不发**起始金币。合成档里第一名（牧师，侍僧背景，职业装备 A）拿到 15 gp（职业 7 + 背景 8，两行都由 CLI 打印），第二名（战士，士兵背景，职业装备 A）应得 18 gp（职业 4 + 背景 14，同样有打印行），实际钱袋里没有第二名，`chargen confirm` 也不报错、不提示。
- **D2 复现成立**：`confirmed` 与草稿同生共死——确认第一名后，草稿继续被第二名复用；把 `class` 换成战士后 `chargen status` 与每条 `chargen set` 仍打印 `character creation complete`，`start` 摘要也没有「建卡未完成」，DM 拿不到「该开新角色草稿」的信号。
- **新增观察（本次实测，非 #452 线索）**：
  - **D3 同名覆盖**：第二次 `chargen sheet` 用与第一名相同的名字时，静默覆盖已确认角色的 `Characters/<id>.md` 与 `sheets/<id>.yaml`（两者 SHA-256 都变了），`party` 仍是 `[nell, tob]`，于是清单指向的 `nell` 已变成战士数据。这是一次**无提示的数据覆盖**。
  - **D4 跨角色校验噪声**：换职业后，`chargen set` 会把上一名角色的技能 / 属性加值当作当前草稿的错误报出来（`skills not on the fighter list: medicine, persuasion`、`background soldier cannot raise cha/wis`），直到逐个字段被覆盖为止。
  - **D5 中断无恢复提示**：第二名草稿改到一半（未 `sheet`、未 `confirm`）时，`chargen status` 仍报完成，`start` 摘要的「建卡未完成」计数为 0，草稿静默留在 `chargen.json` 里。
- **重复确认是幂等的**：同一草稿连续 `confirm` 三次不会重复发钱（负向用例 NEG-4），这一条现有实现是对的，修复时不能破坏。

## 2. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Ubuntu 22.04.5 LTS，x86_64，glibc 2.35 |
| 资源 | 2 vCPU / 1,736 MB；`/tmp` 可用约 28 G |
| 执行方式 | 项目所有者指定的 Linux 测试服务器（信息只存本地 `.local/`），隔离目录 `/tmp/455/`，未安装软件包、未改系统配置，用完清理 |
| 基线 | `main` = `1bbd6c15468408e504aab91e7bf72efb18a6fbb1`（等于派发时的 `origin/main`，等于 Issue 登记的 `head_sha`） |
| 制品 workflow | `build-artifacts` → [run 47282809893](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/47282809893)，`success`，head `1bbd6c15…` |
| 制品 | `talkdnd-x86_64-unknown-linux-gnu`（12,846,096 B，SHA-256 `a1ae46f474f37e6e5a3737e64a9b1c8259b511b8970fa5c9a03eb6d451e56050`）；`combat-sim-x86_64-unknown-linux-gnu`（7,560,208 B，SHA-256 `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434`） |
| 干净跟踪文件导出 | `git archive --format=tar.gz -o letsplay-1bbd6c15.tar.gz 1bbd6c15 LetsPlay`，1,710,596 B，SHA-256 `d6fdc49c60c974cc01fe4130fdbccff2edcede92587306aea9f02da65a3923c4`，144 个条目（`Rules/combat` 47 条 SRD 数据；`Saves/`、`Adventures/` 只有 README） |
| 版本 | `talkdnd 1.8.0`、`combat-sim 1.8.0`（`--version`，rc=0） |
| 环境提示（不影响结论） | 两个制品在该机 stderr 打印 `weak version 'GLIBC_2.39' not found`（CI 在更新的 glibc 上构建）。所有命令仍 `rc=0`、版本与行为正常，与 [#452](https://github.com/ctrlshiftaltdel/TalkDND/pull/454) 记录的同一现象一致 |

组装（在服务器隔离目录内）：

```bash
tar -xzf letsplay-1bbd6c15.tar.gz -C play --strip-components=1
install -m 0755 talkdnd play/bin/talkdnd
install -m 0755 combat-sim play/bin/combat-sim
sha256sum play/bin/talkdnd play/bin/combat-sim   # 与上表一致
```

## 3. 复现步骤（真实命令，全部 `rc=0`）

先确认入口集合（`talkdnd chargen --help`）：`status / roll / array / pointbuy / assign / asi / set / validate / sheet / confirm`。**没有** `new`、`reset`、`next` 一类「开新角色草稿」的子命令；`talkdnd --help` 也没有「新增角色」入口。这是 AC-2 的前提事实，不是推断。

```bash
T=./bin/talkdnd ; S=Saves/2026-12-04-01
$T new --ruleset 5.5e-srd --scope 0 --date 2026-12-04
# 第一名：Nell，human / cleric 1 / acolyte，标准数组，背景装备 A，职业装备 A
$T chargen set adventure "The Hollow Lantern"   # 合成冒险名，只用于等级提示
$T chargen set species human
$T chargen set class cleric
$T chargen set level 1
$T chargen set background acolyte
$T chargen set background-equipment A
$T chargen array
$T chargen assign str=12 dex=13 con=14 int=10 wis=15 cha=8
$T chargen asi wis=2 cha=1
$T chargen set skills history,medicine,persuasion
$T chargen set languages none
$T chargen set tools none
$T chargen set class-equipment A
$T chargen set spells "guidance, sacred flame, thaumaturgy, cure wounds, healing word, bless, shield of faith"
$T chargen set name Nell
$T chargen set traits "Keeps a tally of every door she has opened"
$T chargen set ideals "A rite done properly is a kindness"
$T chargen set bonds "The Hollow Lantern marks her novitiate"
$T chargen set flaws "Will not leave a question unanswered"
$T chargen set alignment "neutral good"
$T chargen validate
$T chargen sheet --player "Player A"
$T chargen confirm

# 第二名：Tob，fighter 1 / soldier，同一存档、同一草稿文件
$T chargen set class fighter
$T chargen set level 1
$T chargen set subclass none
$T chargen set fighting-style defense
$T chargen set background soldier
$T chargen set background-equipment A
$T chargen array
$T chargen assign str=15 dex=13 con=14 int=10 wis=12 cha=8
$T chargen asi str=2 con=1
$T chargen set skills athletics,perception
$T chargen set languages none
$T chargen set tools none
$T chargen set class-equipment A
$T chargen set masteries longsword
$T chargen set equipment longsword
$T chargen set spells none
$T chargen set name Tob
$T chargen set traits "Polishes his shield before every march"
$T chargen set ideals "A shield is a promise"
$T chargen set bonds "Follows Nell for the lantern road"
$T chargen set flaws "Speaks before thinking"
$T chargen set alignment "lawful good"
$T chargen validate
$T chargen sheet --player "Player B"
$T chargen confirm

$T loot show ; $T chargen status ; $T start
```

起始金币的两条来源都有 CLI 打印行（同一次建卡会话内）：

```text
class equipment: chain shirt, shield, mace, holy symbol, priest's pack + 7 gp     # 牧师 A
background equipment: calligrapher's supplies, book (prayers), holy symbol, parchment (10 sheets), robe + 8 gp   # 侍僧 A
class equipment: chain mail, greatsword, flail, 8 javelins, dungeoneer's pack + 4 gp   # 战士 A
background equipment: spear, shortbow, 20 arrows, gaming set, healer's kit, quiver, traveler's clothes + 14 gp   # 士兵 A
```

于是第一名应得 7 + 8 = 15 gp（钱包实收 `cp: 1500`），第二名应得 4 + 14 = 18 gp（钱包实收 0）。

## 4. 逐步记录（AC-1）

| 观察点 | 第一名确认后 | 第二名建卡中 / 确认后 |
|---|---|---|
| 当前角色标识 | 草稿 `name=Nell`、`class=cleric`、`confirmed=true`、`gold_granted=true` | 改 `class=fighter` 后 `name` **仍是 `Nell`**、`confirmed` **仍是 `true`**、`gold_granted` **仍是 `true`**；`class_gold` 先沿用牧师的 7，直到重选职业装备才变 4 |
| 会沿用的草稿字段 | —— | `name`、`confirmed`、`gold_granted`、`class_gold` 全部沿用；技能 / 属性加值 / 装备类字段在未被覆盖前继续按旧角色校验（见 D4） |
| 两人起始钱袋 | `purses: nell: cp 1500`；`loot show` → `nell: 15 gp` | 确认后 `purses` **仍只有 `nell: cp 1500`**；`loot show` 仍只有 `nell: 15 gp`；第二名（应得 18 gp = 职业 4 + 背景 14）**没有钱袋条目** || 第二名重复确认 | —— | 第二次、第三次 `confirm` 都只打印 `character creation complete`，`rc=0`，钱袋不变、不报错、不提示 |
| 第一名资产 | `Characters/nell.md`、`sheets/nell.yaml`、`party: [nell]` | 第二名的 `sheet` 只新增 `tob.md` / `tob.yaml`，`party: [nell, tob]`；**第一名资产在正常路径下不变**（覆盖只发生在同名负向用例 NEG-1） |
| 建卡进度信号 | `chargen status` → `character creation complete`；`start` 摘要「建卡未完成」计数 0 | 建卡全程同样计数 0；草稿只改一半也一样（NEG-2） |

负向用例（都在 `save-after-pc2` 的副本上跑，不动主证据）：

| 用例 | 命令 | 实测结果 |
|---|---|---|
| NEG-1 同名 | `chargen set name Nell` → `chargen sheet --player "Player A"` | 静默覆盖：`Characters/nell.md` SHA-256 `903c1d3e…` → `37afa354…`，`sheets/nell.yaml` `b17ab213…` → `1c8fe6e6…`，`rc=0`，无警告；`party` 仍 `[nell, tob]`，清单里的 `nell` 变成战士数据 |
| NEG-2 中断 | 在已确认两名角色的档上 `chargen set species elf`，不 `sheet`、不 `confirm` | `chargen status` 仍 `character creation complete`；`start` 摘要「建卡未完成」计数 0；`Characters/` 仍只有 `nell.md`、`tob.md`，草稿留在 `chargen.json` |
| NEG-3 人工补记 | `loot add --gp 18 --to tob "Tob starting gold (manual backfill)"` | 成功：`tob: 18 gp`（`cp: 1800`），账本留一行说明。**这是人工补记，不是 `chargen` 的产品行为**；本任务不据此宣称缺陷已修 |
| NEG-4 重复确认 | 补记后连续 `confirm` 两次 | 钱袋不变（`nell 15 gp / tob 18 gp`），无重复发放 |

## 5. 最小修复设计（AC-2）

### 5.1 真实入口与读写调用点

| 位置 | 作用 | 与缺陷的关系 |
|---|---|---|
| `tools/talkdnd/src/chargen.rs:135` `pub gold_granted: bool` | 草稿级「起始金币已发」标记 | 一个存档只有一份草稿，标记被第二名复用 → D1 的根因 |
| `tools/talkdnd/src/chargen.rs:142` `pub confirmed: bool` | 草稿级「建卡完成」标记 | 同上 → D2 的根因 |
| `tools/talkdnd/src/chargen.rs:150` `state_path()` = `Saves/<slot>/chargen.json` | 每存档**唯一**草稿文件 | 没有「按角色分开的草稿」，也不存在开新草稿的入口 |
| `tools/talkdnd/src/chargen.rs:232` `"confirm" => self.confirmed` | `done()` 判定 | `confirmed` 一旦为真，`next_step()` 恒为 `None` |
| `tools/talkdnd/src/chargen.rs:239` `next_step()` | 第一个未完成步骤 | 依赖草稿级标记 → 第二名全程「已完成」 |
| `tools/talkdnd/src/lib.rs:2661` `ChargenCmd::Set` | 写单个字段并 `store`（`lib.rs:2901`） | 改字段不重置 `confirmed` / `gold_granted`，也不清上一位角色的派生字段 |
| `tools/talkdnd/src/lib.rs:2846` `ChargenCmd::Sheet` → `add_to_party`（`lib.rs:2546`）、`charsheet::from_chargen`（`lib.rs:2864`） | 写 `Characters/<id>.md`、`sheets/<id>.yaml`、加入 `party` | 直接按 id 覆盖同名文件，无冲突检查 → D3 |
| `tools/talkdnd/src/lib.rs:2868-2901` `ChargenCmd::Confirm` | `confirmed = true`；仅当 `!gold_granted` 时按 `class_gold + background_pack().gold` 入账，然后 `gold_granted = true` | 一次性发钱绑定在草稿上 → D1 |
| `tools/talkdnd/src/lib.rs:2510` `print_next()` | `next_step()` 为 `None` 时打印 `character creation complete` | D2/D5 的误导性输出 |
| `tools/talkdnd/src/start.rs:667-669` | `chargen::load` 后仅当 `next_step()` 为 `Some` 才写「建卡未完成」 | 中断的第二名草稿没有任何恢复提示 → D5 |

### 5.2 最小改动方案（草案 A：把一次性状态从「草稿」挪到「角色」）

前提：本任务不改源码；以下是给 Master 评审的设计，任何 CLI 语义、持久化 schema 或迁移都必须由 Master 按规则升级决策。

1. **一次性金币按角色判定，而不是按草稿标记**：`Confirm` 发钱前先看钱袋账本里该 id 是否已有「起始金币」入账（`progress.yaml` 的 `purses.<id>` 与 `loot` 日志已有可查记录），有则跳过。等价于把 `gold_granted: bool` 换成「对当前 id 是否已发」，草稿级布尔值只作旧档兼容。这样第二名 `confirm` 会正常发 18 gp，重复确认仍然幂等（保留 NEG-4 的现状）。
2. **确认标记绑定角色标识**：把 `confirmed: bool` 扩展为 `confirmed_for: Option<String>`（存 slug 后的角色 id），`done("confirm")` 改为 `confirmed_for == 当前草稿 name 的 slug`。旧档没有该字段时回落到 `confirmed`，读时迁移、不重写文件，避免存档 schema 版本变动。
3. **`sheet` 增加同名 / 标识冲突拒绝**：目标 `Characters/<id>.md` 已存在且不属于当前草稿时，`rc=1` 并提示改用别的名字或先确认这是同一角色；不再静默覆盖（D3）。这是产品行为变化，需要所有者拍板是「拒绝」还是「要求 `--overwrite`」。
4. **恢复提示用「草稿未确认」判定**：`start.rs` 摘要与 `print_next()` 的完成判定同步改用第 2 条的口径，于是「第二名草稿改到一半」会重新出现「建卡未完成」（D5），已确认的旧角色不受影响。
5. **（可选，非必要）** 换 `class` / `species` / `background` 时清空依赖字段（技能、属性加值、装备、法术），消除 D4 的跨角色校验噪声。该项与 [#441](https://github.com/ctrlshiftaltdel/TalkDND/issues/441) 占用的建卡源码重叠，建议并入 #441 或另开任务，不在本次范围。

备选（**不**加字段、只改判定）：`Confirm` 完全按钱袋账本判断「该 id 是否已发过起始金币」，`done("confirm")` 改为「该 id 的 `Characters/<id>.md` 与 `sheets/<id>.yaml` 都存在且该 id 已在 `party` 里」。改动更小、零 schema 变化，代价是「确认」不再是一个显式决定，只由文件存在性推断；若玩家确认后又被要求改卡，语义会变模糊。二者取舍属产品语义，建议由所有者选一个。

### 5.3 修复后必须成立的验收清单

| 场景 | 期望 |
|---|---|
| 第二名角色确认 | 拿到自己的起始金币（本次合成例 18 gp），第一名钱袋不变 |
| 同一草稿重复确认 | 不重复发钱，`rc=0` 或明确提示已完成 |
| 同名 / 标识冲突 | `sheet` 拒绝并给出可操作提示，已确认角色的 `Characters/` 与 `sheets/` 字节不变 |
| 第二名草稿中断 | `start` 摘要重新出现「建卡未完成」；继续建卡时上一位已确认角色的数据不受影响 |
| 已有档（本次实测前就确认过一名角色的存档） | 读旧 `chargen.json` 不报错、不重写；旧角色的钱袋与角色卡不变 |
| 单角色旧流程回归 | 一名角色的建卡 / `sheet` / `confirm` 行为与 `1bbd6c15` 一致（含幂等与 15 gp / 18 gp 两个实测值） |

### 5.4 需要 Master / 所有者决定的事项

1. 选草案 A（新增 `confirmed_for`，读时兼容）还是备选（纯账本推断，零 schema 变化）。
2. `sheet` 同名冲突是「硬拒绝」还是「要求显式 `--overwrite`」——两者都是产品行为变化。
3. D5 的恢复提示是否随本修复一起改，还是拆成独立任务。
4. 修复落地任务是否并入 [#441](https://github.com/ctrlshiftaltdel/TalkDND/issues/441)（建卡源码正被占用）。

## 6. 范围、证据与回退（AC-3）

- **改动范围**：只新增本文件 `docs/decisions/2026-12-02-cli-multi-character-chargen-repro.md`。未改建卡 / 钱袋 / 存档 schema / 规则 / 章程 / 发布配置，未提交任何存档或私有材料。
- **套件检查**（在所有者指定的 Linux 测试服务器上，用本提交的 `git archive` 树执行；命令与退出码也记在 PR 评论的九字段矩阵里）：
  - `python3 scripts/validate_kit.py --project-ready` → `Kit validation passed …`，`rc=0`
  - `python3 -m compileall -q scripts tests` → `rc=0`
  - `python3 -m unittest discover -s tests` → `Ran 1488 tests … OK (skipped=30)`，`rc=0`
- **只由 CI 覆盖**：`cargo run --package talkdnd-dev -- check-leaks`、`check-letsplay`、`cargo test --workspace`。该服务器没有 Rust 工具链，本机为 Windows 且未登记指定测试服务器，因此按 2026-12-04 的测试服务器规则不在本机执行这三项；以同 head GitHub Actions 结果为准。
- **CI**：同 head 的 GitHub Actions 全绿为准；本文件的 head SHA 见 PR 评论与 Issue 登记块，本文件不自述 head。
- **回退**：独立 revert 本 PR 即可，不涉及迁移、存档或外部状态。

## 7. 未测与限制

- 只 Linux x86_64、只 5.5e SRD、只 1 级两名角色、只一次建卡会话；未测 2014 层、`FULL` 规则集、3 人以上、多场次后续、并发建卡与真正的进程崩溃（中断用例只验证「草稿写了一半」的可观测状态，没有在写盘中途 `kill`）。
- 未测本地规则书导入背景（`Rules/chargen/local/`）下的金币，只用 SRD 的 `acolyte` / `soldier`。
- 制品在该机有 `GLIBC_2.39` weak-version stderr 警告（`rc=0`），未单独判定其影响。
- 未修改任何源码；上述修复设计未经实现，也没有修复后的行为证据。
