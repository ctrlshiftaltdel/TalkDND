# 战斗：combat-sim 速查

> 本文件是 `AGENTS.md` 的参考章节，按需查阅。路径都相对于游戏文件夹（解压出来的那个文件夹，名字随意）。


先设置清单（每个 shell 会话一次）：

```bash
export COMBAT_SIM_CAMPAIGN=$PWD/Saves/<存档>/combat/campaign.yaml
CS=bin/combat-sim
# Windows：CS=bin\combat-sim.exe
```

```bash
$CS content check                                   # 改了数据后必跑，必须 0 error
$CS --state v13 new --encounter v13-gemstone-guards  # 省略 --party 时用清单里的 party
$CS --state v13 init --surprised "Museum Guard 1"   # 2024：先攻劣势；2014：失去第一回合（引擎按 ruleset 自动处理）
$CS --state v13 add --creature "museum-guard:2@far" --side enemy   # 战斗进行中增援（--initiative N 指定先攻）
$CS --state v13 status                              # 当前回合、HP、状态、资源；末尾追加持续区域行
$CS --state v13 zone list [--json]                  # 只读列出持续区域（与 status 的区域行同源）
$CS --state v13 zone remove <区域 id>               # DM 移除区域；未知 id 报错且不写文件
$CS --state v13 zone move <区域 id> <x,y|生物名|区域名> [--force]  # 移动固定区域；施放当回合不能移动
$CS --state v13 zone escape <区域 id> <生物名> [--force]            # 区域数据带 escape 时做挣脱检定
$CS --state v13 cast <施法者> <区域技能> --unanchored               # 未锚定区域在施法者下回合开始时消失
$CS --state v13 cast <施法者> <区域技能> [目标] --facing north|east|south|west --side near|far --ring  # 直线墙区域（如 wall-of-fire / wall-of-force / wall-of-stone / blade-barrier / wall-of-ice / wall-of-thorns）
$CS --state v13 scene                               # 区域、距离、高度、可交互物
$CS --state v13 [--player] map [--radius N] [--center WHO|X,Y] [--json]  # 战术 ASCII 地图（网格/ToTM；--player 按队伍感官启用战争迷雾并遮蔽未识别敌人）
$CS --state v13 attack Will "Museum Guard 2" longsword [--adv|--dis] [--nonlethal] [--use-bi] [--use-inspiration]
$CS --state v13 dodge|disengage|dash Will [--bonus] # 标准防御/撤离/疾走（--bonus 适配迅捷动作等附赠动作特性）
$CS --state v13 hide Rina [--stealth N] [--bonus] [--force]  # 躲藏（2014 对抗最高敌方被动察觉；2024 固定 DC 15 + 遮蔽校验，--force 供 DM 裁定）
$CS --state v13 help Will "Guard 1" [--kind attack|check] [--skill SKILL] [--bonus]  # 协助（2024 check 需熟练 --skill）
$CS --state v13 search Rina [--skill perception|insight|medicine|survival] [--bonus] # 搜索（察觉达到躲藏 Stealth DC 自动揭示）
$CS --state v13 study Milo [目标] --skill arcana|history|investigation|nature|religion [--bonus]  # 仅 2024 研究动作（2014 报错拒绝）
$CS --state v13 drop|stand Will                     # 主动倒地（免费）/ 起身（耗半速向上取整至 5 尺；倒地爬行移动双倍消耗）
$CS --state v13 stabilize Sera Will [--kit]         # 稳定 0 HP 濒死目标（医药 DC 10 或 --kit 耗 healers-kit）
$CS --state v13 potion Will [--target 目标] [--item healing-potion|greater|superior|supreme]  # 喝/喂治疗药水（2014 动作；2024 附赠动作）
$CS --state v13 cast Sera cure-wounds Sera [--slot N] [--amount N] [--metamagic quickened|subtle|empowered]  # 施法自动扣法术位；--slot 升环；--amount 可变资源池；--metamagic 超魔
$CS --state v13 cast Sera bestow-curse "Guard 1" --option 1  # 多分支法术选分支（1 起编号）
$CS --state v13 cast Sera heat-metal "Guard 1" --sustain     # 持续动作/附赠动作法术免槽重放
$CS --state v13 cast Sera misty-step 8,5            # 传送法术直接指定落点坐标 x,y
$CS --state v13 cast Milo sleep "Museum Guard 3"    # 新专注自动结束旧专注
$CS --state v13 cast Milo <带区域的技能> --exempt "Milo"  # 区域内不受影响的生物（可重复）
$CS --state v13 move Will tables                    # 高度差自动加攀爬消耗
$CS --state v13 condition add Will carrying --permanent   # 扛人：速度减半
$CS --state v13 save "Museum Guard 3" wis 13 [--no-legendary-resist|--use-legendary-resist] [--use-bi] [--use-inspiration]
$CS --state v13 legendary "Adult Red Dragon" tail-attack Will  # 回合外传奇动作（可用 --pos/--aim）
$CS --state v13 lair magma-eruption --pos 4,3                  # 先攻 20 巢穴动作
$CS --state v13 check Rina stealth 12 [--use-bi] [--use-inspiration]
$CS --state v13 damage "Museum Guard 2" 6 --nonlethal
$CS --state v13 heal Will 1d10+1                    # 第二阵风等非法术治疗
$CS --state v13 next                                # 结束当前回合
$CS --state v13 step-ai [--until-pc] [--ai search|utility|legacy]  # AI 代跑当前非 PC 回合（或连续跑至下一存活 PC）；遇 PC 反应立即暂停，绝不代操 PC
$CS --state v13 batch "<cmd1>; <cmd2>; ..."         # 单进程顺序执行多条战斗命令（前置全量语法校验，遇 PC 反应暂停并保留已完成前缀）
$CS --state v13 turn-brief [WHO] [--json]           # 只读单屏回合简报（行动经济、剩余额外攻击、专注、武器精通、关键资源、周边/自身区域）
$CS --state v13 log --tail 30
$CS --rules 2024 budget --party 5,5,5,5 --monsters troll:2,mage:1 [--cr 3:2] [--json]  # 只读遭遇难度评估
$CS balance --foe goblin:4,ogre:1 [--from-party-state] [--runs 200] [--target-tier moderate] [--json]  # 只读动态遭遇平衡（静态 XP 预算 + 真实队伍状态蒙特卡洛胜率/TPK 预警与增减建议）
$CS simulate --encounter v13-gemstone-guards --runs 2000 [--in-lair] [--ai search|utility|legacy]  # 胜率预估（默认 search；只给 DM 参考；大批量推演需更高吞吐可显式 --ai utility|legacy）
$CS roll 1d20+7 --adv --dc 12                       # 战斗外的任意掷骰
```

