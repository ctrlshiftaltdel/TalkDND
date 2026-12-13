# 施法

本页给 DM 与玩家使用：法术数据在哪、战斗内外怎么施法、哪些效果由程序自动结算、哪些必须 DM 手动，以及 2014/2024 两版差异。命令都在游戏文件夹里运行，`T=bin/talkdnd`、`CS=bin/combat-sim`（Windows：`bin\talkdnd.exe`、`bin\combat-sim.exe`）。引擎与数据格式的开发文档在游戏文件夹之外（仓库内的 combat-sim 开发文档），玩家不需要读；本页不重复规则原文，裁定依据是桌上的 SRD。

## 法术数据在哪

- `Rules/combat/2014/spells.yaml` 与 `Rules/combat/2024/spells.yaml` 是手写法术层。每条都带结构化 `spell` 元数据（环级、学派、施法时间、成分、材料、仪式、职业表、范围/持续文本、升环表、戏法成长表）。两版都含 Mending。
- 其余几百个 SRD 法术在 `Rules/combat/<edition>/srd/` 的 pack 里，**只有原文文本，没有结构化元数据**（tracked pack 未重新生成）。要新增结构化法术，改手写层（同 id 会覆盖 pack）。
- 角色的法术列表、准备与战斗块引用由 `talkdnd` 维护（见 `docs/character-data.md`）；`combat-sim` 只负责结算。

## 战斗内施法

```text
$CS cast <谁> <法术> [目标...] [--slot N] [--material "文本"] [--ignore-components]
$CS use  <谁> <法术> [目标...]            # 同参数；reaction/触发类用法
```

- 范围法术怎么指定目标：
  - 以点为中心的范围（Fireball、Shatter、Web、Faerie Fire、2024 Acid Splash、Moonbeam、Spike Growth、Wall of Fire）：在目标位置写一个生物名或 `x,y` 坐标作中心，例如 `cast Lila fireball "Guard 1"`、`cast Lila moonbeam 8,5`、`cast Lila spike-growth 10,8`、`cast Lila wall-of-fire 10,8 --side near`。
  - 以施法者为原点的锥形/立方/直线（Burning Hands、Cone of Cold、Thunderwave、Lightning Bolt）：写一个生物名作瞄准方向，例如 `cast Lila burning-hands "Guard 1"`；既不写名字、场景里也没有朝向时，程序报错并给出可直接照抄的用法。
  - 范围内的所有生物（包括队友）都会被结算；施法者不会被自己的自源范围命中。
  - 纯区域图场景（只有 zone、没有格坐标）无法表达形状，范围按半径近似，并在日志里注明。

- 有环法术默认按基础环结算并扣 `spell-slot-基础环`；`--slot N` 升环扣 `spell-slot-N`（N ≥ 基础环且 ≤ 9）。
- 魔法飞弹给一个目标时，三枚都射向该目标。分配给多个目标时，按飞弹逐一列出三个名字，可以重复同一名字。比如把两枚分给甲、一枚分给乙，就依次填甲、甲、乙。升环新增的飞弹仍由 DM 手动处理。
- 两版护盾术都可在角色被攻击命中或被魔法飞弹选为目标时使用。飞弹触发时，在结算任何一枚之前逐个询问可反应的玩家。同一角色确认一次即可挡下该次施法射向自己的全部飞弹，其他目标照常结算。已有遭遇沿用创建时保存的规则内容，新建遭遇加载更新后的法术数据。
- **两版反制法术（Counterspell）**：满足可见、60 尺内、有可用反应与 ≥3 环法术位时自动提供反制窗口（PC 经 `reaction <ID> take|pass` 确认，NPC 自动反制；支持 LIFO 反制链）。**2014** 对 3 环及以下（或不超过所用反制槽位）自动成功，更高环作施法属性检定（DC = 10 + 法术环级），被反制者仍消耗动作与法术位；**2024** 仅对含 V/S/M 成分的法术触发，由施法者作体质豁免（DC = 反制者法术豁免 DC），失败则法术消散且**退回法术位并清除本回合已用槽记录**（包括 2024 Ready 预付或长施法完成时被反制的情况）。
- 有逐级骰表时，升环替换主伤害骰或治疗骰。没有骰表时，DM 用 `--confirm-manual` 确认自己处理额外飞弹、多目标或睡眠池等升环效果，程序按所选环级扣槽并结算基础效果。除此之外，主要效果已由程序结算、只是带有未自动化子句的法术（例如 Fireball 里未持握的易燃物起火）不需要确认，直接施放即可，日志用 `MANUAL: …` 行提醒 DM 处理剩余部分。
- 戏法不能 `--slot`；伤害戏法（Fire Bolt、Shocking Grasp、Sacred Flame）按角色等级 5/11/17 自动换骰。
- 契约施法者（Warlock）的 ref 已被 `spells sync` 覆盖为契约环，`--slot` 会被拒绝；Mystic Arcanum 消耗 `arcanum-N`，同样拒绝 `--slot`。兼职把普通施法与邪术师组合时，普通法术位按当前版本的有效施法者等级（ECL：2014 半施法向下取整，2024 SRD 5.2.1 半施法向上取整；若启用 `optional_rules.spell_points` 则转为法术点数）合并计算，契约魔法独立记在 `pact-slot` 中；多职业管理各职业法术列表时在 `talkdnd char <名字> spells|prepare|unprepare|learn|scribe|ritual` 上加 `--class <职业>`。
- 分钟或小时级的法术走下文的长施法流程。

