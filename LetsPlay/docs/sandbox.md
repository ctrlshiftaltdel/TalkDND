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