**已知坑（务必注意）**

- `simulate` 只有一方时会报错；清单里没写 `party:` 时必须传 `--party`。
- 非致命：只有**近战**可以击昏；要击昏就加 `--nonlethal`（或生物数据带 `tags: [nonlethal]`）。不加就是致死。
- 越回合的行动：`attack`、`cast`、`use` **直接报错**，先 `next`；`cast`/`use` 的反应能力照常执行。准备动作或 DM 裁定时给 `attack`/`cast`/`use` 加 `--force`（会打印 WARNING 审计行并写入战斗日志）。`move`、`interact` 不消耗行动，越回合仍只警告。`damage` 是 DM 命令，没有行动者，不受轮次限制也不消耗行动。没有显式空间字段的遗留网格/区域场景里，超出剩余速度的移动不会被截停，只会提示 `has used N ft more than the remaining movement`；需要严格按速度预算的移动请使用带空间字段的场景。
- `rest short <名字|all> [--hd N]` 花 N 个生命骰恢复 HP，每次掷骰加体质调整值；当前 HP 已满的成员不消耗生命骰，只记一行 `<名字> is at full HP; no Hit Die spent`。`rest long <名字|all>` 回满 HP 和资源并结束专注。2014 长休恢复生命骰总数的一半（向下取整，至少 1），2024 恢复所有已花费的生命骰。`all` 只包括 party 一方活着的角色。2014 长休降低力竭时，DM 用 `--food-and-water` 确认本次指定的角色均已进食和饮水。休息会清除倒地（`prone`）；其他无时限条件（如被擒抱、束缚、中毒）不会自动清除，需 DM 用 `condition remove` 处理。
- 同伴（`Characters/` 里 `controller: dm` 的队友；战斗块 `side: party`，`kind` 可以是 `pc` 或 `npc`）和 PC 一样在 0 HP 时倒地并做死亡豁免（`deathsave`）。
- `status` 的文本行会在 0 HP 生物的血量后标记 `dead`（怪物死亡或豁免失败致死）、`dying`（会做死亡豁免且未稳定）或 `stable`；`--player` 视图同样显示。`--json` 字段语义不变。
- 睡眠术（2024 第二次豁免；2014 的 HP 池整个是手动）、冒险书的特殊机关、增援到场时机等是**手动**的：用 `save`、`condition add`、`activate`。
- 增援入战：`combat-sim add --creature "id:数量@区域"`（可重复；区域默认 party zone）。side 默认取生物数据自己的 side，用 `--side` 指定时必须是一个单词（自动转小写）。先攻未指定时每个新战斗者各自掷 `1d20+先攻修正`（日志记 `(rolled)`），`--initiative N` 则用固定值（日志记 `(set)`）。插入规则：先攻总值插队，同值排在已在场者之后；**插在当前行动位置之前的新战斗者本轮不行动**（日志会写明），从下一轮起按序行动；插在当前位置之后的本轮照常行动。当前行动者与回合进度不受影响，既有战斗者的数据与日志也不会被改动。还没 `init` 时只添加不掷先攻（此时 `--initiative` 报错，`init` 会为所有人掷）；战斗已分出胜负的 state 不能再添加，需新建遭遇。新战斗者总是清醒加入；加到 party 一侧照常写回 party-state。
- 状态文件是自包含的快照；改了角色卡/怪物数据后，**正在进行的**战斗不会自动更新，需要新建 state。
- 引擎结果 = 规则结算的建议，DM 仍要检查是否符合叙事与规则（例如潜行、视线、幻象遮挡是否允许借机攻击）。
- 战斗中每个掷骰同样要抄进会话日志（引擎输出已经是完整算式，可直接贴）。
- 程序文件是 `bin/combat-sim`（Windows 是 `bin\combat-sim.exe`）。没有它时按 `README.md` 放好再开局，不要改用心算。