## 材料与成分（声明制）

- 有价格门槛或会消耗的材料：`cast` 必须带非空 `--material "…"`，程序只原样记录（`MATERIAL DECLARED`），不匹配文本、不查物品栏。消耗品另记 `MATERIAL CONSUMED`。
- 例：2024 Bless 的圣徽（5 GP）不声明就施不出来；错误信息会写明缺什么。
- V/S 只做展示，引擎不判断手是否空、是否被沉默；`--ignore-components` 是 DM 显式越权，会记 `COMPONENTS IGNORED`。
- 仪式施法同样适用材料声明：仪式不耗槽不免材料。

## 常见错误与含义

| 错误（节选） | 含义 / 处理 |
|--------------|-------------|
| `--slot N is below the base level` | 升环不能低于基础环 |
| `is a cantrip and cannot be cast with a spell slot` | 戏法不占槽 |
| `is a Mystic Arcanum spell … --slot is not accepted` | 奥术不占法术位 |
| `has no upcast entry for slot level N; refusing to guess` | 数据没有该环骰表；按基础环施放或 DM 手动 |
| `UPCAST NOT MODELED`（日志行） | 已确认手动处理，高环消耗所选法术位，程序结算基础效果 |
| `needs manual settlement` | 该法术程序完全不结算（只含 `Note`、没有任何自动效果却带 `manual`、或升环没有骰表）。DM 用 `--confirm-manual` 确认手动处理后重新提交，本次动作和资源未消耗 |
| `needs a material component that …` | 昂贵/消耗材料未声明；给 `--material` 或 DM `--ignore-components` |
| `casting time of N minute(s)/hour(s)` | 使用下文的长施法流程 |
| `UPCAST NOT MODELED` 之外的 `…no main damage or heal effect to scale` | 骰表找不到可替换的主效果（数据问题，报给开发） |

## 战斗外与仪式

- 仪式施法：`$T char <名字> ritual <法术>`。只校验资格并写日志（正常施法时间 + 10 分钟），**不扣槽、不结算效果、不推世界时间**；效果由 DM 叙述或用程序命令另记。
  - 2014：按职业——Bard=已知、Cleric/Druid=已准备、Wizard=法术书（书内未准备也可）。
  - 2024：已准备 + 带 Ritual 标签即可（职业无关）；Wizard 的 Ritual Adept 另允许书内未准备。
  - 仪式不能升环，只能按基础环施放。
- 战斗外的短时普通法术（如 Mage Armor）由 DM 扣除所用法术位并把效果写入会话日志。分钟或小时级的普通施法见下文。

## 由程序结算 / 由 DM 手动

