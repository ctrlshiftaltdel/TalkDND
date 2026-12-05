# 旅行步速与耗时（`talkdnd travel`）

> 本文件是 `AGENTS.md` 的参考章节，按需查阅。世界时间与检查点机制见 `docs/world-time.md`。

## 这是什么

`talkdnd travel` 根据存档的规则集版本（`2014` SRD 5.1 p.84–85 或 `2024` SRD 5.2.1 p.12, p.192），由玩家选择步速（`fast | normal | slow`）、行程（`--miles` 或 `--days`）与地形（`--terrain`）计算耗时：

- **`travel plan`**：只读预览实际步速、精确秒数、规则来源、步速效果与超时/跨日提示；**不写任何文件、不推进世界时间、不记日志**。
- **`travel commit`**：在已启用世界时间的存档上，一次性推进 v2 精确世界时钟并追加一条结构化会话日志（`旅行步速：...，+N 秒，总秒数 M`）。
- **与叙事节奏隔离**：`settings style pace`（slow/standard/fast）是叙事节奏，与旅行步速无关，`travel` 永不读取或修改它。

## 两版规则差异（严格隔离）

| 维度 | 2014（5e SRD 5.1 p.84–85） | 2024（5.5e SRD 5.2.1 p.12, p.192） |
|---|---|---|
| 小时列（`--miles`） | Fast 4 / Normal 3 / Slow 2 英里/时 | 同左 |
| 日列（`--days`） | Fast 30 / Normal 24 / Slow 18 英里/日（不等于 8×小时） | 同左 |
| 地形机制 | `--terrain normal\|open\|difficult`；`difficult` 使距离/速度减半，步速档位不变 | `--terrain` 按 p.192 地形表钳制最高步速（如 `mountain`/`swamp` 最高 `slow`）；`waterborne` 拒绝并交由 DM 按船速裁定 |
| 良好道路 | 不支持（`--good-road` 退出码 2） | `--good-road` 使地形最高步速提高 1 档（`slow→normal`、`normal→fast`） |
| 步速效果 | Fast 被动感知 −5；Normal 无；Slow 可潜行 | Fast Wis(感知/生存) 与 Dex(隐匿) 检定劣势；Normal Dex(隐匿) 劣势；Slow Wis(感知/生存) 优势 |

## 边界与 DM 裁定

- **强制/延长行军（>8 小时）**：`--miles` 单段超过 8 小时时，程序仅提示每多 1 小时的体质豁免 DC（`DC = 10 + 超出小时数`）及力竭风险，**不自动掷骰、不自动施加力竭**。
- **跨日标签**：程序不做历法算术；跨日后由 DM 显式执行 `talkdnd time set --date <新日期>`。
- **检查点回退**：`travel commit` 写入 v2 精确时钟，v2 快照（`checkpoint snapshot`）包含 `world-time.yaml`，可在需要时用 `checkpoint restore <id> --yes` 显式回退。