规则数据分层：引擎按清单的 `ruleset` 选 edition（2014 或 2024），加载 `Rules/combat/common/` + `Rules/combat/<edition>/`。`5e-srd` / `5.5e-srd` 只用这一层；`5e-full` / `5.5e-full` 先加载 SRD 层（`common/`、`<edition>/srd/` 与 `<edition>/**/srd-*` 覆盖，如 `2024/monsters/srd-spatial.yaml`），再加载同 edition 已解锁的完整书 pack，最后才加载 `<edition>/` 下手写内容与冒险/战役覆盖。FULL 缺书或 pack 无效时 `content check` 失败，不会静默退回 SRD。只把 SRD 内容提交进仓库；非 SRD 数据（如只在 MM 里的怪物）放到 `Rules/combat/local/` 或加进 `.gitignore`，并在清单的 `library:` 里另列。清单模板是 `example/save/combat/campaign.yaml`。

## 队伍状态跨战斗保留（party-state）

- 文件：`Saves/<存档>/combat/party-state.yaml`，记录每个 party 成员（PC 和同伴）的当前 HP、临时 HP、资源（法术位、生命骰、限次能力）、持续状态和死亡豁免。
- `combat-sim new`（状态放在存档的 `combat/` 里时）自动读取它，所以新战斗不再满血满位；之后每条战斗命令都会把 party 的数值写回。放在别处的临时 state 不会读写它。
- 战斗外：
  - `combat-sim party show`：看当前值（`talkdnd start` 的摘要里也会显示）。
  - `combat-sim party rest short <id|all> --hd N` / `party rest long all`：战斗外休息；同样会清除倒地，其他无时限条件仍需 `condition remove`。
  - `combat-sim party set-hp <id> N`：战斗外治疗或 DM 修正。
  - `combat-sim party sync --from-state <名字>`：手动从某场战斗写回。