| 类别 | 结构化（自动结算）样本 | 手动（note + manual） |
|------|------------------------|------------------------|
| 攻击骰 + 伤害 | Fire Bolt、Shocking Grasp、Eldritch Blast、Ray of Frost、Chill Touch、Produce Flame、Poison Spray(2024)、Guiding Bolt、Inflict Wounds(2014)、Ray of Sickness(2024)、Scorching Ray、Acid Arrow、Vampiric Touch（两版：近战法术攻击 3d6 黯蚀，命中回复造成伤害的一半 HP，升环 +1d6，1 分钟专注） | Eldritch Blast/Scorching Ray 多光束/射线、Acid Arrow 延迟与未命中半伤；Vampiric Touch 后续回合重复攻击 |
| 豁免 + 半伤 | Burning Hands、Blight（两版：CON 豁免 8d8 黯蚀半伤，升环 +1d8）、Cone of Cold（两版 60 尺锥、CON 豁免、8d8 冷冻半伤，升环 +1d8）、Fireball、Flame Strike（两版：10 尺半径/40 尺高圆柱、DEX 豁免半伤，2014 4d6+4d6 / 2024 5d6+5d6）、Lightning Bolt、Thunderwave、Shatter、Hellish Rebuke、Inflict Wounds(2024)、Circle of Death（两版：60 尺球、CON 豁免，2014 8d6 / 2024 8d8 黯蚀半伤，升环 +2d6 / +2d8，需声明 500 GP 黑珍珠粉）、Freezing Sphere（两版：60 尺球、CON 豁免 10d6 冷冻半伤，升环 +1d6）、Finger of Death（两版：单体 CON 豁免 7d8+30 黯蚀半伤）、Fire Storm（两版：`cube 30` 近似十个 10 尺立方、DEX 豁免 7d10 火焰半伤）、Meteor Swarm（两版：40 尺球、DEX 豁免 20d6 火焰 + 20d6 钝击半伤） | Blight 植物条款与 2014 不死/构装排除；Flame Strike 升环（`--confirm-manual`） |
| 豁免 + 伤害/控制 | Sacred Flame、Vicious Mockery、Poison Spray(2014)、Acid Splash、Bane、Faerie Fire、Fear（两版：30 尺锥、WIS 豁免→恐慌，回合结束复豁免）、Hold Person、Hold Monster（两版：WIS 豁免→麻痹，目标自己回合结束重复豁免）、Hypnotic Pattern（两版：30 尺立方、WIS 豁免→魅惑+失能+速度 0，受伤结束）、Slow（两版至多 6 目标：WIS 豁免→速度减半/AC -2/DEX 豁免 -2/无反应，回合结束复豁免）、Sunburst（两版：60 尺球、CON 豁免 12d6 光耀半伤，失败 Blinded 1 分钟，回合结束复豁免） | Hold Person 回合末复豁免；Hold Monster 仅 2014：对不死无效、升环额外目标须彼此 30 尺内；Fear Dash/掉物；Hypnotic Pattern 看见图案/摇醒；Slow 动作经济/施法干扰（DM 处理） |
| 自动命中伤害 | Magic Missile | — |
| 治疗 | Cure Wounds、Healing Word、Mass Healing Word、Mass Cure Wounds（两版至多 6 友军：2014 3d8+调整值 / 2024 5d8+调整值，升环 +1d8）、Heal（两版：60 尺友军恢复 70，升环 80/90/100；2014 解除失明/失聪，2024 另解除中毒） | Aid（上限+当前 HP）、False Life（临时 HP）；Mass Cure Wounds 30 尺聚簇与 2014 不死/构装排除；Heal 2014 的疾病与「对构装/不死无效」由 DM 处理 |
| 条件/增益 | Bless、Shield、Shield of Faith、Sanctuary、Sleep(2024)、Shocking Grasp 免借机、Guiding Bolt 优势、Vicious Mockery 劣势、Greater Invisibility（两版：触及目标隐形 1 分钟，专注）、Protection from Energy（两版：`--option 1..5` 选酸/冷/火/闪电/雷鸣抗性，1 小时，专注）、Stoneskin（两版：触及友军、B/P/S 抗性、1 小时专注，需 100 GP 消耗材料）、Greater Restoration（两版：触及目标、需 100 GP 消耗材料，`--option 1..4` 减 1 级力竭 / 解除魅惑 / 解除石化 / 诅咒与属性减损 Note） | Guidance、Mage Armor、Command、Divine Favor、Spiritual Weapon；Stoneskin 仅 2014 非魔法限制；Greater Restoration 选项 4（诅咒/属性减损/HP 上限减损由 DM 处理） |
| 强制移动 | Thunderwave 推 10 尺（豁免失败时） | — |
| 反制与驱散 | Counterspell（两版：`on_spell_cast` 反应、PC 窗口与 LIFO 反制链）；Dispel Magic（两版：目标身上 ≤ 所用槽位环级的法术自动结束，更高环做施法属性检定 `DC = 10 + 法术环级`，支持 `--slot N` 提高自动阈值） | Dispel Magic 针对物件/持续区域（Phase B2a） |
| 持续区域 | Moonbeam、Spirit Guardians、Spike Growth、Web、Wall of Fire（B2b 五法术，详见下文）；Stinking Cloud（两版：20 尺球重度遮蔽、回合开始 CON 豁免）；Sleet Storm（2014 半径 40/高 20、2024 半径 20/高 40 圆柱，困难地形+重度遮蔽，进入/回合开始 DEX 豁免→倒地）；Black Tentacles（2014 DEX 豁免 + STR/DEX 挣脱；2024 STR 豁免 + Athletics 挣脱，3d6 钝击+束缚，困难地形）；Cloudkill（20 尺球重度遮蔽、每施法者回合自动远离 10 尺、CON 豁免 5d8 毒素半伤，升环 +1d8，2024 扫掠触发）；Insect Plague（20 尺球困难地形+轻度遮蔽、CON 豁免 4d10 穿刺半伤，升环 +1d10）；Ice Storm（1 轮非专注困难地形圆柱，2014 2d8+4d6 / 2024 2d10+4d6，升环仅增钝击）；Guardian of Faith（8 小时非专注仅敌对 10 尺球，DEX 豁免 20 光耀半伤，累计 60 伤害自动消失）；Plant Growth（非专注 100 尺球困难地形）；Wind Wall（50 尺长/15 尺高风墙，出现时 STR 豁免半伤，2014 3d8 / 2024 4d8 钝击）；Wall of Force / Wall of Stone（100 尺直墙或 `--ring` 20 尺环墙，10 尺高阻挡地面移动，飞行越过墙高可通行）；Antilife Shell（随施法者移动的 10 尺阻挡护罩，2014 球形 / 2024 扩散） | Moonbeam 变形条款；Spirit Guardians 黯蚀选项；Spike Growth 伪装检定；Web 易燃与深度；Wall of Fire 不透明与同回合 `fired` 近似；Stinking Cloud 动作限制/毒免疫/风速消散；Sleet Storm 专注打断与熄灭明火；Black Tentacles 2014 已束缚回合开始自动 3d6；Cloudkill 下沉与强风消散；Plant Growth 4:1 移动与 8 小时丰产；Wind Wall 射弹/气体拦截；Wall of Force 无敌与以太位面；Wall of Stone 面板 AC/HP 与永久化；Antilife Shell 构装/不死豁免（DM 结算） |
| 其余 | — | Misty Step、Revivify、Sleep 2014（HP 池）、Detect Magic、Mage Hand、Minor Illusion、Mending |

