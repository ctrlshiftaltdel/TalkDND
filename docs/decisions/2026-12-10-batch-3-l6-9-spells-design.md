# Batch 3：L6–9 高环法术结构化设计（B4a / B4b）

> 状态：**设计定稿**；**B4a 与 B4b 均已实现**（2026-12-10）。
> 日期：2026-12-10。基线：`v1.14.0`（`6d280fa`）。跟踪 Issue：[#556](https://github.com/ctrlshiftaltdel/TalkDND/issues/556)。
> 承接 [SPELLCASTING.md §12](../SPELLCASTING.md)（Batch 2，L3–L5）。分类口径、每个 PR 的固定要求与「不弱化测试」沿用 §12.4；区域内核的几何、触发与升环规则见 §11.2–§11.4。本文只写 L6–9 的新增内容与待裁定点，不重复 §11 / §12。

## 1. 为什么单独成批

- 两版手写层目前只有 L0–L5：2014 共 77 个、2024 共 78 个，**L6–9 的结构化条目为 0**；随包 SRD 的 L6–9 条目（2014 共 82 条、2024 共 84 条）只能走 `manual`。
- 11–20 级施法者的 6–9 环法术因此全部要 DM 手动结算。本批只收「现有 `Effect` 词汇或现有区域内核可以表达」的 12 个，按 §12 的口径分为 **S（瞬时，B4a）** 与 **Z（持续区域，B4b）**；需要引擎小扩展的留给 §7 的 B5 候选。- 来源只限随包 SRD（CC-BY-4.0）。`manual` 逐字复制各自 pack；文本可信度按 §12.6 的全量审计——本批 12 个法术都不在那份「实质性出入」清单里，属于「pack 对照」一级，差异可以在随包文本里逐字指出。

## 2. B4a：瞬时法术（S 类，8 个）

| 法术 | 环 | 2014 | 2024 | 数据形状（两版相同的部分） | 未自动化子句 |
|------|----|------|------|----------------------------|--------------|
| `circle-of-death` | 6 | 60 尺半径球，CON 豁免，**8d6** 黯蚀半伤；每环 **+2d6** | 同形，**8d8**，每环 **+2d8** | `target: zone` + `sphere 60`；`Save` + `Damage`；`dice_by_level` 7/8/9 环 | 无 |
| `disintegrate` | 6 | 单体，DEX 豁免，**10d6+40** 力场（成功不减半）；每环 +3d6 | 同 | `target: creature, side: enemy, count: 1`；`Save`（无 `half`）+ `Damage {dice: "10d6+40"}` | 化为灰烬、物品与力场造物（DEC-B4-7） |
| `freezing-sphere` | 6 | 60 尺半径球，CON 豁免，10d6 冷冻半伤；每环 +1d6；职业表只有 **wizard** | 同数值；职业表 **sorcerer、wizard** | `target: zone` + `sphere 60`；射程 300 | 冻结水面、延迟投掷（DEC-B4-18） |
| `heal` | 6 | 60 尺内单体恢复 **70** HP；每环 +10；学派 **evocation**；结束失明、失聪与疾病；对构装 / 不死无效 | 同数值；学派 **abjuration**；结束 Blinded、Deafened、Poisoned | `target: creature, side: ally, count: 1`；`Heal {dice: "70"}` + `RemoveCondition`；`dice_by_level` 80/90/100 | 疾病、构装 / 不死（DEC-B4-4、DEC-B4-5） |
| `finger-of-death` | 7 | 单体，CON 豁免，**7d8+30** 黯蚀半伤；被杀的人形生物在你的下个回合开始时成为僵尸 | 同数值；僵尸跟随你的口头命令 | `target: creature, side: enemy, count: 1`；`Save` + `Damage`；**不写 `upcast`** | 丧尸（DEC-B4-7） |
| `fire-storm` | 7 | 至多十个 10 尺立方（自行排列），DEX 豁免，7d10 火焰半伤；点燃易燃物 | 同；另可让植物不受影响 | `target: zone` + `cube 30`（DEC-B4-1）；**不写 `upcast`** | 自由排列、点燃（DEC-B4-1） |
| `sunburst` | 8 | 60 尺半径球，CON 豁免，12d6 光耀半伤；失败者 **Blinded 1 分钟**，每回合结束可再豁免；**不死与软泥的豁免带劣势**；驱散法术黑暗 | 同；没有劣势条款；职业表多 **cleric** | `target: zone` + `sphere 60`；`Save {half}` + `Damage` + `ApplyCondition(blinded, save_ends end_of_turn)`；**不写 `upcast`** | 生物类型劣势、驱散黑暗（DEC-B4-8） |
| `meteor-swarm` | 9 | 四个落点各 40 尺半径球，DEX 豁免，**20d6 火焰 + 20d6 钝击** 半伤；多个球重叠只影响一次；射程 1 英里 | 同 | `target: zone` + `sphere 40`（DEC-B4-2）；`Save {half}` + 两段 `Damage`；`range: 5280`（DEC-B4-17）；**不写 `upcast`** | 另外三个落点、物品（DEC-B4-2） |

材料成分：`circle-of-death` 是 500 GP 的黑珍珠粉（不消耗，必须声明 `--material`）；`disintegrate`、`freezing-sphere`、`wall-of-ice`、`wall-of-thorns` 的材料不消耗也没有价格（只提示）；其余只有 V、S。两版的材料描述各自逐字取自 pack（例如 `sunburst` 2014 多一项「火」）。

升环表只写基础环以上的键（与 `cone-of-cold` 同形）：`circle-of-death` 2014 `{7: 10d6, 8: 12d6, 9: 14d6}`、2024 `{7: 10d8, 8: 12d8, 9: 14d8}`；`disintegrate` `{7: 13d6+40, 8: 16d6+40, 9: 19d6+40}`；`freezing-sphere` `{7: 11d6, 8: 12d6, 9: 13d6}`；`heal` `{7: "80", 8: "90", 9: "100"}`。

## 3. B4b：持续区域（Z 类，4 个）

四个都复用 §11 的区域内核，**零引擎改动**。

| 法术 | 环 | 几何 | 触发 | 标签 | 升环 |
|------|----|------|------|------|------|
| `blade-barrier` | 6（cleric，专注 10 分钟，射程 90） | 直墙 100 尺长 × 20 尺高；`--ring` 环墙直径 60 尺 | **2014**：`on_enter` + `on_turn_start`，DEX 半伤 **6d10 斩击**；**2024**：`on_appear` + `on_enter` + `on_turn_end`，DEX 半伤 **6d10 力场**，每回合一次（`fired`） | `difficult_terrain` | 不写（DEC-B4-3） |
| `wall-of-ice` | 6（wizard，专注 10 分钟，射程 120） | 直墙 100 尺 × 10 尺高（十块 10 尺面板）；`--ring` 直径 20 尺（穹顶 / 球） | `on_appear`：DEX 半伤 10d6 冷冻（两版相同） | `blocks_movement` | `{7: 12d6, 8: 14d6, 9: 16d6}`（只换出现伤害，DEC-B4-15） |
| `wall-of-thorns` | 6（druid，专注 10 分钟，射程 120） | 直墙 60 尺长 × 10 尺高；`--ring` 直径 20 尺 | `on_appear`：DEX 半伤 **7d8 穿刺**；`on_enter` + `on_turn_end`：DEX 半伤 **7d8 斩击**（两版相同；2024 每回合一次） | `difficult_terrain` + `speed_halved`（DEC-B4-12） | `{7: 8d8, 8: 9d8, 9: 10d8}`（三处主骰同为 7d8，`replace_all_main_dice` 全部替换） |
| `incendiary-cloud` | 8（专注 1 分钟，射程 150） | `sphere 20` | `on_appear` + `on_enter` + `on_turn_end`：DEX 半伤 10d8 火焰；`auto_move_away_ft: 10`；**2024** 另有 `enter_on_moved_into: true` | `heavily_obscured` | 不写（DEC-B4-3） |

两版的 `blade-barrier` 触发时机不同，是本批唯一的真实时机差异；2014 文本没有「出现时」触发（已经在墙里的生物在自己的回合开始时触发），2024 文本有。两版都没有升环段落。职业表：`incendiary-cloud` 2014 是 sorcerer、wizard，2024 多 **druid**。

## 4. 待裁定点（DEC-B4）

默认做法已定；实现时如要偏离须先改本表。

| ID | 问题 | 默认做法 |
|----|------|----------|
| DEC-B4-1 | `fire-storm` 的十个 10 尺立方可以自由排列 | 固定近似为 `cube 30`：5 尺格上 36 格，接近原文的 40 格；自由排列与点燃易燃物写 `notes`，由 DM 裁定 |
| DEC-B4-2 | `meteor-swarm` 有四个落点 | 一次施放只建一个 `sphere 40`；另外三个落点由 DM 手动结算，`notes` 明示 |
| DEC-B4-3 | 随包文本没有升环段落的四个法术（`finger-of-death`、`fire-storm`、`sunburst`、`blade-barrier`） | 不写 `upcast`；`--slot` 升环走既有 `UPCAST NOT MODELED` + `--confirm-manual` 路径（同 `hold-monster`）。不为随包文本补写升环段落 |
| DEC-B4-4 | `heal` 结束的条件两版不同 | 两版各写各的 `RemoveCondition`：2014 `blinded`、`deafened`；2024 `blinded`、`deafened`、`poisoned`。2014 的「疾病」没有条件模型，写 `notes` |
| DEC-B4-5 | `heal` 2014 对构装与不死生物无效 | `notes`；不做生物类型过滤（同 DEC-B3-4） |
| DEC-B4-6 | `disintegrate` 与 `finger-of-death` 带固定加值 | `dice` 写 `10d6+40` / `7d8+30`，升环表写 `13d6+40` …；骰引擎已支持固定加值，`content check` 的升环表校验按现有规则执行 |
| DEC-B4-7 | `disintegrate` 化为灰烬、`finger-of-death` 的丧尸 | `notes`：降到 0 HP 后的处置与用 `combat-sim add` 加入丧尸由 DM 完成；引擎不在这里生成生物 |
| DEC-B4-8 | `sunburst` 2014 不死与软泥的豁免劣势、驱散黑暗 | `notes`：`Save` 没有按生物类型的劣势谓词，区域驱散也没有通用入口 |
| DEC-B4-9 | `blade-barrier` 提供四分之三掩护 | `notes`：`ZoneSpec` 没有掩护字段（同 DEC-B2-12 对 `Opaque` 的处理方式） |
| DEC-B4-10 | `blade-barrier` 两版触发时机不同 | 只在数据里区分（见 §3）；「生物在回合开始时在墙里、同回合又再次进入」按区域内核的 `fired` 近似只结算一次（同 Wall of Fire 的 as-built 注） |
| DEC-B4-11 | `wall-of-ice` 的穹顶 / 球形状与结构 HP | 直墙 `line 100` + `height_ft 10`、环墙 `ring_diameter_ft 20`；`blocks_movement`。AC 12、每 10 尺 30 HP、易火伤（2024 另有冷 / 毒 / 心灵免疫）、破口后的寒冷气流、「出现时把生物推向一侧」都写 `notes` |
| DEC-B4-12 | `wall-of-thorns` 穿墙时每 1 尺要花 4 尺移动 | `tags: [difficult_terrain, speed_halved]` 叠加：速度减半、每尺两倍消耗，合计四倍。契约测试必须证明速度 30 的生物一个回合只能穿过一格 5 尺的墙（花 20 尺）；做不到就停下报告，不改测试 |
| DEC-B4-13 | `wall-of-thorns` 挡视线 | `notes`：`Opaque` 仍被 `content check` 拒绝（DEC-B2-12） |
| DEC-B4-14 | `wall-of-thorns` 直墙高 10 尺、环墙高 20 尺 | `ZoneSpec.height_ft` 只有一个值：取 10；环墙按 10 尺高近似，`notes` 明示 |
| DEC-B4-15 | `wall-of-ice` 升环时两种伤害按不同步长增长 | 只给出现伤害写 `dice_by_level`（+2d6）；破口后的寒冷气流（+1d6）没有建模 |
| DEC-B4-16 | `incendiary-cloud` 的移动方向可选、风速消散 | 沿用 DEC-B3-9：按「远离施法者」漂移 10 尺；方向选择与风写 `notes`；2024 开 `enter_on_moved_into` |
| DEC-B4-17 | `meteor-swarm` 射程 1 英里，随包 `range` 被解析成 `1` | 手写层写 `range: 5280`（英尺） |
| DEC-B4-18 | `freezing-sphere` 的冻结水面与延迟投掷 | `notes`，由 DM 裁定 |

## 5. 契约测试矩阵

每个法术至少 2 个正例（基础施放、升环或边界）与 2 个负例（非法目标、缺槽、材料、同回合）；持续区域另加触发与生命周期用例。两版各跑一遍，断言里的数值取自 §2 / §3 的表格。

| 用例 | 法术 | 断言要点 |
|------|------|----------|
| B4-01 | `circle-of-death` | 基础施放：区域内每个生物各做一次 CON 豁免；失败 8d6（2014）/ 8d8（2024），成功一半 |
| B4-02 | `circle-of-death` | `--slot 7` 扣 7 环位；主骰换成 10d6 / 10d8；`--slot 8`、`--slot 9` 同理 |
| B4-03 | `circle-of-death` | 没有 6 环位时拒绝且不写盘；不带 `--material` 时拒绝（500 GP 材料） |
| B4-04 | `disintegrate` | 单体 DEX 豁免；失败 10d6+40，成功 0；非敌对目标拒绝 |
| B4-05 | `disintegrate` | `--slot 9` 用 19d6+40；`dice_by_level` 缺键时引擎拒绝猜测的行为不被破坏 |
| B4-06 | `freezing-sphere` | 基础 10d6 半伤；`--slot 8` 为 12d6；职业表 2014 只有 wizard、2024 有 sorcerer |
| B4-07 | `heal` | 恢复 70（不超过上限）；带 `blinded` / `deafened` 的目标在两版都被解除；`poisoned` 只在 2024 被解除 |
| B4-08 | `heal` | `--slot 8` 恢复 90；学派 2014 evocation、2024 abjuration |
| B4-09 | `finger-of-death` | 基础 7d8+30 半伤；没有升环表时 `--slot 8` 走 `UPCAST NOT MODELED` |
| B4-10 | `fire-storm` | 基础 7d10 半伤；落点是 `cube 30`；`notes` 含未自动化说明 |
| B4-11 | `sunburst` | 失败：12d6 + `blinded`；回合结束的重复豁免成功后条件移除 |
| B4-12 | `sunburst` | 成功：一半伤害且没有 `blinded`；2014 的劣势条款只出现在 `notes` |
| B4-13 | `meteor-swarm` | 失败：两段伤害（20d6 火焰 + 20d6 钝击）；成功：两段都减半 |
| B4-14 | `meteor-swarm` | `range` 为 5280；无 9 环位时拒绝 |
| B4-15 | `blade-barrier` | 2014：进入墙与回合开始在墙内都触发，斩击 6d10 半伤；2024：出现时、进入、回合结束触发，力场 6d10 |
| B4-16 | `blade-barrier` | 2024 的「每回合一次」：同一回合进入并结束回合只结算一次；专注结束时区域移除 |
| B4-17 | `blade-barrier` | `--ring` 建直径 60 尺的环墙；墙高 20 尺；区域格是困难地形 |
| B4-18 | `wall-of-ice` | 出现时 DEX 半伤 10d6；墙格阻挡移动；`--slot 8` 出现伤害为 14d6 |
| B4-19 | `wall-of-ice` | 材料（石英）只提示不扣费；专注结束时区域移除 |
| B4-20 | `wall-of-thorns` | 出现时穿刺 7d8；进入与回合结束时斩击 7d8；`--slot 7` 三处都是 8d8 |
| B4-21 | `wall-of-thorns` | DEC-B4-12：速度 30 的生物一回合只能穿过一格墙 |
| B4-22 | `incendiary-cloud` | 出现 / 进入 / 回合结束 DEX 半伤 10d8；施法者后续回合开始时远离 10 尺 |
| B4-23 | `incendiary-cloud` | 2024：区域移到生物身上算进入；2014：不算 |
| B4-24 | 全部 | `content check` 两版 0 error；`metadata_set_is_exactly_the_handwritten_spells` 的精确集合扩展为 2014 85 / 2024 86（B4a）再扩展为 89 / 90（B4b） |
| B4-25 | 全部 | `manual` 与各自 pack 逐字一致；2014 的 12 个生成占位从 `2014/srd/srd-spells.yaml` 删除 |

## 6. 每个 PR 的要求

沿用 §12.4，另加：

- **B4a 与 B4b 分两个 PR**：B4a 是纯数据，B4b 复用区域内核；先合 B4a。
- **`spell_data.rs` 的精确集合断言只扩展不放宽**：`EXPECTED_2014` / `EXPECTED_2024` 逐条补齐（等级、学派、成分、职业表、升环文本与骰表都要断言），不把新条目排除在断言外。
- **`docs/SPELLCASTING.md` 只加指针**：该文件已接近 `check-leaks` 的单文件上限（307,200 字节），Batch 3 的设计与 as-built 记录都写在本文件；主文档 §12 增加一行指向这里，并顺手把 §1.4 的手写法术计数改成当前值。
- **玩家文档**：`LetsPlay/docs/spellcasting.md` 在实现 PR 里补上这 12 个法术与它们的未自动化子句。

**B4a as-built（2026-12-10）。** 八个瞬时法术（`circle-of-death`、`disintegrate`、`freezing-sphere`、`heal`、`finger-of-death`、`fire-storm`、`sunburst`、`meteor-swarm`）进入两版手写层，2014 的八个生成占位从 `2014/srd/srd-spells.yaml` 删除，2024 由手写层覆盖 pack；`manual` 逐字复制各自 pack。两版差异只写在数据里：`circle-of-death` 2014 `8d6`/每环 `+2d6`、2024 `8d8`/`+2d8`；`heal` 学派 2014 `evocation` / 2024 `abjuration`，2024 多解除 `poisoned`；`freezing-sphere` 职业表 2014 只有 `wizard`、2024 加 `sorcerer`；`sunburst` 2024 职业表加 `cleric`。`finger-of-death`、`fire-storm`、`sunburst`、`meteor-swarm` 按 DEC-B4-3 不写 `upcast`，`--slot` 走既有 `UPCAST NOT MODELED` + `--confirm-manual` 路径；`fire-storm` 用 `cube 30` 近似十个 10 尺立方（DEC-B4-1），`meteor-swarm` 写 `range: 5280` 并一次只建一个 `sphere 40`（DEC-B4-2 / DEC-B4-17），`circle-of-death` 的 500 GP 黑珍珠粉不消耗但必须声明 `--material`。唯一与字母规定的偏差：2024 `circle-of-death` 的材料文本删去 pack 里的多余逗号，读作 `the powder of a crushed black pearl worth 500+ GP`（brief 明确要求）。手写层计数变为 2014 85 / 2024 86，`content check` 两版均 0 error（2014 256→247 warning、2024 21→21，新增条目没有引入 warning）。引擎、`STATE_SCHEMA_VERSION`、存档结构与依赖均未改动。

**B4b as-built（2026-12-10）。** 四个持续区域与墙法术（`blade-barrier`、`wall-of-ice`、`wall-of-thorns`、`incendiary-cloud`）进入两版手写层，全部复用既有区域内核，`tools/combat-sim/src` 与 `tools/talkdnd/src` 零改动；2014 的四个生成占位从 `2014/srd/srd-spells.yaml` 删除，`manual` 逐字复制各自 pack。两版差异只写在数据里：`blade-barrier` 2014 为 `on_enter` + `on_turn_start` / 6d10 斩击，2024 为 `on_appear` + `on_enter` + `on_turn_end` / 6d10 力场（每回合一次由 `fired` 近似，DEC-B4-10）；`incendiary-cloud` 仅 2024 开 `enter_on_moved_into`，职业表 2014 为 sorcerer、wizard，2024 加 druid。`wall-of-ice` 与 `wall-of-thorns` 只写出现伤害 / 三处主骰的升环表（DEC-B4-15），`blade-barrier` 与 `incendiary-cloud` 按 DEC-B4-3 不写 `upcast`，高环走 `UPCAST NOT MODELED` + `--confirm-manual`。几何按 §3：直墙 100/100/60 尺（`--ring` 60/20/20 尺），`blade-barrier` 高 20 尺、两面墙高 10 尺，`incendiary-cloud` 为 `sphere 20` 并在施法者下回合开始远离 10 尺漂移。契约测试 `tools/combat-sim/tests/structured_spells_b4b.rs` 覆盖 B4-15..B4-23 与 B4-25；B4-21 实测速度 30 的生物先花 5 尺接近，进入一格墙再花 10 尺，并因 `speed_halved` 损失 15 尺，整回合停在墙格内、无法当回合穿出（DEC-B4-12 的“一回合只能过一格”成立）。手写层计数变为 2014 89 / 2024 90；删除占位使 2014 `content check` warning 从 247 降到 243，2024 保持 21，均 0 error，新增数据未引入 warning。`STATE_SCHEMA_VERSION`、存档结构、引擎与依赖均未改动。

## 7. B5 候选（需要引擎小扩展，不在本批）

| 法术 | 需要的扩展 |
|------|------------|
| `harm` | 伤害不能把 HP 降到 1 以下、并按伤害削减 HP 上限 |
| `power-word-stun`、`power-word-kill`、`divine-word` | 「当前 HP ≤ N」谓词（现有只有百分比） |
| `chain-lightning` | 主目标之外的次级目标各自带骰的多骰升环 |
| `regenerate` | 每回合恢复 1 HP 的持续效果 |
| `delayed-blast-fireball` | 专注结束时引爆、伤害随回合累积 |
| `sunbeam` | 每回合可重新指向的线形区域 |
| `eyebite` | 专注期间每回合用一个动作影响新目标 |
| `arcane-sword`、`arcane-hand` | 召唤物 / 替换 statblock，按 §12.3 仍属 M3 |

## 8. 参考

- 区域内核：[SPELLCASTING.md §11](../SPELLCASTING.md)
- Batch 2 与待裁定点 DEC-B3：[SPELLCASTING.md §12](../SPELLCASTING.md)
- 随包文本审计：[SPELLCASTING.md §12.6](../SPELLCASTING.md)
- 项目章程：[../PROJECT-CHARTER.md](../PROJECT-CHARTER.md)