- 升级或改角色卡后，maxHP 和资源上限以角色卡为准，当前值会被夹到新上限以内。

## 怪物回合与多步合批

- 敌人的行动可由 DM 手动执行（`attack`、`cast`、`use`、`move`、`next`），也可直接用 `step-ai` 让引擎按真实战局状态执行当前非 PC 回合：
  - `$CS --state <名字> step-ai [--ai search|utility|legacy]`：执行当前非 PC 生物回合（含巢穴/传奇动作）并推进到下一回合。
  - `$CS --state <名字> step-ai --until-pc [--ai ...]`：连续跑完当前连续的非 PC 回合，直到轮到存活 PC 或战斗结束。
  - 硬约束：`step-ai` **绝不**代操任何 PC（轮到 PC 时直接 fail-closed 报错且零状态变更）；执行途中一旦触发合法的玩家反应窗口（如借机攻击、`Shield`、`Counterspell`），立即暂停并打印反应 ID，待玩家 `reaction <id> take|pass` 后可再次执行。
- `batch "<cmd1>; <cmd2>; ..."` 用于单进程顺序跑完同一回合的多步命令（如 `"move Aria 3,2; attack Aria Goblin longsword; next"`）：执行前会先对所有子命令做语法与白名单校验（禁止嵌套 `batch` 与修改全局参数），校验失败零状态变更；运行中若某步触发玩家反应窗口，立即安全暂停并保留已完成前缀，后续无需重跑已完成步骤。
- `turn-brief [WHO] [--json]` 为 DM 专用只读简报，玩家请用 `--player map`；汇总指定生物（默认当前行动者）的动作/附赠/反应/剩余移动、剩余额外攻击次数、专注与剩余轮数、已装备武器精通、关键资源池及所处/影响自身或己方施放的持续区域。
- 想先预览而不修改真实 state，仍可用 `combat-sim simulate --from-state <名字> --runs 1 [--ai search|utility|legacy]`（默认 `search`，内置 `search → utility → legacy` 自动回退；`--runs 2000` 大批量推演如需更高吞吐可显式切 `--ai utility` 或 `--ai legacy`）。玩家角色永远由玩家决定。

## 临时遭遇与剧场思维：`combat-sim quick`、`combat-sim aoe` 与可选规则

没有现成遭遇时不用写 YAML：