普通 `cast`、`use` 或 `ready --ability` 只在**程序完全不结算**该法术时要求 `--confirm-manual`：效果只含 `Note`、没有任何自动效果却带 `manual`、或升环没有骰表。主要效果（瞬时效果或区域触发）已自动结算、但带有未自动化子句的法术直接施放，日志用 `MANUAL: …` 行提醒 DM 处理剩余部分，不需要旗标。需要确认时，手动确认与成分、动作和资源检查全部通过才结算，日志记录 `MANUAL CONFIRMED`，DM 再处理引擎未实现的效果。准备法术时在准备阶段确认，触发时沿用这次确认。

Protection from Energy 施放时必须带 `--option 1..5` 选择抗性类型，顺序固定为 acid（1）、cold（2）、fire（3）、lightning（4）、thunder（5）；缺省或越界会在扣动作与法术位之前被拒，状态不变，日志会列出五个编号。抗性只对所选伤害类型生效，持续 1 小时并需要专注。Hold Monster 的初始 WIS 豁免失败后施加麻痹，并在目标**自己回合结束**时重复 WIS 豁免，成功则结束；2014 的「对不死生物无效」与「升环额外目标须彼此 30 尺内」不自动校验，由 DM 核对（数据里记录为 `notes`）。

持续区域（Moonbeam、Spirit Guardians、Spike Growth、Web、Wall of Fire）可用 `$CS zone list [--json]` 查看区域 id、形状、剩余回合与未自动化子句。Moonbeam 可用 `$CS zone move <id> <x,y 或生物名>` 在施法之后的回合移动光柱（支付 1 动作，最多 60 尺）；施放当回合不能移动，`--force` 也不放行。2014 把光柱移到生物身上不算该生物进入，要等它自己的回合开始；2024 光柱移入其空间会立即触发一次豁免。Spirit Guardians 是以施法者为中心、随其移动的 15 尺区域，没有移动动作；施放时可用 `cast ... --exempt <生物>`（可重复）指定不受影响、不减速的生物。Spike Growth 是以目标点为中心的 20 尺球体，区域同时是困难地形；进入后每移动 5 尺结算一次 2d4 穿刺，站立不动不结算，没有回合触发。Web 是 60 尺内一点的 20 尺立方：生物进入或在回合开始时位于网内做 DEX 豁免，失败被束缚；被束缚者用 `$CS zone escape <id> <生物>` 支付动作挣脱，2014 做 STR 检定、2024 做 STR（Athletics）检定；离开网（含被强制推出）时束缚解除，网到期、专注被打断或 `zone remove` 时同样解除当前成员的束缚。网内是困难地形并造成轻度遮蔽（只影响侦查，不改变攻击判定）。`cast ... web <x,y> --unanchored` 声明网没有锚定，区域会在施法者下回合开始崩塌（`remaining_rounds` 变为 1）。两条已知近似：`remove_condition` 不按来源过滤，走出网会同时解除另一个来源施加的同名束缚；Cube 从目标点沿朝向向前延伸，不是以目标点居中。Wall of Fire 是 120 尺内一点的 60 尺长、20 尺高直墙：墙出现时区域内生物做 DEX 豁免，失败 5d8 火焰、成功半伤；首次进入墙内、在自己的回合结束时位于墙内、以及回合结束时位于所选一侧 10 尺带内，各受 5d8 火焰（无豁免）。施放时必须用 `--side near|far` 选侧：直墙的 `near` 是近侧法线所指的一侧（默认朝向施法者），环墙的 `near` 是环内；`--facing north|east|south|west` 旋转直墙。墙不透明与「同一回合进入墙内并在墙内结束回合只结算一次」两条近似由 DM 结算。5 环起三处伤害都增加 1d8。`$CS zone list` 的文本行保持单行，`manual` 里的换行会折叠。

