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

- **强制/延长行军（>8 小时）**：`--miles` 单段超过 8 小时时，程序默认仅提示每多 1 小时的体质豁免 DC（`DC = 10 + 超出小时数`）及力竭风险；如需直接用统一 RNG 掷骰并记录到 `rolls.log` 与会话日志，可在 `travel commit` 上显式追加探索选项：
  - `--forage`（觅食：生存检定 vs 地形 DC 10/15/20，成功产 `1d6 + mod` 磅口粮/淡水）
  - `--navigate`（导航：生存检定 vs 地形 DC 10/15，失败迷航损失 `1d6` 小时，额外时间和行程一起计入本次提交）
  - `--weather`（DMG 天气三表：气温/风力/降水）
  - `--encounter-check`（随机遭遇检定：`1d20 >= 18` 触发）
  - `--forced-march` 对 `--miles` 行程按含迷航延迟的总时长计算，超出 8 小时的部分向上取整到小时。按最高 DC 掷一次体质豁免，其余豁免与力竭由 DM 裁定。未超过 8 小时不掷骰。`--days` 包含休息，连续行军时长由 DM 裁定。
  - 可配合 `--check-mod N` 与 `--seed N`（复现/测试）。
- 含迷航时间超过单段 7 天上限时，提交失败，时钟与日志保持不变。请拆段后重试。
- **跨日标签**：程序不做历法算术；跨日后由 DM 显式执行 `talkdnd time set --date <新日期>`。
- **检查点回退**：`travel commit` 写入 v2 精确时钟，v2 快照（`checkpoint snapshot`）包含 `world-time.yaml`、`chase.yaml` 与 `challenges.yaml`，可在需要时用 `checkpoint restore <id> --yes` 显式回退。

## 追逐战（`talkdnd chase`）与技能挑战 / 复杂陷阱（`talkdnd challenge`）

- **DMG 追逐战（`Saves/<slot>/chase.yaml`）**：
  - `talkdnd chase start --env urban|wilderness --quarry <猎物> --pursuer <追击者> [--distance 30] [--escape-distance 120] [--speed 30] [--con-mod 1]`
  - `talkdnd chase dash <参与者> [--seed N]`：消耗 `3 + CON` 免费疾走；耗尽后自动掷 CON DC 10 豁免，失败增加力竭（5 级自动脱队）。
  - `talkdnd chase step [--seed N]`：推进一轮，按环境掷 `1d20` 阻碍表并判定追上或逃脱。
  - `talkdnd chase status [--json]`（只读）/ `talkdnd chase end [--reason <原因>]`。
- **技能挑战与复杂陷阱（`Saves/<slot>/challenges.yaml`）**：
  - `talkdnd challenge start --title "<名称>" [--successes 6] [--failures 3] [--no-repeat-skill] [--trap-init 20]`
  - `talkdnd challenge check <id> --actor <角色> --skill <技能> --dc <DC> [--bonus N] [--seed N]`：启用 `--no-repeat-skill` 时拒绝同一角色重复使用同一技能（零状态变更）。
  - `talkdnd challenge tick <id> [--note "<说明>"]`：记录复杂陷阱在先攻节点（如先攻 20）的触发轮次。
  - `talkdnd challenge status [--json]`（只读）/ `talkdnd challenge end <id> [--reason <原因>]`。
- 所有追逐与技能挑战掷骰均经统一 `DiceRng` 写入 `rolls.log` 并追加会话日志；两份侧车均纳入 `integrity` 与 `checkpoint`。