- **自动继承存档规则硬度与可选规则（`combat/options.yaml`）**：`talkdnd settings hardness` 与 `talkdnd settings optional-rules` 会自动同步 `<存档>/combat/options.yaml`；`combat-sim new` / `quick` 省略 `--mode` 或可选规则开关时自动读取并冻结进本场 `<enc>.state.json`（显式传 `--mode grid|totm`、`--flanking`、`--massive-damage`、`--morale`、`--spell-points` 或 `--options-from <文件>` 时以命令行为准）。
- **网格模式（默认，或 `--mode grid`）**：`combat-sim --campaign <存档>/combat/campaign.yaml --state q quick --foe goblin:4 --foe wolf:2@near --distance 40 --light dim`。5 行网格，队伍在 `near`，敌人默认在 `far`；`--distance` 是队伍列与敌人列的实际相距英尺（向下取整到 5 尺格，最小 5 尺）。
- **剧场思维模式（`--mode totm`，或在 `narrative` 硬度下默认启用）**：适合 `talkdnd settings hardness set narrative`（重叙事档）或不需要精确战棋的遭遇：`$CS --state q quick --mode totm --foe goblin:3 --foe archer:1@far --distance 30`。自动生成 3 档抽象距离带（`engaged` 近身 ↔ `near` 中距 30 ft ↔ `far` 远距 60 ft），省略 `@zone` 时按 `--distance` 自动映射（`<=5` 为 `engaged`、`<=35` 为 `near`、`>35` 为 `far`），保留完整掷骰与资源账本。
- **DMG 可选规则（默认全关）**：
  - **夹击（`flanking`）**：仅网格模式生效（ToTM 自动忽略并写一行提示）；默认 `+2` 近战攻击命中加值（可在 `Rules/combat/common/rules.yaml` 改为 `advantage`）。
  - **巨额伤害（`massive_damage`）**：单次 HP 伤害 `>= 50% 最大 HP` 且未归零时触发 `CON DC 15` 豁免与系统休克 d10 表（即死溢出优先）。
  - **混合士气（`morale`）**：普通 NPC 在首次重伤 / 领袖倒地 / 己方半数倒下时做 `WIS DC 10` 豁免，失败获得 `morale-broken` 并驱动 AI 撤退；Boss（带传奇抗性/传奇动作或 `boss`/`elite` 标签）仅输出 `[MORALE]` DM 建议行、不强制溃逃；PC 与 `undead`/`construct`/`morale-immune` 免疫。
  - **法术点数（`spell_points`）**：启用后 `talkdnd level-up` / `char set subclass` 生成 `spell-points` 与 `spell-points-high-6..9`（6–9 环各 1/长休），战斗施法按 DMG 环位点数表扣减；契约魔法与秘法奥义保持独立。
  - **变体负重（`encumbrance`，默认关闭）**：通过 `talkdnd settings optional-rules set encumbrance on` 或 `combat-sim new|quick --encumbrance` 启用。在生物定义中填入总重量 `carried_weight_lb`（磅）。超过 `STR × 5` 时速度减少 10 ft，超过 `STR × 10` 时速度共减少 20 ft，且 STR/DEX/CON 攻击、检定、豁免劣势。
- **形态变换、召唤、骑乘、光源与换装（L3.3）**：
  - 使用 `$CS --state <名字> form Hero goblin-sneak --mode wild-shape --temp-hp 8` 变形，模式也可选 `polymorph`。2014 的溢出伤害转入本体，2024 保留本体 HP，可用 `--temp-hp` 指定临时 HP。用 `form Hero --revert` 还原。
  - 使用 `$CS --state <名字> summon Hero goblin-sneak --cell 4,1 --concentration summon-beast` 召唤一个生物。网格须选可用格，区域地图改用 `--zone <区域id>`。可选 `--alias <名字>`、`--level N`、`--duration <轮数>`。绑定专注后，专注中断时召唤物消散。
  - 使用 `$CS --state <名字> mount <骑手> <坐骑> [--independent]` 骑乘 5 英尺内可触及的同阵营坐骑。受控坐骑只能疾走、撤离或闪避，独立坐骑可自主行动。飞行时用坐骑执行起飞、升降和降落，骑手随坐骑同步高度，保留自己的占地和朝向。地面与空中移动受控坐骑都会消耗坐骑的移动力并按坐骑占地寻路，独立坐骑需直接指挥坐骑移动。用 `dismount <骑手>` 下马，空中下马时无法自行飞行的骑手会坠落。若飞行召唤坐骑消散，按日志提示用 `fall` 结算坠落。
  - 使用 `$CS --state <名字> light Hero --label torch --bright 20 --dim 20` 携带光源，用 `light Hero --off` 熄灭。
  - 使用 `$CS --state <名字> swap Hero sword` 切换到角色已有的武器攻击。示例中的生物、武器和格位请按本场数据替换。
  - **水下战斗**：场景或单元格标记 `underwater: true` 时自动执行水下近战劣势（非短剑/长矛/三叉戟/匕首/标枪且无游泳速度）、远程超正常射程自动落空与火焰伤害抗性。