直线形区域墙（当前的真实数据是 Wall of Fire）在施放时可选侧与摆法：`cast ... --side near|far` 选定结算伤害的一侧，`--ring` 摆成环形墙，`--facing north|east|south|west` 指定直墙的近侧法线。三个选项只对 `line` 形状的区域技能有效；带选侧触发而数据与 `--side` 都没有 side 时，施放会在扣法术位之前被拒。直墙默认以目标点为中心、横在施法者与目标之间；`--ring` 的环直径取自数据的 `ring_diameter_ft`，缺省时等于墙长。副作用是同一回合进入墙内并在墙内结束回合只结算一次（已知近似）。

## 高环瞬时法术（Batch 3 B4a）

- **Disintegrate**（两版）：单体 DEX 豁免，失败 10d6+40 力场，成功不减半；升环 7/8/9 环 13d6+40 / 16d6+40 / 19d6+40。降到 0 HP 后的「化为灰烬」以及物件/力场造物由 DM 裁定。
- **Circle of Death**（两版）：60 尺球内每个生物 CON 豁免；2014 8d6、2024 8d8 黯蚀半伤；升环每环 +2d6 / +2d8。500 GP 黑珍珠粉不消耗，但必须声明 `--material`。
- **Freezing Sphere**（两版）：60 尺球 CON 豁免 10d6 冷冻半伤，升环 +1d6；冻结水面与延迟投掷由 DM 裁定。
- **Heal**（两版）：60 尺友军恢复 70，升环 80/90/100；2014 解除失明/失聪，2024 另解除中毒。2014 的疾病、对构装/不死无效由 DM 核对。
- **Finger of Death**（两版）：单体 CON 豁免 7d8+30 黯蚀半伤；无升环表，高环走 `UPCAST NOT MODELED` + `--confirm-manual`。被杀的人形生物变成僵尸，用 `add` 加入。
- **Fire Storm**（两版）：`cube 30` 近似十个 10 尺立方，DEX 豁免 7d10 火焰半伤；自由排列与点燃由 DM 裁定。无升环表。
- **Sunburst**（两版）：60 尺球 CON 豁免 12d6 光耀半伤，失败 Blinded 1 分钟并在目标回合结束复豁免；2014 不死/软泥豁免劣势与驱散魔法黑暗由 DM 裁定。无升环表。
- **Meteor Swarm**（两版）：一次只建一个 40 尺球，DEX 豁免 20d6 火焰 + 20d6 钝击半伤；另外三个落点由 DM 手动结算。射程写作 5280 尺（1 英里）。无升环表。

