# 掷骰

> 本文件是 `AGENTS.md` 的参考章节，按需查阅。路径都相对于游戏文件夹（解压出来的那个文件夹，名字随意）。


所有骰子都走 `bin/combat-sim roll`（Windows：`bin\combat-sim.exe roll`）。输出是完整算式：每颗骰子、修正值和总和，例如 `1d20(9)+5=14`。

**表达式语法**

| 写法 | 含义 |
|------|------|
| `1d20+5`、`2d6+1d4-1` | 多项相加减，整数修正 |
| `1d20-1d4` | 减去一颗骰（如灾祸 Bane） |
| `2d20kh1` / `2d20kl1` | 掷 2 颗保留最高 / 最低 1 颗 |
| `4d6dl1` / `4d6dh1` | 掷 4 颗去掉最低 / 最高 1 颗 |
| `d%` 或 `1d100` | 百分骰 |
| `--adv` / `--dis` | 优势 / 劣势，只用于「一颗 1d20 + 修正」；两者同时出现互相抵消 |
| `--dc N` | 与 DC 比较，输出 PASS / FAIL |
| `--crit` | 重击：所有伤害骰数量翻倍，修正只加一次（2014 与 2024 相同） |
| `--json` | 机器可读输出 |

只接受规则用到的骰子：d4、d6、d8、d10、d12、d20、d100（d%），以及规则偶尔提到的 d2、d3。d7 之类会被拒绝。被去掉的骰子用方括号标出：`4d6dl1(5,3,[1],6)=14`。

**常用配方**（`R=bin/combat-sim roll`）

| 场合 | 命令 |
|------|------|
| 能力检定 / 技能检定 | `$R 1d20+7 --dc 15`（DC 公开时；暗骰就不加 `--dc`，自己比较） |
| 豁免 | `$R 1d20+3 --dc 13` |
| 优势 / 劣势 | `$R 1d20+5 --adv` / `$R 1d20+5 --dis` |
| 攻击检定 | `$R 1d20+6`，与 AC 比；天然 20 重击，天然 1 失手 |
| 伤害 | `$R 1d8+3` |
| 重击伤害 | `$R 1d8+3 --crit` |
| 先攻 | `$R 1d20+2` |
| 属性生成（4d6 去最低，掷 6 次） | `$R 4d6dl1` 掷 6 次 |
| 死亡豁免 | `$R 1d20`：10 以上成功；天然 1 记两次失败；天然 20 恢复 1 HP |
| 生命骰（短休） | 每花一颗：`$R 1d10+2`（职业骰 + 体质调整值） |
| 百分比 / 随机表 | `$R d%`，或按表格大小 `$R 1d6`、`$R 1d8` |

战斗中优先用战斗命令（`attack`、`save`、`check`、`deathsave`、`heal`、`rest`），它们按规则自动处理优劣势、重击和资源。给已有战斗记录额外的骰子时加 `--state <名字>`，结果会写进该战斗日志。

## 骰子显示：开 / 关

默认**开**，局中可随时切换，每次改动写进会话日志：

```
$T settings                 # 看当前设置
$T settings dice off        # 关：只叙述结果
$T settings dice on         # 开：展示完整算式
$T log rolls --last 5       # 查看最近的掷骰记录
```

`$T start` 的摘要会显示当前设置。

**开（默认）**：把程序输出原样给玩家，说明用途。

> 你贴着墙摸过去。潜行：`1d20(14)+7=21` vs DC 12 PASS——守卫没有回头。

**关**：只叙述角色能感知到的结果，不报骰值、DC、修正、HP 数字。

> 你贴着墙摸过去，脚步压得很低。守卫朝另一边打了个哈欠，没有回头。

关掉显示**不会停止掷骰**：所有骰子仍由程序掷，并写进 `Saves/<存档>/rolls.log`；`talkdnd check`、`chargen roll`、`level-up --hp roll`、`combat-sim roll` 以及战斗状态命令（attack/cast/use/save/check/damage/init/deathsave/rest 等）中带骰式的行都会记。给 `combat-sim roll` 加 `--save Saves/<存档>`（或设 `TALKDND_SAVE`）就会写进同一份日志；`start` 摘要里的「骰子显示」也会提醒当前状态。

**例外**：结果会影响玩家决策时（护盾术、幸运、激励、诗人激励等），自然地提示，不必报数字：

> 这一下打得很重，你要不要用护盾术挡一下？

玩家同意后再按规则结算；不要把“用了会不会亏”算给玩家听。

**记录**：每次掷骰都把程序输出原样抄进当次会话日志，写明是谁、为了什么、DC 或 AC、结果。不得因为结果不好重掷（见 `AGENTS.md` 桌规「预掷纪律」）。即使显示为“关”，日志和 `rolls.log` 里的记录也不删。

建卡掷属性用 `bin/talkdnd chargen roll`（内部是同一个骰子引擎，结果自动记日志，不能重掷）。

## 战斗外的检定：`talkdnd check`

不用自己算调整值：`talkdnd check <角色> <技能|属性|save:属性|init|tool:工具> [--ability 属性] [--dc N] [--adv|--dis] [--extra 1d4|+2]`。

- 调整值从角色卡的战斗数据块读取。队友和玩家角色都在 `Characters/`，剧情 NPC 在 `NPCs/`（熟练技能用 `skills`，豁免用 `saves`，其余用属性调整值）。
- 工具检定：`talkdnd check <角色> tool:<工具名> --ability <str|dex|con|int|wis|cha>`。同一工具在不同场景可用不同属性，所以检定属性必须显式给出，程序不会从工具名猜测；缺属性或属性写错会直接报错。
- 工具熟练只看结构化角色数据（`Saves/<存档>/sheets/<id>.yaml` 的 `tools` 列表），不看角色卡正文。已熟练：属性调整值 + 当前熟练加值；未熟练：只加属性调整值与 `--extra`，输出会明确标注 `not proficient (no proficiency bonus added)`。写法正确但角色没练过的工具同样按未熟练检定，不会静默当成已熟练。
- 工具名忽略大小写、多余空格、撇号/引号，连字符当空格（`thieves' tools`、`Thieves Tools`、`thieves-tools` 一样），另有少量常见别名（如 `thief's tools`、`dice sets`）；参数写错报错，不会猜。
- 例：`talkdnd check Bruni perception --dc 15`、`talkdnd check bruni save:con --dis`、`talkdnd check Ilsa stealth --adv --extra 1d4`（神导术）、`talkdnd check Rina tool:thieves-tools --ability dex --dc 15`。
- **群体检定**：`talkdnd check group <技能|属性> --dc <N> [--characters a,b] [--adv|--dis] [--json]`——为全队（或指定角色）分别掷骰并按半数及以上成功判定整队结果，自动记入会话日志与 `rolls.log`。
- **被动值汇总**：`talkdnd check passive [--characters a,b] [--json]`——只读列出队伍的被动察觉、被动洞察与被动调查，不写存档。
- **环境危害豁免**：`talkdnd check hazard <危害名> --ability <str|dex|con|int|wis|cha> --dc <N> [--characters a,b] [--adv|--dis] [--json]`——用于严寒（`extreme-cold`）、酷热（`extreme-heat`）、强行军（`forced-march`）、窒息（`suffocation`）或陷阱（`trap`）等全队豁免，自动记入会话日志与 `rolls.log`。
- 结果自动写进最新的会话日志。战斗中仍用 `combat-sim check/save`。
