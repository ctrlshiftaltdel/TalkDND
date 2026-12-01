# CLI 最终版 · NPC 态度、交涉与线索的首批设计（2026-12-01）

> 任务：[#421](https://github.com/ctrlshiftaltdel/TalkDND/issues/421)（NPC 态度、交涉与线索的首批设计）。
> 本报告是**设计与取证材料**：不实现代码、不改规则数据、不改存档 schema、不建立新的产品承诺。任务状态只在 Issue 载体。
> 设计目标权威：[`docs/PLAN.md`](../PLAN.md)（第 71 行把「交涉与线索」列为体验验收方向；第 124 行把社交/经济放在 [#183](https://github.com/ctrlshiftaltdel/TalkDND/issues/183) 主题线）。
> 缺口来源：[#406 可玩性审计](2026-12-01-cli-final-playability-audit.md) §2.3「交涉与线索」与 §G5「交涉只有检定，没有态度/影响力」。
> 规则来源只用公开 SRD：SRD 5.1（2014，CC-BY-4.0）与 SRD 5.2.1（2024，CC-BY-4.0）；2014 PHB 的 Social Interaction 章节不在 SRD 里，本报告不引用、不复制。**读者可凭本报告的表格复现结论，不需要打开任何书页图片。**

## 0. 结论摘要

- **两版不能共用一张态度表。** 2024 SRD 5.2.1 有完整三态态度（Friendly / Indifferent / Hostile）与 Influence 行动：默认 DC = 15 或目标 Intelligence 取高，态度决定优势/劣势，失败后同一请求要等 24 小时（§2.1）。**2014 SRD 5.1 没有 Social Interaction 章节，也没有 NPC 态度条目**：索引里查不到 `Interaction`/`Social Interaction`，正文里 `attitude` 只出现在性格表；2014 能公开援引的只有 Charisma（Deception/Intimidation/Performance/Persuasion）检定描述与 Charmed 条件的社会优势（§2.2）。任何「两版同表」的假设都不成立。
- **现行 CLI 已能承担首包闭环的大部分。**【实测】`check` 从角色卡取修正、按 DM 给的 DC 程序掷骰、同时写会话日志与 `rolls.log`；`reveal`/`known`/`guard`/`secret` 管玩家可见事实与未揭示线索；`entity --dm-only` 管隐藏 NPC；`memory` 管跨场约定；`time advance` 可把 2024 的 24 小时冷却落成时钟；`start` 摘要与 `checkpoint` 文本能跨会话读回。两版各跑了一段合成谈判（§3）。
- **缺口是可机械化的三处，另有实测泄漏一处。**【实测/源码】没有态度字段或权威记录；`relation` 要求两端都是已登记实体，而玩家角色不是实体类型，故 PC↔NPC 关系无法登记（`relation add ... --from Rin` 退出 1）；`check` 没有重试冷却或幂等键，同一请求可立即重掷并再记一行。**泄漏**：`relation list` / `relation context` 只过滤关系行自己的 `dm_only`，不过滤 DM-only 端点实体，默认视图会打印隐藏 NPC 名字；`knowledge context` 会正确隐藏（§2.4）。
- **首包建议（待批准，不是开工授权）**：v0 只写「DM 操作 playbook + 桌面裁定」，不加 schema、不加命令；v1 才在下列二选一/三选一中做最小代码：态度记录位置、PC 实体或关系端点、重试策略；同时修复 dm-only 端点泄漏（独立任务，属代码缺陷而不是本单可改路径）。
- **需要项目所有者先定 8 项行为**（D-1–D-8，§4.4），其中 D-1（态度是否持久化）、D-2（PC 如何进入关系台账）、D-4（重试冷却是否程序化）会直接决定首包是否需要改 schema。

## 1. 基线与取证环境

| 项 | 值 |
| --- | --- |
| 规划/代码基线 | `fd2440631c1c52994936f0a3250ed4aae9465e8d`（`origin/main`，2026-12-01） |
| 任务分支 / Worktree | `task/421-cli-social-negotiation-design` / `.worktrees/task-421-cli-social-negotiation` |
| 程序来源 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- fetch-binary` → build-artifacts run `46570586518`（`headSha=fd2440631c1c…`，`conclusion=success`，`event=push`，`headBranch=main`） |
| 程序版本 | `talkdnd 1.8.0`（`talkdnd --version`）；`talkdnd.exe` sha256 前缀 `48706cf69058bc00`，`combat-sim.exe` 前缀 `595080f07166cbab` |
| 合成游玩目录 | 临时目录（下称 `<play-root>`）：`.talkdnd-root` + 仓库内**仅跟踪**的 `Rules/` 副本 + `bin/` 两个二进制；不写仓库 `LetsPlay/Saves/` |
| 合成存档 | `2026-12-01-01`（5.5e SRD，2024 主场景）；`2026-12-03-01`（5e SRD，2014 对照）；`2026-12-01-99` 为同档**探针副本**（负向输入、态度优势/劣势、立即重试） |
| 平台 | Windows 10.0.26100 x64；Git Bash |
| 合成角色 | Rin（5.5e SRD，rogue 1，Cha 14，Persuasion +4、Insight +2）；Bram（5e SRD，rogue 1，Cha 15，Persuasion +4） |
| 骰子口径 | 【实测】为可复现证据使用隐藏参数 `--seed`；程序在会话日志与 `rolls.log` 中标注「测试种子 / seeded test roll」。真实游玩不得使用 `--seed` |
| 证据保管 | 原始命令、输出与退出码保存在仓库外的临时日志（497 行）；本报告与 PR 评论只引用，不含个人路径、书籍正文或真实存档内容。报告中的 `<play-root>`、`$B`、`$PLAY` 是脱敏占位 |

**命令口径**：下文 `$B` = `LetsPlay/bin/talkdnd.exe`，`$PLAY` = `<play-root>`。所有命令都真实执行过；报告中的路径做了脱敏，其余参数与实跑一致。

## 2. AC-1：两版公开规则与现行 CLI 的可复用边界

### 2.1 SRD 5.2.1（2024）：完整态度 + Influence 框架

来源：p.10「Social Interaction」（`LetsPlay/Rules/2024/srd-cc-v5-2-1/index/pages/p0001-0010.md:739-749`，索引 `index.md:57`）；p.11「Ability Checks」（`index/pages/p0011-0020.md:9-19`）；p.178「Charmed」（`p0171-0180.md:476-483`）；p.178–184 态度条目与 Influence 行动（`p0181-0190.md:107-109, 175-177, 207-209, 211-236`）。

| 要素 | 2024 SRD 规则 | 位置 |
| --- | --- | --- |
| 态度三态 | Friendly（倾向于帮）/ Indifferent（默认）/ Hostile（倾向于阻碍） | p.10；p.178–184 |
| 态度对检定的机械效果 | Friendly：影响它的能力检定有**优势**；Hostile：**劣势**；Indifferent：无修正 | p.178/182/183/184 |
| 三种回应 | **Willing**：与目标愿望一致，不检定；**Unwilling**：与阵营/本性相悖，不检定，不照做；**Hesitant**：需要能力检定 | p.184 |
| 检定选择 | Deception（对方能听懂）、Intimidation、Performance、Persuasion（对方能听懂）、Animal Handling（野兽/怪物） | p.184 表 |
| 默认 DC | **15 或目标 Intelligence 取高**；DM 可改 | p.184 |
| 成功/失败 | 成功：目标照做；失败：同一请求必须等 **24 小时**（或 DM 指定时长）后再提 | p.184 |
| 角色扮演与态度变化 | 角色扮演可以改变态度；是否掷骰由 DM 决定，通常让玩家使用 Influence 行动 | p.10–11 |
| Charmed | 施加魅惑者在与该生物社交互动的能力检定上有优势 | p.178 |

**关键边界**：2024 的 24 小时是**同一请求、同一方式**的重复限制，不是「所有交涉失败都锁 24 小时」；Willing/Unwilling 根本不进入检定。DM 仍可改 DC、改时长、改态度。

### 2.2 SRD 5.1（2014）：只有检定描述与 Charmed，没有态度条文

来源：p.82–83「Charisma Checks」（`LetsPlay/Rules/2014/srd-cc-v5-1/index/pages/p0081-0090.md:105-130`）；p.359 Charmed（`p0351-0360.md:485`）。

| 要素 | 2014 SRD 5.1 的事实 | 位置 |
| --- | --- | --- |
| 四项 Charisma 技能 | Deception / Intimidation / Performance / Persuasion 各自的适用场景 | p.82–83 |
| 是否检定 | 「the GM **might** ask you to make a Charisma check」——由 DM 决定 | p.82 |
| DC | **没有**默认公式或态度表；DM 裁定 | — |
| NPC 态度 | **SRD 5.1 没有 Social Interaction 章节，也没有 Friendly/Indifferent/Hostile 条目**；索引查 `Interaction` 无结果，正文 `attitude` 只出现在性格表（`p0061-0070.md:25`） | 索引 `index.md`；`p0061-0070.md:25` |
| 重试冷却 | **没有**规则；是否允许当场重谈由 DM 裁定 | — |
| Charmed | 施加魅惑者在与该生物社交互动的能力检定上有优势 | p.359 |

**来源缺项如实标注**：2014 PHB 的 Social Interaction 章节（含态度描述）不在 SRD 5.1 的公开许可文本里，本报告不引用、不据此设计；桌上若有 2014 PHB，只能由 DM 作为个人裁定来源使用，程序不得内置该文本或其改编数据。

### 2.3 两版差异：为什么不能共用一张表

| 维度 | 2014 SRD 5.1 | 2024 SRD 5.2.1 | 设计影响 |
| --- | --- | --- | --- |
| 态度框架 | 无（只有 DM 裁定） | Friendly / Indifferent / Hostile，默认 Indifferent | 不能给 2014 自动套 2024 态度表 |
| 态度→修正 | 无 | 优势 / 劣势 / 无 | 2014 的 `--adv/--dis` 只能由 DM 按情境裁定 |
| 默认 DC | 无 | 15 或 Int 取高 | 2014 必须让 DM 输入 DC；2024 可由 DM 采默认值（不强制） |
| 失败后重试 | 无规则 | 同请求 24 小时 | 冷却只能按版分支；2014 不自动锁 |
| Willing/Unwilling | 无条文化 | 不检定 | 2024 可以「拒绝但不掷骰」；2014 只是 DM 叙事 |
| 群体/雇佣/经济 | 本单不设计 | 本单不设计 | 超出首批范围（#406 §2.3 已列为缺失） |

### 2.4 现行 CLI 能力（实跑 + 源码定位）

| 能力 | 现状 | 证据 |
| --- | --- | --- |
| 社交检定 | `check <who> <skill> --dc N [--adv/--dis] [--extra]`；修正从角色卡战斗块取，不读态度或状态 | 实跑（§5 #5,#11,#13）；`tools/talkdnd/src/check.rs:220`（modifier）、`:259`（run） |
| 可检定对象 | `Characters/`（PC 与同伴）与 `NPCs/`（剧情 NPC）都能检定 | `check.rs:20` |
| 掷骰与记录 | 结果写会话日志一行，并追加 `rolls.log`；`log rolls --last N` 可回看 | 实跑（§5 #19,#32）；`check.rs:317,325` |
| 优势/劣势 | `--adv`/`--dis` 已实现并显示双骰 | 实跑（§5 #25,#26） |
| 条件联动 | **没有**：`check` 不读 Charmed/Frightened 等条件；公共数据明确「社交检定由人裁定」 | `LetsPlay/Rules/combat/common/conditions.yaml:8-9` |
| 态度（三态） | **缺失**：无字段、无命令、无默认 DC | 源码无 `attitude` 相关实现 |
| 揭示事实 | `reveal add/list/check`；`known` 汇总；`start` 摘要复盘 | 实跑（§5 #14,#15,#20,#21,#27） |
| 未揭示线索过滤 | `secret add` + `guard`（草稿检查）；`reveal check` 判定是否已知；已揭示词自动从 guard 清单排除 | 实跑（§5 #17,#18,#22,#23）；`secret.rs:454,493` |
| 隐藏 NPC | `entity add --type npc --name Vess --dm-only`；`entity list` 默认隐藏、`--all` 可见、`entity show` 拒绝 | 实跑（§5 #16；§5 #29） |
| 实体类型 | 只有 `npc / location / faction / quest / item`，**没有玩家角色类型** | `tools/talkdnd/src/entity.rs:21` |
| 关系 | `relation add --type member\|ally\|enemy\|located_at\|holds\|seeks\|knows`，两端必须是已登记实体 | 实跑 `--from Rin` 退出 1（§5 #30）；数据契约见 [`entities.md`](../../LetsPlay/docs/entities.md) |
| 关系玩家视图 | 只过滤关系行自己的 `dm_only`，**不过滤 DM-only 端点**；默认 `relation list`/`relation context` 会显示隐藏 NPC 名字 | 实跑（§5 #28、§5 #31）；`tools/talkdnd/src/graph.rs:374,512` |
| 知识视图 | `knowledge context` 对 DM-only 端点整条关系按 DM 隐藏 | 实跑（§5 #31 后半）；`tools/talkdnd/src/knowledge.rs:694` |
| 长期记忆 | `memory add/list`，`player-confirmed` 默认玩家可见 | 实跑（§5 #14） |
| 世界时钟 | `time enable/set/advance`；可把 2024 的 24 小时等待落成 `--hours 24` | 实跑（§5 #7–#9）；`tools/talkdnd/src/worldtime.rs:51,653` |
| 跨场续档 | `start` 摘要含「玩家已知」「关键记忆」「世界时间」「最后存档点」；完整性 `OK` | 实跑（§5 #27,#33） |
| 检查点 | `checkpoint <文本>` 写 `## 存档点`；`snapshot/restore` 管结构化快照 | 实跑（§5 #32） |

### 2.5 已支持 / DM 裁定 / 缺失

| 环节 | 状态 | 说明 |
| --- | --- | --- |
| 玩家提出并确认请求 | DM 流程（无命令约束） | `log` 可记确认后的原话；程序不会校验「是否确认」 |
| DM 设态度与 DC | DM 裁定（无字段） | 2024 可援引默认 DC；2014 只能裁定 |
| 程序掷骰 | 程序已支持 | `check`；骰值与 DC 是否展示由 `settings dice` 与 DM 决定 |
| 成功/失败后果 | DM 裁定 | 程序不自动写后果；DM 用 `reveal`/`memory`/`log` 记账 |
| 态度变化持久化 | **缺失** | 无字段；可用 `memory`/`reveal` 文本代替，但不可查询 |
| PC↔NPC 关系 | **缺失** | PC 不是实体；`relation add --from Rin` 退出 1 |
| 未揭示线索过滤 | 程序已支持（guard/reveal/entity） | 但 `relation list` 有 DM-only 端点泄漏，见 §4.4 D-6 |
| 重试冷却/幂等 | **缺失** | 无冷却、无提交令牌；重跑只多一行日志 |
| 群体交涉、雇佣、经济 | 不在本单 | #406 §2.3 已列为缺失；留给 #183 主题线 |

## 3. AC-2：一段可复核的公开合成谈判（2024 主场景 + 2014 对照）

共同前提：临时游玩目录、干净存档、合成 NPC 与合成角色；所有专名、情节与线索均为本报告虚构，不含任何书页正文或真实存档内容。

### 3.1 2024（5.5e SRD）主场景：北门交涉

**情境**：灰堤驿站守夜人 Tamsin 管着通往档案馆的北门。队伍要在天亮前过桥查一份地契。玩家给出的请求是「今晚借北门过桥，天亮前到档案馆查一份地契；只求放行，不要求护送」。

| # | 环节 | 谁做 | 实际动作（命令 / 裁定） | 退出 | 观察 |
| --- | --- | --- | --- | --- | --- |
| 1 | 玩家提出请求 | 玩家 | 口头描述请求；DM 用一句话复述并问「确认是这个请求吗？」 | — | 未确认前不掷骰、不写后果 |
| 2 | 玩家确认请求 | 玩家 | 「确认」 | — | 【实测】确认后才进入下一步 |
| 3 | 记录确认请求 | DM | `$B --root "$PLAY" --save 2026-12-01-01 log "玩家确认请求：…"` | 0 | 会话日志一行 |
| 4 | DM 设态度与 DC | DM | Tamsin = **Indifferent**（2024 默认）；请求属 Hesitant；Charisma (Persuasion)，**DC 15**（默认 15 / Int 12 取高）；`log` 记裁定 | 0 | 态度与 DC 只进 DM 可读日志，不贴给玩家 |
| 5 | 程序检定（第一次，失败） | 程序 | `$B --seed 7 --root "$PLAY" --save … check rin persuasion --dc 15` | 0 | `1d20(9)+4=13 vs DC 15 FAIL`；日志与 `rolls.log` 各一行 |
| 6 | 失败后果 | DM | 叙事：Tamsin 压低灯芯，说桥归守夜人管，北门不开；`log` 记录玩家可见后果 | 0 | **不揭示**隐藏线索；不写 `reveal` |
| 7 | 模态 24 小时冷却 | DM + 程序 | `time enable`；`time set --date "Day 1" --phase night`；`log` 记「采用 2024 Influence：同一请求失败后等 24 小时」；`time advance --hours 24` | 0/0/0/0 | 时钟 `已过天数 0 → 1` |
| 8 | 程序检定（重试，成功） | 程序 | `$B --seed 16 --root "$PLAY" --save … check rin persuasion --dc 15` | 0 | `1d20(19)+4=23 vs DC 15 PASS` |
| 9 | 成功后果（玩家可见） | DM | `reveal add "Tamsin 会在月升时开北门…" --source "Persuasion 23 vs DC 15" --tag npc:E-001`；`memory add "Tamsin 欠队伍一次放行…" --tag npc:E-001`；`log` 叙事 | 0/0/0 | `揭示 #1`、`M-001` |
| 10 | 隐藏线索（未揭示） | DM | `secret add "Vess"`；`entity add --type npc --name Vess --dm-only`；`guard "Tamsin 把 Vess 的封蜡账本推到柜台下。"` | 0/0/**1** | guard 报「剧透词：Vess」，要求改写 |
| 11 | 揭示线索 | DM | `check rin insight --dc 13`（seed 1 → `17+2=19 PASS`）后 `reveal add "Tamsin 的账本上有收债人 Vess 的封蜡…"` | 0/0 | 再跑 `guard` → `clean`；`reveal check Vess` → `#2 …` |
| 12 | 关系记账（未完成） | DM | `relation add --type ally --from Rin --to Tamsin --source …` | **1** | `没有实体 Rin`；PC 不是实体，见 §2.4 |
| 13 | 请求被拒（Unwilling） | DM | 玩家改口要保险箱钥匙；DM 裁定 **Unwilling**，不检定；`log` 一行 | 0 | 日志 22 → 23 行，**没有**新增 `检定` 行 |
| 14 | 重复提交（重试去重） | 程序 | 再跑一次 `check rin persuasion --dc 15`（seed 16） | 0 | 日志多一行；`reveal list` 仍 2 条、`memory list` 仍 1 条——**后果没有重复应用** |
| 15 | 跨会话核对 | 程序 | 新建 `Sessions/2026-12-02-session-01.md`；`checkpoint "<交班文本>"`；`start --no-pdf2md` | 0/0/0 | 摘要「玩家已知」2 条、「关键记忆」M-001、「世界时间」Day 1 night 1 天、「最后存档点」有交班文本；`check` → `integrity: OK` |

**这一段证明了什么（实测）**：请求确认、DM 设态度与 DC、程序掷骰、失败/成功后果、拒绝分支、24 小时冷却的**时钟侧**、未揭示线索的 guard/reveal 过滤、跨会话读回，都可用现有命令完成，且后果只由 DM 写一次。
**这一段没有证明（提案）**：程序不知道 Tamsin 的态度是 Indifferent，也不会因为我们写了 `log` 就自动给优势/劣势；24 小时冷却靠 DM 记得推进时钟；重复检定靠 DM 不再写后果。

### 3.2 2014（5e SRD）对照：同一谈判，没有态度表

| # | 环节 | 实际动作 | 退出 | 观察 |
| --- | --- | --- | --- | --- |
| 1 | 记录请求与裁定 | `log "玩家确认请求：今晚借北门过桥…DM 记录：SRD 5.1 无 NPC 态度条目，按 Charisma (Persuasion) 裁定 DC 15。"` | 0 | 2014 没有默认 DC 或态度可援引 |
| 2 | 第一次检定（失败） | `check bram persuasion --dc 15`（seed 7） | 0 | `1d20(9)+4=13 vs DC 15 FAIL` |
| 3 | 失败，无冷却规则 | `log "…SRD 5.1 没有重试冷却规则，是否允许马上再谈由 DM 裁定。"` | 0 | — |
| 4 | DM 允许当场重谈（成功） | `check bram persuasion --dc 15`（seed 16） | 0 | `1d20(19)+4=23 vs DC 15 PASS` |
| 5 | 后果入账 | `reveal add "Tamsin 允许队伍今晚过一次北门。" --source "Persuasion 23 vs DC 15"` | 0 | `揭示 #1` |
| 6 | 跨场读回 | `start --no-pdf2md` | 0 | 摘要含 1 条已知；没有态度/冷却字段可读 |

**结论**：2014 的同一段叙事只需要「DM 裁定 + `check` + `reveal`/`log`」，不需要也不应该假装有 2024 的态度表；两版可共用的是**流程**（请求确认 → 裁定 → 掷骰 → 记账），不是**态度和 DC 表**。

### 3.3 拒绝、失败、重试与隐藏线索：实测 / 提案分界

| 场景 | 当前实测行为 | 首包提案（待批准） |
| --- | --- | --- |
| 请求不成立（Willing/Unwilling，2024） | DM 不掷骰，只 `log`；程序无感知（§3.1 #13） | playbook 固定「Unwilling 不检定、不揭示」；2024 只在 Hesitant 进入 `check` |
| 检定失败 | 程序只报 FAIL 并记日志；DM 写失败叙事；不写 `reveal`（§3.1 #5–#6） | 失败不自动产生后果；DM 只写玩家能观察到的事实 |
| 重试（立即） | 程序允许：探针副本连续两次同命令都退出 0，时钟不变（§5 #25–#26 前的 §5 #33–#34） | 2024：DM 用 `time advance --hours 24` 表示冷却；2014：DM 明示是否允许重谈。**不新增冷却字段**（除非 D-4 选 B） |
| 重试（重复应用后果） | **不会**：后果只由 `reveal`/`memory` 写入，重跑 `check` 不触发写入；实测重跑后 `reveal list` 仍 2 条、`memory list` 仍 1 条（§3.1 #14） | 保持「程序只掷骰、不写后果」；未来若加自动后果，必须有幂等键（D-4） |
| 隐藏 NPC 事实 | `entity --dm-only` 在 `entity list` 默认隐藏、`entity show` 拒绝；但 `relation list/context` 会打印隐藏端点（§2.4） | 先修端点过滤（D-6）；在此之前 playbook 禁止把 `relation list` 原文贴给玩家 |
| 未揭示线索 | `guard` 对草稿报剧透词并退出 1；`reveal check` 报 `NOT REVEALED`；揭示后 `guard` 自动 clean（§3.1 #10–#11） | 保持一致：揭示前不命名；`guard` 只是提醒，不是语义级判定 |
| 群体交涉 | 无 | 不在首批；`check` 只针对单个角色卡 |

### 3.4 跨会话核对：哪些事实真的留下来了

【实测】在新会话文件上运行 `start --no-pdf2md`，摘要直接给出：

- 「玩家已知」：`reveal #1`（放行承诺）与 `reveal #2`（Vess 的封蜡）——两条都是玩家可见事实。
- 「关键记忆」：`M-001`（Tamsin 欠一次放行）——跨场约定。
- 「世界时间」：Day 1 / night / 已过 1 天——24 小时冷却的时间侧。
- 「最后存档点」：`checkpoint` 写入的交班文本。
- 「存档校验」：`integrity: OK`。

另外：`knowledge context Tamsin` 把揭示、记忆与关系按来源列出；`entity list` 在玩家视图隐藏 Vess；`guard` 在揭示前后给出相反结果。**态度本身没有被持久化**，下一场只能从日志/记忆文本重建——这是 D-1 要定的第一件事。

## 4. AC-3：最小实现边界、验收条款与需批准的行为

### 4.1 权限与记录模型（提案）

| 对象 | 权威 | 首包记录位置 | 不做什么 |
| --- | --- | --- | --- |
| 请求文本 | 玩家确认后的原话 | `log` 一行（可含玩家可见版本） | 不新增「请求对象」schema |
| NPC 态度 | **DM**，不是程序 | 2024：`log` 记 Friendly/Indifferent/Hostile；2014：只记「无态度表，按情境裁定」 | 不让程序从语气或文本推断态度 |
| DC 与检定 | DM 定 DC；程序掷骰 | `check --dc`；DC 是否展示由 `settings dice` 与 DM 决定 | 不自动套 2024 默认 DC（须 D-5 批准） |
| 成功/失败后果 | DM | `reveal add`（玩家可见事实）、`memory add`（长期约定）、`log`（场景变化） | 程序不自动写后果 |
| 隐藏线索 | DM | `secret add` + `entity --dm-only` + `reveal check`/`guard` | 不在玩家视图暴露 dm-only 端点（D-6） |
| 重试 | DM 按版裁定 | 2024：`time advance --hours 24`；2014：明确口头规则 + `log` | 不把「重跑 check」当成新后果 |

### 4.2 最小实现边界

**v0（建议先做，0 行代码）**：把 §3 的流程写成 DM playbook（可放 `LetsPlay/docs/` 或 rulings 草案），明确两版分支：
- 2024：Hesitant 才 `check`；默认 DC 15/Int 取高由 DM 采；失败后先 `time advance --hours 24` 再重谈；Willing/Unwilling 不掷骰。
- 2014：DM 自定 DC 与是否允许重谈；不援引 2024 态度表。
- 所有后果只由 DM 写一次；隐藏线索走 `secret`/`dm-only`/`reveal`。

**v1（需批准，候选，不预设）**：
- 方案 A（纯文档）：不加 schema，只把 playbook 与裁定写进公开文档。
- 方案 B（最小字段）：给 NPC 实体加可选 `attitude` 字段（`friendly|indifferent|hostile`），`entity show` 显示、`check --attitude` 自动映射 `--adv/--dis`；**不改关系类型**。
- 方案 C（完整）：B + 玩家实体类型或关系端点扩展 + 重试令牌 + 自动后果（代价最高，不建议首包）。

**明确不做**：群体交涉、雇佣/经济、Downtime、Bastions、自动语气/意图识别、自动改写 NPC 台词、把 2014 PHB 的 Social Interaction 文本内置。

### 4.3 拟后续实现 AC（草案，仅供所有者拆分）

**AC-S1（态度可记录且不越权）**：若批准方案 B，`entity add --attitude` 只接受三态；`entity show` 在玩家视图不输出 DM-only 实体；态度缺失时沿用现有行为（无修正）；`check` 不因态度自动改 DC。
**AC-S2（检定不写后果）**：`check` 仍只掷骰与记日志；任何「成功即 reveal」的自动化必须另有 AC 与幂等键，且默认关闭。
**AC-S3（过滤一致）**：`relation list/context`、`knowledge context`、`entity list` 对同一 DM-only 端点给出一致结论；新增回归覆盖「关系指向 dm-only 实体」。
**AC-S4（重试语义）**：2024 的 24 小时只作为 DM 操作提示（或经批准的冷却字段）；2014 不自动锁；重复提交不得重复写 `reveal`/`memory`。
**AC-S5（两版隔离）**：2014 与 2024 的态度、默认 DC、重试规则分别按版本分支；不得把 2024 默认 DC 应用到 2014。

### 4.4 需要项目所有者批准的行为

| ID | 问题 | 现状 | 建议 |
| --- | --- | --- | --- |
| D-1 | 态度是否持久化到存档？ | 无字段；只能写日志/记忆文本 | **建议方案 B**（可选 `attitude` 字段），否则跨场只能靠文本重建；需批准 schema 变化 |
| D-2 | 玩家角色如何进入关系台账？ | PC 不是实体；`relation add --from Rin` 失败 | **建议新增实体类型 `character` 或允许 relation 端点引用角色卡 id**；需批准 schema/语义变化 |
| D-3 | 态度是否自动映射优势/劣势？ | 不映射；`--adv/--dis` 靠 DM | 建议仅在方案 B 内自动映射，且输出标明来源（2024 态度 / 2014 DM 裁定） |
| D-4 | 重试冷却是否程序化？ | 无冷却、无幂等键 | **建议首包不程序化**（DM + `time advance`）；若要做，必须加提交令牌与持久化位置 |
| D-5 | 2024 默认 DC 是否自动计算？ | DM 手输 | 建议只提示「默认 15 或 Int 取高」，不自动替 DM 决定 |
| D-6 | `relation list/context` 泄漏 dm-only 端点是否修？ | 实测泄漏；`knowledge` 正确 | **建议开独立实现任务修复**（属代码缺陷；本单禁改源码） |
| D-7 | 成功是否自动 `reveal`？ | 不自动 | 建议保持手动：后果由 DM 判断哪些可见 |
| D-8 | DC 是否对玩家显示？ | `settings dice` 控制骰值与 DC 展示 | 建议社交暗检定沿用 `settings dice off`，DC 不进入玩家可见文本 |

### 4.5 负向设计（必须保持拒绝/不变）

- 请求未被玩家确认 → 不掷骰、不写后果（流程约束，程序不强制）。
- Unwilling（2024）→ 不做检定；不得用检定结果强行改变阵营或本性。
- 失败 → 不写 `reveal`；不把「没发现」说成「没有线索」。
- 重试 → 不重复写 `reveal`/`memory`；2024 冷却未到不得再掷（DM 约束）。
- 隐藏 NPC / 未揭示线索 → 玩家视图不输出专名；在 D-6 修复前，`relation list/context` 不作为玩家材料。
- 2014 → 不自动套 2024 态度、默认 DC 或 24 小时规则。
- 群体、雇佣、经济 → 本单不设计；不得由本报告推出实现授权。

## 5. 证据索引（命令 / 退出码 / 观察）

`$PLAY` = 临时游玩目录；`$B` = `LetsPlay/bin/talkdnd.exe`（1.8.0，build-artifacts `46570586518` / `fd244063`）。下表命令均真实执行；`--seed` 仅用于合成取证，日志会标注「测试种子」。

| # | 命令（省略 `--root "$PLAY" --save 2026-12-01-01`） | 退出 | 观察 |
| --- | --- | --- | --- |
| 1 | `$B entity add --type npc --name Tamsin --alias "the toll-keeper"` | 0 | `E-001 npc Tamsin` |
| 2 | `$B scene "Greybank waystation - bridge gate"` | 0 | 场景写入；打印 known（0 条） |
| 3 | `$B log "玩家确认请求：…"` | 0 | 会话日志一行 |
| 4 | `$B log "DM 裁定：…indifferent…DC 15…"` | 0 | 会话日志一行 |
| 5 | `$B --seed 7 check rin persuasion --dc 15` | 0 | `1d20(9)+4=13 vs DC 15 FAIL` |
| 6 | `$B log "结果（失败）：…"` | 0 | 失败叙事；无 reveal |
| 7 | `$B time enable` | 0 | 创建 `world-time.yaml` |
| 8 | `$B time set --date "Day 1" --phase night` | 0 | 日期/时段写入 |
| 9 | `$B time advance --hours 24` | 0 | `已过天数 0 → 1` |
| 10 | `$B --seed 16 check rin persuasion --dc 15` | 0 | `1d20(19)+4=23 vs DC 15 PASS` |
| 11 | `$B log "结果（成功）：…"` | 0 | 成功叙事 |
| 12 | `$B reveal add "Tamsin 会在月升时开北门…" --source "Persuasion 23 vs DC 15" --tag npc:E-001` | 0 | `揭示 #1` |
| 13 | `$B --seed 1 check rin insight --dc 13` | 0 | `1d20(17)+2=19 vs DC 13 PASS` |
| 14 | `$B memory add "Tamsin 欠队伍一次放行…" --tag npc:E-001` | 0 | `M-001` |
| 15 | `$B relation add --type ally --from Rin --to Tamsin …` | **1** | `没有实体 Rin` |
| 16 | `$B entity add --type npc --name Vess --dm-only` | 0 | `E-002 npc Vess` |
| 17 | `$B secret add "Vess" --note "…"` | 0 | 秘密词入档 |
| 18 | `$B guard "Tamsin 把 Vess 的封蜡账本推到柜台下。"` | **1** | `剧透词：Vess` |
| 19 | `$B reveal check "Vess"` | 0 | `NOT REVEALED: …` |
| 20 | `$B reveal add "Tamsin 的账本上有收债人 Vess 的封蜡…" --source "Insight 19 vs DC 13"` | 0 | `揭示 #2` |
| 21 | `$B guard "Tamsin 把 Vess 的封蜡账本推到柜台下。"` | 0 | `guard: clean` |
| 22 | `$B reveal check "Vess"` | 0 | 返回 `#2 …` |
| 23 | 再跑 `$B --seed 16 check rin persuasion --dc 15` | 0 | 日志多一行；`reveal list` 2 条、`memory list` 1 条不变 |
| 24 | `$B check`（无参数审计） | 0 | `integrity: OK` |
| 25 | `$B --seed 5 check rin persuasion --dc 18 --adv` | 0 | `1d20(4,7 adv→7)+4=11 vs DC 18 FAIL` |
| 26 | `$B --seed 5 check rin persuasion --dc 18 --dis` | 0 | `1d20(4,7 dis→4)+4=8 vs DC 18 FAIL` |
| 27 | `$B start --no-pdf2md` | 0 | 摘要含 2 条已知、M-001、世界时间、存档点；完整性 OK |
| 28 | `$B relation add --type knows --from Tamsin --to Vess …`；`relation list` | 0 | `R-001 knows Tamsin → Vess`；**默认视图也显示 Vess（dm-only 端点泄漏）** |
| 29 | `$B entity show Vess` | **1** | `E-002 是 DM-only 实体；不在玩家视图输出` |
| 30 | `$B relation context Tamsin` | 0 | 显示 R-001（同一泄漏） |
| 31 | `$B knowledge context Tamsin` | 0 | `关系：无`（knowledge 正确隐藏 dm-only 端点） |
| 32 | `$B log rolls --last 4` | 0 | 4 条检定记录，含重复的 PASS |
| 33 | `$B checkpoint "Roleplay handoff: …"`；`start` 的「最后存档点」 | 0 | 交班文本写入并读回 |
| 34 | 探针副本：连续两次 `$B --seed 15 check rin persuasion --dc 15`；`time show` | 0/0/0 | 两次都 PASS；时钟不变（无程序化冷却） |
| 35 | 探针副本：`check ghost persuasion` / `check rin friendship` / `check rin persuasion --ability str` | 1/1/1 | 未知角色 / 未知检定 / 错误参数均拒绝 |
| 36 | 探针副本：`check rin persuasion --dc abc` | **2** | clap 拒绝非数字 DC |
| 37 | 2014 档：`entity add`、`log`、`check bram persuasion --dc 15`（seed 7 / 16）、`reveal add`、`start` | 0（除注明） | FAIL 13 → PASS 23；摘要只有 1 条已知，无态度/冷却可读 |

**证据矩阵**：九字段矩阵按 Issue 正文验收表在 PR 评论发布（`ac_id` / `method` / `expected` / `actual` / `status` / `environment` / `commit_sha` / `evidence_ref` / `notes`），`commit_sha` 绑定本报告所在提交的完整 head SHA；本报告只提供可复现命令与观察，不另立字段定义。

## 6. 风险、回退与决策请求

- **回退**：本单只新增本文件，回退即删除/还原单文件；不改规则、存档 schema、源码或章程。
- **风险 1（文档与实现不一致，实测）**：`relation list` / `relation context` 不隐藏 DM-only 端点，而 [`knowledge.md`](../../LetsPlay/docs/knowledge.md) 第 58 行与 [`entities.md`](../../LetsPlay/docs/entities.md) 第 85 行承诺整条关系隐藏；`knowledge context` 的行为是对的。若首包 playbook 指导 DM 用 `relation list` 作玩家材料，会泄漏隐藏 NPC 名字。**建议开独立实现任务修复（D-6）**，本单不改代码。
- **风险 2（态度只留在文本）**：不持久化态度时，下一场的 DM 必须从日志/记忆重建，容易漂移；这是 D-1 的核心取舍。
- **风险 3（PC 不在关系台账）**：`relation add --from Rin` 已实测失败；若用「把 PC 登记成 npc」绕过，会污染实体类型语义。必须由 D-2 决定。
- **风险 4（重试重复记账）**：程序没有幂等键；只要 DM 在每次重试后重复 `reveal`/`memory`，就会重复应用后果。playbook 必须写「一次请求只写一次后果，重掷不重写」。
- **风险 5（两版混用）**：2024 的默认 DC 与 24 小时不得套到 2014；2014 的 DM 裁定也不得被描述成「SRD 规则」。
- **未测（NOT_RUN）**：真实玩家桌面的确认流程；macOS/Linux 上的写入与锁行为；长战役中多次谈判的累积；群体交涉；语义级剧透（guard 只做词面匹配）；真实规则书（非 SRD）的 2014 Social Interaction 章节（版权，不取证）；真实存档上的迁移/回退。
- **需要所有者决定**：D-1 态度是否持久化；D-2 PC 如何进入关系；D-3 态度→优势/劣势是否自动；D-4 重试冷却是否程序化；D-5 2024 默认 DC 是否自动；D-6 是否立刻修 dm-only 端点泄漏；D-7 成功是否自动 reveal；D-8 DC 显示政策。**首包范围（playbook v0，不新增 schema/命令）只是待批准建议，是否采用、是否先做 D-6 修复由所有者拍板；本报告不构成开工授权。**