## 高环持续区域与墙（Batch 3 B4b）

- **Blade Barrier**（两版）：90 尺内 100 尺长、20 尺高直墙（`--ring` 为 60 尺直径环墙），区域格是困难地形。2014 在首次进入与回合开始时 DEX 豁免 6d10 斩击半伤；2024 在出现时、进入与回合结束时 DEX 豁免 6d10 力场半伤，每回合只结算一次。四分之三掩护由 DM 处理。
- **Wall of Ice**（两版）：120 尺内 100 尺长、10 尺高直墙（`--ring` 为 20 尺直径环/穹顶近似），阻挡地面移动。出现时 DEX 豁免 10d6 冷冻半伤；升环只加出现伤害（7/8/9 环 12d6 / 14d6 / 16d6）。穹顶/球、AC 12 与每 10 尺 30 HP、易火伤（2024 另有冷/毒/心灵免疫）、破口后的寒冷气流、把生物推向一侧由 DM 处理；石英材料免费且不消耗，无需 `--material`。
- **Wall of Thorns**（两版）：120 尺内 60 尺长、10 尺高直墙（`--ring` 为 20 尺直径，按 10 尺高近似），区域格是困难地形且速度减半，穿过 1 尺约需 4 尺移动。出现时 DEX 豁免 7d8 穿刺半伤；进入与回合结束时 DEX 豁免 7d8 斩击半伤。升环 7/8/9 环三处都变为 8d8 / 9d8 / 10d8。挡视线由 DM 处理。
- **Incendiary Cloud**（两版）：150 尺内 20 尺球，重度遮蔽。出现、进入与回合结束时 DEX 豁免 10d8 火焰半伤。施法者后续回合开始时云向远离施法者方向漂移 10 尺；2024 把云的漂移进入生物空间算作进入，2014 不算。方向选择与强风消散由 DM 处理。无升环表。

## 高环条件阈值与再生法术（Batch 3 B5a）

- **Harm**（两版）：60 尺单体 CON 豁免 14d6 黯蚀半伤。失败时额外按所受黯蚀伤害削减最大生命值（最低至 1，长休恢复），成功豁免半伤不削减最大生命值。2014 伤害不会使当前 HP 低于 1（`min_hp: 1`），2024 可将 HP 降至 0。2014 的 1 小时到期与祛病提前恢复由 DM 处理。无升环表。
- **Divine Word**（两版）：附赠动作，30 尺内至多 10 个自选生物 CHA 豁免；失败按当前 HP 分档生效（`<=20` 即死、`21-30` 目盲+耳聋+震慑 1 小时、`31-40` 目盲+耳聋 10 分钟、`41-50` 耳聋 1 分钟、`>50` 无 HP 档位效果）。天界/元素/精类/邪魔的强制遣返（及 2014 听觉前提）由 DM 处理。无升环表。
- **Regenerate**（两版）：施法时间 1 分钟（战斗轮中按长施法拦截，交由 `talkdnd time casting` 追踪），结算时立刻治疗 4d8+15 并施加 1 小时 `regenerating` 状态（每回合开始于死亡豁免前自动回复 1 HP，可唤醒 0 HP 濒死角色）。断肢 2 分钟后再生由 DM 处理。无升环表。
- **Power Word Stun**（两版）：60 尺单体，当前 HP `<=150` 直接震慑（目标回合结束 CON 复豁免）；`>150` 时 2014 无效，2024 施加 `power-word-stun-slowed`（速度归 0 至施法者下回合开始）。无升环表。
- **Power Word Kill**（两版）：60 尺单体，当前 HP `<=100` 直接即死（跳过死亡豁免）；`>100` 时 2014 无效，2024 改为造成 12d12 心灵伤害。无升环表。

