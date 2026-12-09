# v1.9.1 DM 走查补丁记录

- **日期**：2026-12-06
- **版本**：`v1.9.1`（`talkdnd 1.9.1` / `combat-sim 1.9.1`），补丁版本
- **范围**：[POST-V1.9-ROADMAP.md](../archive/POST-V1.9-ROADMAP.md) Phase A 第 3–4 项
- **跟踪**：Issue #483；子任务 #479（范围法术）、#480（`combat-sim` 体验）、#481（`talkdnd` 体验）、#482（53-EU 复跑工具）

## 1. 走查方法

用已发布的 `v1.9.0` 独立包（Windows x86_64 zip，下载后核对 SHA-256 与 Release 资产一致）在隔离目录按真实 DM 视角走查 2014 与 2024 两版完整短流程：开局 → 建卡 → 探索 / 旅行 → 交涉 → 多轮战斗 / 反应 / 长施法 → 检查点恢复。两版各一轮，共记录 57 条发现；每条由 Master 在已发布包上复现并落码定性（`file:line`）后分为缺陷、按设计、文档缺口三类，只有缺陷进入补丁。

## 2. 修复的缺陷

| 类别 | 现象 | 修复 |
|---|---|---|
| 范围法术（严重） | `target: self` 且带 `area` 的结构化范围法术只有施法者本人做豁免并受到伤害，范围内的敌人不受影响；指定敌人作为目标则报 `` targets self `` | [#484](https://github.com/ctrlshiftaltdel/TalkDND/pull/484) |
| `combat-sim` 命令行 | `quick --distance` 多 5 尺；`encounter close` 无输出；0 HP 无标记；缺 campaign 时只报找不到文件；`party sync` 不提示用法；满血短休仍花生命骰；防御反应后仍命中时无复核日志；借机攻击用角色卡上写死的徒手伤害 | #486 |
| 休息与倒地 | 短休、长休之后角色仍然 `prone`，带着劣势 / 半速进入下一场战斗 | #486 |
| 状态标记 | 非致命击昏的生物被显示成 `dead` | #486 |
| `talkdnd` 建卡 / 摘要 / 同伴 | 已确认草稿上的 `chargen set` 静默改草稿；背景装备空值被接受；`adventure none` 被当成书名；`time casting start` 只认小写 id；Windows 路径带 `\\?\`；摘要标签名不副实；技能警告自相矛盾；子职提示指向无效命令；随机同伴没有武器；`quick` 遭遇无法设置自动化覆盖 | [#485](https://github.com/ctrlshiftaltdel/TalkDND/pull/485) |

## 3. 事实更正

### 3.1 2024 徒手打击伤害

随包 SRD 5.2.1 的 Unarmed Strike 条目：命中时造成「1 + 力量调整值」的钝击伤害，与 SRD 5.1 相同——**两版徒手伤害并无差异**。仓库 2024 `rules.yaml` 里的 `unarmed_strike: {damage: "1d3+{str}"}` 是 v1.5a 引入的数据错误，并随 v1.9.0 发布：2024 存档下 `attack --unarmed` 实际掷 1d3。v1.9.1 把伤害移到公共层（两版同为 `1+{str}`），同步玩家文档、引擎文档与章程正文；归档决定日志保留原文，由本记录与章程 Decision Log 的 v1.9.1 条目记录更正。

走查时这一条曾被记成「借机攻击不走 2024 版本规则」，是把数据现状当成了版本规则；评审时对照随包原文发现并更正（#480 评论）。

### 3.2 Batch 1 手写法术数量

`LetsPlay/Rules/combat/{2014,2024}/spells.yaml` 在提交 `2e535cd` 时即为 2014 共 47 个、2024 共 50 个条目（全部带 `spell` 元数据）；CHANGELOG、章程与路线图所记 51 / 54 不符，已在 v1.9.1 更正。`docs/SPELLCASTING.md §1.4` 的 17 / 18 是更早的快照，随 Phase B 设计文档更新。

## 4. 判定为按设计、不进补丁

- 3 级角色不能准备 3 环法术（规则如此；反制法术需要能施放 3 环的角色）。
- 随包怪物的法术仍只有手动文本（怪物施法属于 Phase C）。
- 经验最多领先一级，跨级用 `level-up --milestone`（CLI 已有提示）。
- 旅行后的日期标签与场景由 DM 用 `time set` / `scene` 更新（`travel plan` 已提示）。
- 没有显式空间字段的遗留网格 / 区域场景里，超出速度的移动只提示不截停（既有设计，`engine/movement.rs` 写明）；本次补了文档说明。
- 回合、分钟与「直到某回合结束」计时的条件在遭遇关闭时已被清除；休息后残留的只有无时限的倒地（已修）。

## 5. 推迟到后续版本的候选

- 确认后的角色卡设置子职的 CLI 入口（目前只能改建卡草稿）。
- `quick` 场景启用空间内核，使移动按速度预算严格结算。
- 输出接 `head` 等会提前关闭管道的命令时，两支 CLI 会 panic 并打印堆栈提示。
- `combat-sim` 的 `--save` / `TALKDND_SAVE` 要存档目录而 `talkdnd` 用槽位名；设错且启用世界时钟时只报「the encounter and the campaign clock must belong to the same save」，不显示两边的路径。

## 6. 验收

- 每个修复 PR：Master 读完完整 diff，在最终 head 上重跑本地六项门禁（规则数据有变更时加两版 `combat-sim content check`），再经 GitHub CI 三平台通过后合并。
- 53-EU / 11 轴验收：新增可重复的复跑工具（#487），对任意含两个二进制的 play root 复跑。在合并了 #484 与 #485 的 `main` 构建上，52 条与 v1.9.0 基线一致；唯一变化是 A5-06——它原先用「不指定瞄准点施放燃烧之手」代表未建模法术，#484 之后锥形法术要求瞄准方向且已结构化，用例改用一个仍未建模的法术，评级保持 M3。

## 7. 发布包证据

- **发布**：[Release `v1.9.1`](https://github.com/ctrlshiftaltdel/TalkDND/releases/tag/v1.9.1)。附注标签 `v1.9.1` 指向发版合并提交 `7166ccf`；发布工作流 run `47613729955` 的 Linux / macOS / Windows 三个构建任务均成功，共发布 6 个资产（三个包与各自的 `.sha256`）。
- **资产校验**：下载后逐个与 Release 上的 `.sha256` 比对，三个均一致。

| 资产 | 字节数 | SHA-256 |
|---|---|---|
| `talkdnd-letsplay-v1.9.1-linux-x86_64.tar.gz` | 9931577 | `eddc6c0bc30351d162d0eee978ace69905edc61e882ca7be1cc35d774bd7a3e1` |
| `talkdnd-letsplay-v1.9.1-macos-arm64.tar.gz` | 8793261 | `5fdb63a43461670442cb757f4161e26b4f159abd42f3373e78300ae1a24a8c5b` |
| `talkdnd-letsplay-v1.9.1-windows-x86_64.zip` | 9099219 | `5705491ea37326a36f07646e3ecae2bc85aae56ef5bc37d3df35e1e9e5d3eab6` |

- **解包检查**（Windows zip，解到全新空目录）：`bin/talkdnd` 与 `bin/combat-sim` 的 `--version` 均为 `1.9.1`；`Saves/` 只有 `README.md`。
- **53-EU 复跑**（#487 的工具；`TALKDND_ACCEPT_ROOT` 指向解包后的 play root，并给出本地 FULL 包目录，使 A9-04「FULL 已解锁」的另一半也实际运行）：

  ```
  total=53, fails=0, not_run=0, S=95.4738
  ```

  48 PASS + 3 M3 + 2 M3.5，与 v1.9.0 基线一致；测试退出码 0，运行后 `Saves/` 恢复为只有 `README.md`。
- 打标签前，同一工具对发版分支 head（两个二进制均报告 `1.9.1`）的 release 构建也得到相同的汇总行。

## 8. 回滚

逐个 revert 对应的合并提交即可。本版无存档 schema 变更；建卡草稿 `chargen.json` 新增的可选字段 `adventure_none` 对旧版本无害（旧二进制读取时忽略该字段）。
