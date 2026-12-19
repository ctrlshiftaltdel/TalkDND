# 原创沙盒冷启动与战役基调护栏

> 本文件是 `AGENTS.md` 的参考章节，按需查阅。适用于脱离官方冒险书的原创团（`chargen set adventure none`）或需要明确世界观基调与玩家共创设定的跑团。

## 1. 战役基调护栏（`talkdnd settings tone`）

开局时与玩家对齐世界观基调，避免局中出现破坏画风的越界要求（例如在低魔中世纪要求搓现代热兵器）。设置保存在 `Saves/<slot>/save-meta.yaml` 的 `settings.tone`，并在 `talkdnd start` 摘要中置顶展示：

```bash
# 查看当前基调与护栏
bin/talkdnd settings tone

# 设定魔力等级（low | standard | high）、科技上限（medieval | renaissance | magitech | steampunk）、战役风格（heroic | gritty | intrigue | exploration | horror | sandbox）
bin/talkdnd settings tone set magic low --reason "开局商定低魔边境"
bin/talkdnd settings tone set tech medieval --reason "中世纪冷兵器"
bin/talkdnd settings tone set style sandbox --reason "局势沙盒"

# 添加/移除显式世界观护栏
bin/talkdnd settings tone boundary add "无现代热兵器与现代科学公式" --reason "开局共识"
bin/talkdnd settings tone boundary remove "无现代热兵器与现代科学公式" --reason "换风"
```

遇到明显越界的行为时，DM 应按当前基调给出**符合世界观的温和拒绝**，并提供同基调的替代方案，而不是生硬说教或放任数值失控。

## 2. 局部生长的原创沙盒冷启动（`talkdnd sandbox`）

参考 2024 DMG 第 5 章「从局部出发（Start Local）」最佳实践：原创团开局**不要**一次性抛给玩家整套宏大历史，而是只固化三样东西：

1. **1 个起始城镇（Hub）**：名称、一句话定位、感官氛围。
2. **2–3 个周边兴趣点（POI）**：名称、相对距离、传闻/钩子，状态随探索推进（`unvisited` → `visited` → `resolved`）。
3. **1 个当前危机（Active Crisis）**：正在发生的事、如果不干预会恶化的后果、紧迫度。

```bash
# 初始化局部起点（写入 Saves/<slot>/sandbox.yaml，纳入完整性清单）
bin/talkdnd sandbox init \
  --town "灰溪镇" \
  --summary "河谷口的伐木与商队中转镇" \
  --vibe "潮湿木香与晨雾" \
  --crisis "北矿井失联" \
  --stakes "铁匠与商队一周内断料" \
  --urgency "紧迫（3 天内）" \
  --poi "旧磨坊 | 城外半小时 | 夜间传出金属敲击声" \
  --poi "北麓矿道 | 半日路程 | 入口立着新的警告木牌"

# 随队伍探索按需扩写新兴趣点，或更新状态
bin/talkdnd sandbox poi add "雾林古塔" --distance "一日路程" --hook "据说藏着旧纪元路标"
bin/talkdnd sandbox poi status POI-001 visited

# 持久化玩家在对话中提出的共创设定（同步写入 sandbox.yaml、canon.md 与会话日志）
bin/talkdnd sandbox fact add "酒馆老板老莫是我多年前在边防军里的旧识"
bin/talkdnd sandbox show
```

## 3. 势力与威胁时钟（`talkdnd clock`）

用**局势沙盒**取代线性剧本：只定义各势力动机与反派在无干预下的行动时间线，不预设过关路径。时钟存放在 `Saves/<slot>/clocks.yaml`（纳入完整性校验）：

```bash
# 新建势力/威胁时钟（可设 --cadence-days 随 `talkdnd time advance` 自动推进，--dm-only 隐藏于玩家视图）
bin/talkdnd clock add "红手渗透城门" --faction "红手盗贼团" --segments 6 --cadence-days 2 --consequence "夜半内应打开北门"
bin/talkdnd clock add "巫妖聚魂仪式" --faction "灰塔密教" --segments 8 --cadence-days 3 --consequence "墓园亡灵苏醒" --dm-only

# 查看时钟（默认玩家视图，--all 显示 DM 视图含 [DM]）
bin/talkdnd clock list
bin/talkdnd clock list --all
bin/talkdnd clock show CLK-001

# 因果推进（+N）或玩家干预延缓（-N），填满自动变为 triggered 并输出后果
bin/talkdnd clock tick CLK-001 --steps 1 --reason "玩家绕道耽搁一夜"
bin/talkdnd clock tick CLK-001 --steps -1 --reason "玩家截获内应密信"

# 结局收敛
bin/talkdnd clock resolve CLK-001 --outcome "内应被捕，盗贼团转入地下"
```

## 4. 2024 堡垒系统（`talkdnd bastion`，L3.1）

2024 DMG 堡垒系统存储在 `Saves/<slot>/bastion.yaml`（纳入完整性清单与检查点，5 级起可用；2014 存档默认拒绝，除非在 `house-rules.md` 单独写一行 `bastion: enabled` 或 `堡垒：启用`，也可传 `--allow-house-rule`）：

```bash
# 初始化角色堡垒并建造设施（基础设施不受特殊设施上限限制；特殊设施上限按等级 L5:2 / L9:4 / L13:5 / L17:6）
bin/talkdnd bastion init --owner <角色ID> --name "灰溪堡"
bin/talkdnd bastion facility add --owner <角色ID> --kind special --name "Armory"
bin/talkdnd bastion facility add --owner <角色ID> --kind basic --name "Bedroom"

# 下达堡垒指令（Craft / Empower / Harvest / Maintain / Recruit / Research / Trade）
bin/talkdnd bastion order --owner <角色ID> --facility "Armory" --order craft --note "铸造盾牌"

# 执行堡垒回合（自动校验 world-time.yaml 7 天周期，Maintain 时掷 d100 堡垒事件表并记入 rolls.log）
bin/talkdnd bastion turn --owner <角色ID>
bin/talkdnd bastion show --owner <角色ID>
```

## 5. DMG 宝藏生成（`talkdnd treasure roll`，L3.2）

支持 2014（Tables A–I）与 2024（Arcana / Armaments / Implements / Relics）SRD 宝藏池，全部掷骰经统一 RNG 并写入 `rolls.log`；加 `--into-loot` 可直接将货币与物品入账至 `progress.yaml` 公共池（`party`）：

```bash
bin/talkdnd treasure roll --cr 5-10 --kind hoard --into-loot
bin/talkdnd treasure roll --cr 3 --kind individual --edition 2014 --json
```