## 高环多目标、蓄能区域与持续重放法术（Batch 3 B5b）

- **Chain Lightning**（两版）：150 尺主目标 + 至多 3 个距主目标 30 尺内的不重复副目标（`--slot 7/8/9` 每环 +1 副目标），DEX 豁免 10d8 闪电半伤。未持握物件目标由 DM 处理。
- **Delayed Blast Fireball**（两版）：150 尺内 20 尺球专注延迟珠，施法者每回合结束自动蓄能 `+1d6`（`zone list` 可查看层数）；通过 `$CS zone remove <id>`、专注打断或 1 分钟到期引爆，范围内生物作忽略掩护的 DEX 豁免受 `12d6 + 蓄能` 火焰半伤（8/9 环基础 13d6 / 14d6）。触碰/投掷光珠与点燃易燃物由 DM 处理。
- **Sunbeam**（两版）：自源 60 尺长、5 尺宽线形区域，CON 豁免 6d8 光耀半伤 + 目盲至施法者下回合开始，维持专注；后续回合用 `$CS cast <谁> sunbeam <瞄准目标> --sustain` 仅消耗动作重放新射线（不耗法术位、不触发反制）。光照范围与 2014 不死/软泥豁免劣势由 DM 处理。
- **Eyebite**（两版）：60 尺单体 WIS 豁免，需 `--option 1`（Asleep：昏迷，受伤醒来）、`2`（Panicked：恐慌）或 `3`（Sickened：2014 施加带回合末复豁免的 `eyebite-sickened`；2024 施加 `poisoned`）；后续回合用 `$CS cast <谁> eyebite <新目标> --sustain --option 1|2|3` 切换目标。本次施法中已豁免成功的目标会被记录并拒绝再次选中。摇醒与恐慌奔逃移动由 DM 处理。
- **Call Lightning / Vampiric Touch 与多目标升环**：`call-lightning`（3 环德鲁伊，120 尺 5 尺球 DEX 豁免 `3d10` 闪电半伤，4–9 环每环 `+1d10`）与 `vampiric-touch` 均支持后续回合通过 `--sustain` 按原施法环阶自动缩放骰值重放；`bless`、`bane`、`command`、`hold-person` 与 `hold-monster` 支持 `--slot` 升环每环 `+1` 不重复目标（2014 `command`/`hold-person`/`hold-monster` 同时自动校验多目标相互距离 ≤ 30 尺）。

## 同回合施法限制

- **2014**：同一回合施放附赠动作法术后，其余法术只能是施法时间为 1 动作的戏法。引擎按实际施法顺序双向检查。
- **2024**：每个角色在同一回合最多消耗一个法术位施法。无须消耗法术位的施法仍可使用。轮到下一个生物行动时，这项限制重新计算。战斗中用 `heal --slot` 结算的用槽也计入。
- 普通施法、准备动作中的施法和支持的自动反应共用回合记录。重新打开遭遇时记录仍在。旧遭遇从使用新版后的施法开始记录，升级前已发生的施法仍由 DM 核对。

## 跨探索与战斗的长施法

两版都要求施法者在战斗里每回合用一个动作继续施法，并保持专注。漏掉施法动作、失去专注或主动中止时，这次施法结束，法术资源保留。重试从零开始。