- **剧场思维范围法术估算（`combat-sim aoe`，只读）**：按 2014 DMG p.249 规则估算无格战下的范围法术波及目标数：`$CS aoe --shape sphere --size 20 [--density normal|clustered|spread] [--json]`（支持 `cone` / `cube` / `cylinder` / `line` / `sphere`）。
- 2014 存档可直接用 `Rules/combat/2014/srd/srd-5.1-monsters.pack.json`（334 种 SRD 5.1 怪物，原冗余 `srd-monsters.yaml` 已退役），2024 存档可直接用 `Rules/combat/2024/srd/srd-5.2.1-monsters.pack.json`（341 种 SRD 5.2.1 怪物）（`content list --kind creature`）。两版 SRD 怪物包已结构化悬停/掘洞、集群战术、魔法抗性、再生与抑止、亡灵坚韧（归零豁免）、充能吐息（`recharge 5-6`）、传奇抗性/传奇动作与施法位/法术引用，战斗引擎自动按版本结算。

## Boss 机制与遭遇预算

- **巢穴战斗（`--in-lair`）**：`new`、`quick`、`simulate` 支持 `--in-lair`，按怪物数据自动套用巢穴加成（例如 2024 Boss 的传奇抗性与传奇动作次数 `+1`），并配合场景或遭遇里的 `lair_actions` 运行。
- **传奇抗性**：`save`、`cast`、`use`、`legendary`、`lair` 支持 `--no-legendary-resist`（本次豁免失败不自动消耗，留给 DM 决定）与 `--use-legendary-resist`（手动策略下显式消耗一次将失败改为成功）。`status` 在 DM 视图显示 `LR: 剩余/上限`，`--player` 视图隐藏。
- **传奇动作（`combat-sim legendary`）**：其他生物回合结束后，`next` 日志会提示尚有剩余点数的 Boss；DM 用 `$CS --state <名字> legendary <Boss> <能力 id> [目标...] [--pos X,Y|--aim 目标]` 执行回合外传奇动作。自身回合开始自动回满点数；同一生物回合末每名 Boss 最多执行 1 项，失能或死亡时不可用；复用统一结算管线，自动接入玩家反应窗口。`status` 在 DM 视图显示 `LA: 剩余/上限`，`--player` 视图隐藏。
- **巢穴动作（`combat-sim lair`）**：当 `next` 跨过先攻 20（同值居后）且所属 Boss 存活且未失能时，日志提示巢穴节点就绪；用 `$CS --state <名字> lair <能力 id> [目标...] [--pos X,Y|--aim 目标]` 结算（默认不可连续两轮选同一项，每轮限 1 次）。
- **遭遇预算评估（`combat-sim budget`，只读）**：不读写任何存档或状态文件，直接按当前版本 `Rules/combat/<edition>/rules.yaml` 里的表评估难度：
  - 示例：`$CS --rules 2014 budget --party 5,5,5,5 --monsters troll:2,mage:1`、`$CS --rules 2024 budget --party 17,17,17,17 --monsters adult-red-dragon:1`、`$CS --rules 2024 budget --party 5,5,5,5 --cr 3:2,5:1 --json`。
  - `--monsters` 与 `--cr` 可单独使用也可组合；怪物优先读取 `xp`，缺省时按 `cr` 查同版本 CR→XP 表（全部 SRD 怪物开箱即用）。
  - 2014 按每名 PC 的 `Easy`/`Medium`/`Hard`/`Deadly` 阈值累计，并根据怪物总数与队伍人数乘数（`<3` 人升一档上限 `×4.0`，`>=6` 人降一档下限 `×0.5`）评为 `Trivial`/`Easy`/`Medium`/`Hard`/`Deadly`；2024 无数量乘数，直接累加原始 XP 对比 `Low`/`Moderate`/`High` 预算，输出 `Below Low`/`Low`/`Moderate`/`High`/`Above High` 与剩余预算空间。
