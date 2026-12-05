# 社交交涉与 NPC 态度（`entity attitude` / `relation` / `check`）

> 本文件是 `AGENTS.md` 的参考章节，按需查阅。实体与关系契约见 `docs/campaign-continuity.md` §4.3/§4.4。

## 这是什么

CLI 为社交交涉提供三项基础支撑，同时保持 DM 裁定权与防剧透边界：

1. **NPC 态度记录（`friendly | indifferent | hostile`）**：
   - 建档时可带 `--attitude <值>`（仅限 `npc` 类型）。
   - 局中变化用 `$T entity attitude <id|名称> <friendly|indifferent|hostile|clear>` 更新并记日志。
2. **PC 进入关系台账（`char:<id>`）**：
   - `$T relation add --type <类型> --from <实体或角色> --to <实体或角色>` 支持以 `char:<角色id>`（或唯一角色名）引用 `Characters/` / `NPCs/` 中的角色卡。
   - 若任一端是 `dm_only` 实体，整条关系在玩家视图（`relation list/show/context` 与 `knowledge context`）中保持隐藏。
3. **2024 Influence 检定辅助（`talkdnd check`）**：
   - 仅在 **2024（5.5e）** 存档且检定技能为 `persuasion | deception | intimidation | performance | animal-handling` 时，可使用 `--attitude <态度>` 或 `--npc <公开NPC>`。
   - 映射：`friendly` → 优势；`hostile` → 劣势；`indifferent` → 无修正；日志标注来源。**2014 存档拒绝这两个参数**（由 DM 按桌规裁定并按需手传 `--adv`/`--dis`）。

## DM 交涉流程与边界

- **先确认请求再掷骰**：玩家未确认具体请求与方式前，不掷骰、不写后果。
- **DC 由 DM 设定**：程序永不自动设定或修改 `--dc`；2024 Influence 可参考「默认 DC 15 或目标智力值取高」，由 DM 决定并传入 `--dc`。
- **Unwilling 不掷骰**：NPC 明确不可能答应的请求，直接拒绝，不强行用检定改变其本性或阵营。
- **不自动写后果、不自动冷却**：`check` 只掷骰与记日志；成功后的情报揭示仍由 DM 决定并调用 `reveal add` / `memory add`。2024 的 24 小时重试冷却由 DM 结合 `time advance` 裁定，同一请求重掷不得重复记 `reveal`。
- **隐藏 NPC 防护**：`--npc` 仅解析公开 NPC；若 NPC 为 `dm_only`，请 DM 直接传 `--attitude <值>`，避免在玩家日志中泄漏隐藏实体名。