1. 用 `$T time enable` 启用世界时间，再用 `$T time casting start <角色ID> <法术ID>` 登记普通长施法。需要昂贵或消耗材料时声明 `--material`。记录命令返回的施法 ID。
2. 探索时用 `$T time advance --minutes <分钟>` 或 `$T time advance --seconds <秒>` 推进。用 `$T time casting status` 查进度。探索中由 DM 判定专注中断，并用 `$T time casting interrupt <施法ID>` 记录。
3. 先建立遭遇并掷先攻，再用 `$T time casting enter <遭遇存档名>` 把正在进行的施法交给战斗。遭遇文件名在当前存档的 `combat/` 内，可以省掉 `.state.json`。施法者的回合用 `$CS long-cast continue <施法ID>`，消耗当回合的动作并增加六秒进度。遭遇接管期间，世界时间随战斗回合投影到 `time show`。
4. 进度足够时用 `$CS long-cast finish <施法ID> --confirm-manual` 在施法回合完成，或在探索用 `$T time casting finish <施法ID> --confirm-manual`。程序记录完成并扣一次所需资源。DM 随后处理法术效果，例如选择 Mending 修理的物件。
5. 回到探索时用 `$T time casting leave` 结清这一段遭遇时间。未结束的施法沿用原 ID 和进度。在同一遭遇继续施法时重新交接；若队伍资源已经变化，先用当前队伍状态建立遭遇。

此流程覆盖结构化数据中的分钟与小时级普通施法。仪式继续使用前述资格与 DM 流程。成分和探索中的专注仍由 DM 裁定。

## 2014 / 2024 数据差异（同一引擎，两份数据）

| 主题 | 2014 | 2024 |
|------|------|------|
| Cure Wounds | 1d8+调整值，塑能；每高 1 环 +1d8 | 2d8+调整值，防护；每高 1 环 +2d8 |
| Circle of Death | 60 尺球，8d6 黯蚀；每高 1 环 +2d6 | 8d8 黯蚀；每高 1 环 +2d8 |
| Heal | 塑能；解除失明/失聪 | 防护；解除失明/失聪/中毒 |
| Freezing Sphere / Sunburst | Freezing Sphere 只有 Wizard，Sunburst 无 Cleric | Freezing Sphere 加 Sorcerer，Sunburst 加 Cleric |
| Healing Word / Mass | 1d4+调整值（塑能）；Healing Word 升环 +1d4 | 2d4+调整值（防护）；Healing Word 升环 +2d4 |
| Inflict Wounds | 近战法术攻击，3d10 暗蚀（升环 +1d10） | 体质豁免半伤，2d10 暗蚀（升环 +1d10） |
| Vicious Mockery / Chill Touch | 1d4 心灵；Chill Touch 120 尺远程 1d8 | 1d6 心灵；Chill Touch 触及近战 1d10 |
| Divine Favor / Spiritual Weapon | Divine Favor 专注；Spiritual Weapon 无专注 | Divine Favor 无专注；Spiritual Weapon 专注 |
| Sleep | 90 尺 / 20 尺球，5d8 HP 池，无豁免，手动 | 60 尺 / 5 尺球，感知豁免→失能→再豁免→昏迷（部分自动） |
| Detect Magic 职业表 | 不含 Warlock | 含 Warlock |
| Bless 材料 | 一撮圣水（免费） | 值 5+ GP 的圣徽（需声明） |
| 升环文本 | “At Higher Levels” | “Using a Higher-Level Spell Slot” |
| 仪式资格 | 职业特性（见上） | 版本级规则：已准备 + Ritual 标签 |

## D-12：魔祈授予的仪式（2014 Warlock）

v1.6 不建模魔祈选择：2014 Warlock 的职业级仪式资格是「无」，经 Book of Ancient Secrets / Pact of the Chain 等魔祈获得的仪式施法**不会被程序放行**——`$T char <名字> ritual` 会失败关闭并提示。DM 按玩家自备 SRD 裁定：手动记日志、扣应扣的资源，效果自行结算。

## 已知限制

- tracked SRD pack 内的多数法术仍只有自由文本，`content check` 会给出相应提示。结构化施法从两版手写层加载。
- 升环只覆盖主伤害/治疗骰；多目标、多发魔矢、睡眠池等差异不自动。
- 材料只声明：不查库存、不做手部/器材模型。
- 沉默、手被占用等成分细节由 DM 裁定。
- 旧版二进制读不了带 `spell` 元数据的内容包（失败关闭）；程序与数据同版本发布。