- **动态遭遇平衡（`combat-sim balance`，只读）**：在静态 XP 预算之外直接跑蒙特卡洛推演（默认 200 局），结合队伍真实残血与资源消耗评估胜率与灭团风险，只给 DM 参考、不写任何文件：
  - 示例：`$CS balance --foe goblin:4,bugbear:1 --from-party-state --target-tier moderate --json`。
  - `--from-party-state` 自动读取 `<存档>/combat/party-state.yaml`（缺失时报错拒绝，不静默退回满血）；输出包含 `party_win_pct`、`enemy_win_pct`（敌方胜率）、`tpk_pct`（结束时全队死亡的场次占比，倒地但存活不计）、`avg_rounds`、`avg_party_hp_remaining_pct`、`tpk_alert`（TPK ≥ 10% 预警）及具体增减怪物数量建议（`suggestions`）。
- **高频专长机械化（Top 15）**：`Rules/combat/{2014,2024}/features.yaml` 已按版本内置 15 项核心专长（Alert、Tough、Lucky、Savage Attacker、Tavern Brawler、War Caster、Great Weapon Master、Sharpshooter、Sentinel、Polearm Master、Resilient、Heavy Armor Master、Spell Sniper，以及 2014 Mobile / 2024 Speedy & Musician），由 `talkdnd char <名字> features sync` 自动写入角色卡 combat 块（Lucky 同步发放 `luck-points` 资源池）。

## 登记与结束遭遇

新建战役内的遭遇会登记为开放。用 `$CS --state <名字> encounter status` 查状态。战斗结束、队伍撤退或 DM 中止遭遇时，用 `$CS --state <名字> encounter close --reason "<原因>"` 记录结束；成功后打印 `closed <登记 id> — <原因>`（`--player` 视图只显示 `closed <登记 id>`，不泄露原因）。先处理待确认的反应，并结清这场遭遇接管的世界时间。

结束后可以查看战况和日志，战斗动作与队伍同步会拒绝使用已结束的状态。可以用新名字建立下一场遭遇，或在确认原遭遇已结束后复用名字。

旧遭遇显示 `unregistered`。DM 核对其所属存档后，可用 `encounter register` 登记为开放，或在 `encounter close` 上加 `--confirm-legacy` 直接记录为已结束。遇到 `unverified` 时先核对文件和队伍的归属。

## 玩家视图：未识别怪物的名称遮蔽

`status`、`map`、`log`、`simulate` 默认是 DM 视图，显示真实名字。要给玩家看同一份内容时加 `--player`：

```
$CS --campaign "$COMBAT_SIM_CAMPAIGN" --player log --tail 20
$CS --campaign "$COMBAT_SIM_CAMPAIGN" --player status
$CS --campaign "$COMBAT_SIM_CAMPAIGN" --player map
```

- `--player map` 只显示至少一名存活玩家角色（或 party 成员）通过 `can_see` 看见或震颤感知定位到的敌人，不泄露视野外敌人的位置、姓名或 HP；已可见但未识别的敌人标为 `M1`/`M2`… 并附外观描述，`--center <目标>` 指向不可见敌人时直接报错，不充当迷雾探测。

- 未识别的怪物显示 `appearance`（creature 数据里的字段），或 `$T identify --appearance <东西> "<描述>"` 写的覆盖值，否则用「一只大型野兽」这样的体型+类型描述。
- 玩家查看 `log` 或 `status` 时，可以加 `--hide-dc` 单独隐藏检定 DC。日志仍显示骰值和成败，JSON 中的持续状态仍显示豁免属性。原始数值保留在本地存档。
- 识别后用 `$T identify <东西>` 记录，`identified.yaml` 里 `identified: true` 的条目恢复真名；PC 和同伴永远显示真名。
- `identified.yaml` 默认从 `--campaign` 指向的存档（`<存档>/combat/campaign.yaml` 的上一级）读取；也可以加 `--save Saves/<存档>` 或设 `TALKDND_SAVE`。
- `combat-sim roll` 的每次掷骰也会追加到 `<存档>/rolls.log`（同上定位存档），`$T log rolls` 可查。
- 战斗状态命令（`attack`、`cast`、`use`、`save`、`check`、`damage`、`init`、`deathsave`、`rest` 等）产生的掷骰行也会自动追加到同一份 `rolls.log`；只写入含骰式（如 `1d20(`、`1d6(`）的行，条件/叙述行不写入，战斗 state 日志保持原样。

## 经验、升级与战利品

账本在 `Saves/<存档>/progress.yaml`（XP、每人钱袋与物品、公共 `party` 钱袋），每次变动都记一行到会话日志。

**升级方式固定为混合制**（没有开关）：小任务、事件给 XP；重大剧情节点或篇章结束由 DM 直接给一级（里程碑）。

- `talkdnd xp add 450 --category combat --reason "博物馆守卫"`：平分（余数报告）。类别：`combat`、`noncombat`、`quest`、`discovery`、`roleplay`、`milestone-minor`。`--reason` 必填；同一理由不会给第二次（真的发生两次加 `--again`）。
- `talkdnd xp add --difficulty hard --category noncombat --reason "与男爵谈判"`：按存档版本的表算（2014 DMG p.82 easy/medium/hard/deadly；2024 DMG 第 4 章 low/moderate/high），按每人等级相加后平分。非战斗挑战只有真有失败风险才给；小里程碑按 easy/low。
- 上限：XP 最多让角色领先卡面一级，多出的记为 `capped` 不发；越过门槛时会提示——在下次长休或本节结束时 `level-up`，或留给即将到来的里程碑。
- `talkdnd level-up <角色|all> --milestone --reason "泥沼石已被中和"`：重大剧情节点直接升级，并把 XP 提到新等级门槛；同一事件同一角色只能升一次。黄金宝库：每个劫案结束、下一个劫案等级更高时用它。
- `talkdnd xp show`：每人等级/XP/下一门槛、冒险进度轨（黄金宝库各劫案等级，标出队伍当前等级）、最近一次奖励。账本 `xp_log` 记每笔（日期、类别、理由、每人、难度、被扣上限）。
- 时机：在长休或本节结束时升级；如果在长休之外升级，当前与最大 HP 一起增加，但已用的法术位和资源不恢复（2024 DMG 第 2 章）。
- `talkdnd level-up <角色> [--hp avg|roll|<玩家掷出的数>] [--class rogue] [--ignore-prereq --dm-confirm "<理由>"]`（XP 够时，不加 `--milestone`）：改角色卡 combat 块（等级、HP、熟练加值、生命骰、熟练豁免/技能/命中），追加 `## 升级记录`，列出新职业特性、子职与属性提升提示。跨职业 `--class` 默认按存档所选版本（2014 / 2024）的 `classes-<版本>.yaml` 严格校验原职业与新职业属性先决条件、发放兼职熟练项并生成混合生命骰与合并 ECL 法术位；若桌规允许豁免先决条件，须显式传 `--ignore-prereq --dm-confirm "<理由>"`（写入输出、会话日志与升级记录审计）。兼职后按职业选子职用 `talkdnd char <角色> set subclass <子职> --class <职业>`，短休指定生命骰池用 `talkdnd char <角色> rest short --hd N --die d10`。正文（特性、法术）和玩家一起改；之后 `combat-sim party sync --from-state <名字>`。
- `talkdnd loot add --gp 50 "治疗药水" --to party`、`loot give --from party --to yier --gp 10 钥匙`、`loot split`（公共钱平分）、`loot spend --from yier --gp 5`、`loot show`。钱统一按铜币记，显示为 gp/sp/cp。
