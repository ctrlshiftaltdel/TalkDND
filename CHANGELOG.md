# 更新日志

本文件记录 TalkDND 每个发布版本的变化，按版本从新到旧排列。版本号规则见 [docs/versioning.md](docs/versioning.md)。GitHub Release 的说明文字由本文件对应的版本小节生成（`cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- release-notes <版本>`）。

每个版本分为：**新功能**、**变更**、**修复**、**更新说明 / 迁移**、**已知限制**。括号里的 `#N` 是合并的 PR。

## v1.28.0 — 2026-12-28

### 新功能

- **内置资产图片数字化 v2 归档与运行时（Phase 6A–6D）**：
  - 正式归档 8 份确定性双构建一致的 `talkdnd-assets-*-v2.zip`（总计 **61.23 MiB**，较 v1 `130.18 MiB` 下降 **52.96%**；`core` 由 `67.11 MiB` 降至 **19.50 MiB**），并将 `LetsPlay/assets-lock.json` 正式切换至 v2 锁（`min_cli_version: "1.28.0"`），同时永久保留 8 份不可变 `*-v1.zip` 归档与旧版 URL 兼容。
  - 支持 `book.manifest.json` `schema_version: 2` 视觉资产目录（`visual-prompts.json`、`map-25d.json`、`map-topology.json`、`handout-text.json`）与双代（v1 / v2）隔离兼容校验；13 本书正文零丢失、1,698 项 v1 来源守恒（含 76 项审定核销）、14/14 Keys 原生公开玩家地图 ID 100% 延续、17/17 玩家许可放行且 DM 专有图严格阻断。
  - 新增确定性玩家投影管线：`map-25d` 公开投影与零泄密 SVG 渲染器（`map-svg-1`，跨 Linux/Windows/macOS 逐字节一致）、`handout-text` 精确 LF/非 LF 渲染（`text-lf-1`）与纯 Rust RIFF/WebP 洁净容器校验（拒绝 `EXIF`/`XMP `/`ICCP`/`ANIM`/`ANMF` 与越界/尾部载荷）。
  - 新增 `talkdnd adventure index assets` / `describe`（含冒险进度闸门与 `--prompt` 隔离）及 `talkdnd asset verify --visual-report --json`。
  - 落地 v1 → v2 两阶段原子升级事务、旧文件篡改保护（`--repair` 不绕过）、故障注入回滚恢复与 `handouts-v2.yaml` 失败关闭覆盖层。

### 变更

- `talkdnd-dev verify-bundle` 补齐纯 `std` 隔离 v2 树全量语义校验、`index/structured.json` 独立核验、v1 基线来源/公开 ID 100% 核销（`--v1-lock` 与 `--writeoffs`）、同目录混放 16 包安全审计及 ZIP 压缩方法/目录白名单收紧。
- `.github/workflows/ci.yml` 新增三平台 `contract-fixtures`、`visual-golden` + `visual-golden-compare`、`upgrade`、`release-root` 离线引导验证与 `acceptance-53eu` 作业，并清理临时分支触发规则；`.github/workflows/release.yml` 固定 `macos-15` 且主程序包严格排除 `assets/`、源 PDF 与 `.local/`。
- 四 crate 版本升至 `1.28.0`；`LetsPlay/AGENTS.md` 保持 150 行上限，`tools/combat-sim/src` 保持只读，`tools/talkdnd-dev` 保持 0 外部依赖，`deny.toml` 零放宽。

### 修复

- 修复 `talkdnd knowledge search` 在无位图（纯语义/矢量）v2 handout 条目下的检索兼容问题，避免缺失 `img` 字段导致跳过合法记录。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.28.0` 发布包覆盖到现有游玩目录，既有 `Saves/`、自导入 PDF 书目录与 `Rules/rulings*.md` 原样保留。`STATE_SCHEMA_VERSION` 保持 `1`，主存档 schema 保持 `10`（Linux ext4 成长协议存档保持 `11`）。
- **资产升级**：已安装 v1 内置资产的用户升级至 `v1.28.0` 后，运行 `talkdnd asset install all`（或按需指定 `core` / `adventure-<slug>`）即可通过两阶段原子事务平滑升级至 v2 归档；旧版 `v1.27.0` 仍可继续从主分支 `*-v1.zip` URL 正常下载。

### 已知限制

- 6 份冒险包（`candlekeep-mysteries`、`curse-of-strahd`、`journeys-through-the-radiant-citadel`、`keys-from-the-golden-vault`、`storm-kings-thunder`、`the-wild-beyond-the-witchlight`）因保留必要战术/劫案地图位图清晰度高于软预算，但均远低于 50 MiB 单包硬上限，且 8 包总计 61.23 MiB 低于 75.0 MiB 总预算硬上限。
- 6 本冒险包当前 `combat_coverage` 仍为 `none`（`keys-from-the-golden-vault` 为 `partial`，2014 规则）；WebDND 消费端在完成独立契约测试验证前，按兼容性策略维持 v1 固定锁入口（本发布不宣称 WebDND 已切换至 v2）。
- 兼职的 schema-12 D 协议派生、Windows / macOS 受保护成长提交、SQLite Phase F3、`#264` 与 `#343` 保持既有冻结边界。

## v1.27.0 — 2026-12-24

### 新功能

- **授权数字资产内置与离线管理（Phase -1 ～ Phase 4）**：
  - 新增 `talkdnd asset list|install|verify|uninstall` 命令组：支持离线读取随包 `LetsPlay/assets-lock.json`、通过 `--from-dir` 离线导入或经系统 `curl`（仅允许 `https://`）在线下载锁定版本资产包、逐文件 SHA-256 与清单校验、并发写锁（`.talkdnd/assets/asset.lock`）、冲突保护（不覆盖未受管文件或自导入 PDF）、`--repair` 修复损坏受管文件、引用保护卸载与 `--force` 强卸（保留 `Saves/` 与 `.talkdnd/overrides/`）。
  - 同仓 `assets/` 目录以不可变版本归档（目录版本 `2026.12.24-v1`，不启用 Git LFS，经 `raw.githubusercontent.com/ctrlshiftaltdel/TalkDND/main/assets/...` 下载）分发 **8 个 ZIP 包、13 本书、6 个 FULL pack**（`core` 含双版 PHB/DMG/MM 及 6 个 FULL pack；7 个独立冒险包按需安装），安装核心包后双版 `5e-full` / `5.5e-full` 无需本地 PDF、Python 或 `uv` 即可离线开团。
  - 新增开发工具子命令 `talkdnd-dev verify-bundle <dir>`，校验资产包白名单、清单/摘要、双版 `combat-sim content pack verify` / `content check` 以及声明 `combat_coverage.status != "none"` 的冒险包 `combat-sim content check`。
  - 增强 `handout` 覆盖层与防剧透边界：内置书覆盖层独立存于 `.talkdnd/overrides/<book-id>/`，禁止导出 DM-only 图，玩家图缺失时失败关闭且绝不回退至 DM 图。

### 变更

- 主 Release（`.github/workflows/release.yml`）仅打包 `LetsPlay/`（程序、基础 SRD 层、游玩骨架与 `LetsPlay/assets-lock.json`），主程序压缩包不包含 `assets/`，继续严格禁止包含商业正文、图片、FULL pack 或用户数据。
- `pdf2md` 解析加固：修复数据卡属性对中粗体标记剥离与扫描窗口（commit `e9174ba`），`pytest` 增至 **121 passed**。
- 四 crate 版本同步从 `1.26.2` 升至 `1.27.0`；`LetsPlay/AGENTS.md` 保持 150 行上限，`tools/combat-sim/src` 保持只读。

### 修复

- **`talkdnd start` 同步完整书内容包后的完整性校验同步**：`sync_campaign_packs` 改写 `combat/campaign.yaml` 后同步刷新既有 `integrity.yaml` 指纹（保留手改文件的脏标记，不洗白手改），消除绑定 FULL 规则集新档首次 `talkdnd start` 误报 `integrity: combat/campaign.yaml: changed outside the tools` 的问题。
- **`keys-from-the-golden-vault` 冒险战斗数据自包含补齐**：为 `animatronic-allosaurus` 与 `marigold` 补齐自包含属性（移除对非 SRD 生物 `allosaurus` / `scarecrow` 的 `base:` 继承依赖），确保干净根下 `combat-sim content check` 达到 `0 error(s)`。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.27.0` 发布包覆盖到现有游玩目录，既有 `Saves/`、自导入 PDF 书目录与 `Rules/rulings*.md` 原样保留。`STATE_SCHEMA_VERSION` 保持 `1`，主存档 schema 保持 `10`（Linux ext4 成长协议存档保持 `11`）。
- 如需免 PDF 使用双版 FULL 或官方冒险书，升级后运行 `talkdnd asset install core` 与 `talkdnd asset install adventure-<slug>`（或 `--from-dir <目录>` 离线导入）。

### 已知限制

- 6 本冒险包当前 `combat_coverage` 为 `none`（仅提供完整正文、索引、地图与发牌清单用于阅读与手工主持，自动战斗 YAML 另行排期）；`keys-from-the-golden-vault` 为 `partial`（2014 规则）。
- 兼职的 schema-12 D 协议派生、Windows / macOS 受保护成长提交、SQLite Phase F3、`#264` 与 `#343` 保持既有冻结边界。

## v1.26.2 — 2026-12-20

### 修复

- **持久化、隐私隔离与排序加固（PR #606，修复 Issue #605）**：
  - `combat-sim`：临时召唤物（`summoner_id`）不再写入 `party-state.yaml` 或参与队伍资源校验；2014 变形期间（`!keep_base_hp`）落盘本体 HP/max_hp/hit_die/con_mod 而非野兽形态数据；退场战斗者保留至 `removed_combatants`，确保 `--player` 视图继续遮蔽未识别退场怪物名。
  - `talkdnd`（`savedb` / `original` / 审计）：未揭示原创 NPC 登记（含旧日志多行、标题/列表续行及名字含右引号 `」` 续行）从默认玩家 `db search` 中隔离；`save.db` 刷新失败不再跳过主写入后的 `audit::after_command`，并提示用 `talkdnd db rebuild` 恢复（锁定/BUSY 保留原文件 inode，损坏数据页走临时库校验重建）。
  - `talkdnd`（持久化与排序）：同秒检查点按单调 `seq` 保留真实创建顺序并免疫时钟回拨与后缀溢出；`time advance` 在修改 `world-time.yaml` 或会话日志前校验 `clocks.yaml`；`memory remove` 删除最大 ID 后跨重载永不复用旧 ID。
  - `pdf2md`：`worker.py` 的 `save_info` / `prioritise` 同时兼容新规则集值（`5e-srd`/`5e-full`/`5.5e-srd`/`5.5e-full`）与旧值（`2014`/`2024`）。
- **旧会话隐私过滤、飞行骑乘同步与迷航强行军（PR #604）**：
  - `talkdnd`（`savedb`）：过滤旧会话日志中的私密实体与关系记录，避免向默认玩家搜索泄漏；`savedb` 投影版本升至 `v8` 并同时保留 `#606` 与 `#604` 隐私修复。
  - `combat-sim`：同步飞行骑乘状态与高度，覆盖移动、坠落、专注中断与遭遇重载。
  - `talkdnd`（`travel`）：将导航迷航延误计入最终行程时长、强制行军豁免 DC 与日志记录。

### 变更

- 校准 `LetsPlay/README.md` 两处过时的默认战斗 AI 说明，使其与 `v1.23.0`（PR `#588`）及 `LetsPlay/docs/combat.md` 一致（默认有界 `search`，含自动回退与 `--ai utility|legacy` 显式选项）。
- 移除退役的 `docs/EXECUTION-PROMPT.md` 并修正历史归档链接，将 `docs/EXECUTION-PLAN.md` 收敛为 `v1.26.2` 稳态维护基线，同步更新 `AGENTS.md`、`docs/PLAN.md` 与 `docs/PROJECT-CHARTER.md`。
- 完成 `v1.26.2` 隔离 Clean-Root 53-EU 验收复跑（`total=53, fails=0, not_run=0, S=95.4738`，报告见 `docs/decisions/2026-12-20-v1-26-2-53eu-acceptance.md`）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.26.2` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 `1`，主存档 schema 保持 `10`（Linux ext4 成长协议存档保持 `11`）。
- 四 crate 版本同步从 `1.26.1` 升至 `1.26.2`；全工作区实测 **2,166 passed / 0 failed / 11 ignored**（139 suites），`pdf2md` pytest **110 passed**，双版 `content check` 均为 `0 error(s)`（2014: 4 warnings，2024: 6 warnings）。

### 已知限制

- 兼职的 schema-12 D 协议派生、Windows / macOS 受保护成长提交、SQLite Phase F3、`#264` 与 `#343` 保持既有冻结边界。

## v1.26.1 — 2026-12-19

### 修复

- **检查点安全与恢复回滚（PR #602）**：创建检查点时遇到不可读目录、非 UTF-8 文件名或特殊文件立即失败；恢复时删除快照后新增文件失败将触发回滚并报错，JSON 模式也不再写入成功基线。
- **玩家信息隔离与 SQLite 影子索引（PR #602）**：玩家视图（`snapshot diff`、`savedb` FTS/LIKE 搜索与结构化查询 `query_entities`/`query_clocks`/`query_memory`、`knowledge search`）统一过滤隐藏时钟、标记 `［DM］` 的会话记录、NPC 秘密议程与非 `player-confirmed` 记忆；实体/时钟/事件及 DM-only 或含隐藏端点的关系日志统一补齐 `［DM］` 标记并清洗换行；投影指纹升级自动失效旧索引，损坏 YAML 停止重建并保留上次有效索引。
- **CLI 规则边界与战术 AI（PR #602）**：`turn-brief` 限 DM 使用（玩家请用 `--player map`）；显式 `--rules` 透传至 `new`、`quick`、`simulate --encounter` 与 `content pack`；战术 AI 在移动前按计划终点校验交互，到达后再次复核。
- **战斗与规则细节（PR #602）**：
  - 2014 变形按本体剩余 HP 与有效最大 HP 判定即死溢出伤害；法术卷轴施法要求库存并支持专用→通用卷轴回退。
  - 召唤在改变专注前校验指定位置与占地；骑乘要求同阵营且 5 英尺内可达并按占地计算掩蔽；受控坐骑限制动作与借机攻击、允许受控飞行坐骑起降、骑手倒地/失能/阵亡自动解除受控，AI 闪避改为校验 `!action_used && effective_speed > 0 && !SpeedZero`。
  - 变体负重从生物定义读取 `carried_weight_lb` 并按 `STR×5` / `STR×10` 严格阈值判定，法术与心智属性武器攻击豁免重载劣势，先攻（DEX）正常计入重载劣势。
  - 2014 堡垒需要在 `house-rules.md` 单独声明 `bastion: enabled`（或 `堡垒：启用`）或传 `--allow-house-rule`；导航迷航损失时间与行程一并提交，并计入同次 `--forced-march` 豁免 DC 及超 8 小时/跨日提醒。
  - `balance` 逐场统计全员死亡（`tpk_pct`）并与 `enemy_win_pct` 分离；风险分级、单怪 `weaken` 建议与 `[HIGH DEFEAT RISK]` 标记同时参考 `enemy_win_pct`。

### 变更

- 修正 `LetsPlay/docs/{combat,sandbox,travel}.md` 与 `README.md` 示例及提示文案，补充 CLI 示例回归测试与 `query_clocks`/`query_memory` `include_dm` 参数对齐。
- 归档已结项的 Phase L 执行规划至 `docs/archive/V1.24-V1.26-PHASE-L-EXECUTION-PLAN.md`，更新 `AGENTS.md`、`docs/EXECUTION-PLAN.md`、`docs/PLAN.md` 与 `docs/PROJECT-CHARTER.md` 稳态维护基线。
- 完成 `v1.26.1` 隔离 Clean-Root 53-EU 验收复跑（`total=53, fails=0, not_run=0, S=95.4738`，报告见 `docs/decisions/2026-12-19-v1-26-1-53eu-acceptance.md`）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.26.1` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 `1`，主存档 schema 保持 `10`（Linux ext4 成长协议存档保持 `11`）。
- 四 crate 版本同步从 `1.26.0` 升至 `1.26.1`。

### 已知限制

- 兼职的 schema-12 D 协议派生、Windows / macOS 受保护成长提交、SQLite Phase F3、`#264` 与 `#343` 保持既有冻结边界。

## v1.26.0 — 2026-12-19

### 新功能

- **Phase L3.1：2024 DMG 堡垒系统（PR #597）**：
  - 新增 `talkdnd bastion init|facility|turn` 及独立版本化 sidecar `Saves/<slot>/bastion.yaml`（自动纳入 `integrity.yaml` 与 `checkpoint snapshot/restore`，`5e-*` 2014 存档默认拒绝除非经 `house-rules` 显式授权）：按 5/9/13/17 级校验特殊设施上限、支持 7 天世界时钟触发 Bastion Turn 与 `Maintain` d100 堡垒事件表。
- **Phase L3.2：DMG 宝藏堆生成、充能魔法物品与法术卷轴（PR #597）**：
  - 新增 `talkdnd treasure roll --cr ... --kind individual|hoard [--edition auto] [--into-loot] [--seed N]`：严格隔离 2014（表 A–I）与 2024（Arcana/Armaments/Implements/Relics）随机表并遵守 SRD/已解锁 FULL 版权边界，全部掷骰走统一 RNG 并写入 `rolls.log`。
  - 角色卡物品项支持可选 `charges`（`char <who> item charge|recharge`，归零触发 `d20=1` 损毁检定）；新增 `combat-sim cast <who> <spell> --scroll` 校验卷轴消耗、职业法术表资格与超环 `DC = 10 + 环级` 检定。
- **Phase L3.3：变形叠加层、模板召唤、骑乘、水下与动态光源（PR #598）**：
  - 新增 `combat-sim form`（`FormOverlay` 统一覆盖 Wild Shape 与 Polymorph：2014 替换野兽 HP 池并精确结算归零溢出伤害回本体 vs 2024 保留本体 HP 并授予 Temp HP）、`combat-sim summon`（专注绑定模板召唤物，破专注/死亡/到期自动退场清理）、`combat-sim mount|dismount`、`terrain: underwater` 水下环境规则、附着实体的 `LightSource` 动态光源、2024 攻击动作免费拔/收武器与可选 `OptionalRule::Encumbrance`（默认关闭）。
- **Phase L3.4：非战斗危机子系统（PR #598）**：
  - 扩展 `talkdnd travel` 荒野探索循环（`--forage --navigate --weather --encounter-check` 与强制行军批量 CON 豁免）、新增 DMG 追逐战 `talkdnd chase`（相对距离、免费冲刺池 `3 + CON`、并发症表与脱视逃脱）及技能挑战/复杂陷阱 `talkdnd challenge`（复用 `clocks.yaml` 进度与先攻 20 触发节点）。
- **Phase L3.5：AI DM 专属体验工具与跨版纠偏（PR #598）**：
  - 新增只读不对称感官简报 `talkdnd perception-brief`（聚合光照/遮蔽、感官、被动检定与语言）、长战役导演简报 `talkdnd director brief`（DM-only：沉睡任务、临满时钟、NPC 声线/诉求、残血压力与聚光灯均衡）、`entity voice` 声线/诉求扩展，以及 `5.5e-*` 存档 `start` 摘要中的 2024 高频易错差异提示。
- **Phase L3.6：跨平台轻量成长提交设计 RFC（PR #598）**：
  - 新增只读设计文档 `docs/decisions/2026-12-19-cross-platform-advancement-rfc.md`，在不触动 Linux ext4 D 协议、不解冻 Phase J3 的前提下评估 Windows/macOS 轻量单机成长提交方案。

### 变更

- 同步更新 `LetsPlay/docs/{combat,travel,entities,layout,character-data,spellcasting}.md` 与 `docs/PROJECT-CHARTER.md` Decision Log；`LetsPlay/AGENTS.md` 保持 150 行上限，工作区零新增第三方依赖，`tools/combat-sim/src` 维持只读（`0` 可写文件）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.26.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1，主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变。
- 四 crate 版本同步从 `1.25.0` 升至 `1.26.0`。

### 已知限制

- 兼职的 schema-12 D 协议派生、Windows / macOS 受保护成长提交、SQLite Phase F3、`#264` 与 `#343` 保持既有冻结边界（跨平台轻量方案仅产出只读 RFC 待所有者审阅）。

## v1.25.0 — 2026-12-19

### 新功能

- **Phase L2.1：核心职业特性去 `note` 化与 2024 武职/激励原语（PR #594）**：
  - 扩充纯数据驱动引擎原语：`Effect::GrantAction`（支持 `Action Surge`，2024 排除 `magic`/`spell` 标签）、`Trigger::OnDamageTaken` 玩家反应减伤窗口（覆盖 `Uncanny Dodge` 与 `Deflect Missiles` / 2024 `Deflect Attacks`）、`PassiveAura` 友军空间光环聚合（覆盖 `Aura of Protection` / `Aura of Courage`）、`--amount N` 可变资源池与 `bonus_die` 辅助骰池（`Lay on Hands` / `Bardic Inspiration`）、`--metamagic quickened|subtle|empowered` 超魔修饰符。
  - 双版机械化 `Flurry of Blows`、`Stunning Strike`、`Divine Smite` / `Paladin's Smite`（`--slot N` 升环与不死/邪魔追加 `+1d8`、2024 附赠与单槽限制）、2024 `Cunning Strike` / `Brutal Strike` / `Tactical Shift` / `Indomitable`，并将 2014 `--use-inspiration` 与 2024 `--use-heroic-inspiration` 统一接入掷骰管线。
- **Phase L2.2：SRD/FULL 怪物生态结构化与退役旧 2014 YAML（PR #595）**：
  - 扩充 `combat-sim content import-srd-pack` 确定性提取怪物施法（2014 法术位表 vs 2024 At Will / N/Day）、可充能吐息/武器（`Recharge 5-6` / `Recharge 6` 回合开始自动回充并接入 `Search` AI）以及 `Pack Tactics`、`Magic Resistance`、`Regeneration`、`Undead Fortitude`、`Avoidance`、`Legendary Actions / Resistances` 与 2024 命中直附条件。
  - 将 `2014/srd/srd-monsters.yaml` 全部 `hover`/`burrow` 空间字段并入 `srd-5.1-monsters.pack.json` 后正式退役 939 KB 历史冗余文件 `LetsPlay/Rules/combat/2014/srd/srd-monsters.yaml`（`spatial_flight.rs` 全过）。
- **Phase L2.3–L2.4：Top 15 高频专长机械化与残血感知遭遇调平（PR #596）**：
  - 在 `feats` 数据契约与 `char features sync` 机械化 Top 15 高频专长（含 2024 起源专长 `alert`、`tough`、`lucky`、`musician`、`savage-attacker`、`tavern-brawler` 及核心战斗/施法专长 `war-caster`、`great-weapon-master`、`sharpshooter`、`sentinel`、`polearm-master`、`resilient`、`mobile`/`speedy`、`heavy-armor-master`、`spell-sniper`），严格区分 2014 vs 2024 差异。
  - 新增只读子命令 `combat-sim balance --foe <id[:N],...> [--from-party-state] [--runs 200] [--target-tier ...] [--json]`：读取 `party-state.yaml` 真实残血与剩余资源，结合 2014/2024 静态难度预算与默认 `Search` AI 蒙特卡洛模拟，输出胜率、预期血量消耗、倒地概率、团灭预警（TPK Alert）与怪物数量微调建议。

### 变更

- 同步更新 `LetsPlay/docs/{combat,combat-actions,character-data}.md`、`LetsPlay/Rules/combat/README.md` 与 `docs/PROJECT-CHARTER.md` Decision Log；`LetsPlay/AGENTS.md` 保持 150 行上限，工作区零新增第三方依赖，`tools/combat-sim/src` 维持只读（`0` 可写文件）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.25.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1，主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变。
- 四 crate 版本同步从 `1.24.0` 升至 `1.25.0`。

### 已知限制

- 兼职的 schema-12 D 协议派生、Windows / macOS 受保护成长提交、SQLite Phase F3、`#264` 与 `#343` 保持既有冻结边界。

## v1.24.0 — 2026-12-19

### 新功能

- **Phase L1.1：文本战棋小地图与真实战争迷雾（PR #591）**：
  - 新增只读子命令 `combat-sim --state <NAME> [--player] map [--radius <N>] [--center <角色|X,Y>] [--json]`，零新依赖渲染 ASCII/Unicode 战术网格（墙体 `#`、半/四分之三掩体 `+`/`*`、物件 `O`、困难地形/持续区域 `~` 与短号 `Z1..Zn`、多格体型包围盒与空中高度 `@N ft`）及 ToTM 三带分布视图。
  - `--player` 视图复用 `engine::senses::can_see` 对全部存活 PC 计算可见性并集：处于 `Blocked` / `HeavilyObscured` / `Invisible` / `Hidden` 且不在特殊感官定位范围内的敌方不绘制，已见但未识别敌方仅显示匿名代号与外貌描述，不泄露真名与精确 HP。
- **Phase L1.2：`step-ai`、`batch` 与 `turn-brief` 实战提速三件套（PR #592）**：
  - 新增 `combat-sim step-ai [<生物>...] [--until-pc] [--ai search|utility|legacy]`：严格 fail-closed 仅控制敌方与 `controller: dm` 同伴（显式指定 PC 立即报错拒绝且零状态改动），遇任何合法玩家反应窗口或即将轮到 PC 时立即暂停并保留 `pending_reactions`，同步更新 `state`、`party-state.yaml` 与 `rolls.log`。
  - 新增 `combat-sim batch "<cmd1>; <cmd2>; ..."` 按序执行单回合子命令串，遇校验错误或玩家反应窗口即停在断点并报告已执行前缀。
  - 新增 `combat-sim turn-brief [<生物>] [--json]` 输出 3–5 行紧致回合简报（剩余动作/附赠/反应/移动力、Extra Attack 余量、正在维持的专注告警、已激活光环与 2024 武器精通/激励提示）。
- **Phase L1.3：标准战斗动作一等 CLI 闭环（PR #593）**：
  - 统一接入扣费前 fail-closed 动作经济的一等命令：`dodge`、`disengage`、`dash`、`hide [--stealth]`、`help <helper> <target> [--kind attack|check] [--skill <id>]`、`search [--skill perception|investigation]`、`study <who> <target>`、`stand`、`prone`、`stabilize`、`potion [<target>] [--item ...]`。
  - 数据驱动严格区分 2014 vs 2024 规则差异（2024 `hide` 需隐蔽条件且 DC 15 获隐形态、2024 `help` 检定校验技能熟练、2024 新增 `study` 识破动作、2024 `potion` 附赠动作 vs 2014 主动作、2024/2014 `stand` 半速起身与 `prone` 爬行扣减）。

### 变更

- **Phase L0：仓库历史梳理与 Phase L 立项（PR #590）**：归档 `v1.22.0`–`v1.23.0` 执行计划至 `docs/archive/V1.22-V1.23-EXECUTION-PLAN.md`，移除重复 `tools/combat-sim/.gitignore` 与 10 份零入链历史过程微记录，修正 `LetsPlay/Rules/combat/README.md` 过时路径。
- 同步更新 `LetsPlay/docs/{combat,combat-actions}.md` 与 `docs/PROJECT-CHARTER.md` Decision Log；`LetsPlay/AGENTS.md` 保持 150 行上限，工作区零新增第三方依赖，`tools/combat-sim/src` 维持只读（`0` 可写文件）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.24.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1，主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变。
- 四 crate 版本同步从 `1.23.0` 升至 `1.24.0`。

### 已知限制

- 兼职的 schema-12 D 协议派生、Windows / macOS 受保护成长提交、SQLite Phase F3、`#264` 与 `#343` 保持既有冻结边界。

## v1.23.0 — 2026-12-19

### 新功能

- **Phase K1：战术 AI 不对称对局升级与真实 2014 结构化法术基准（PR #587）**：
  - 新增扣费前 fail-closed `engine::dash_at`（`tools/combat-sim/src/engine/actions.rs`）并升级 `Utility` / `Search` 战术规划器（`tools/combat-sim/src/ai/tactics/{planner,execute,ai_impl}.rs`）：支持移动 + 多重攻击组合规划与目标可达性校验、克隆预演校验与按最大近战 `reach` 门控（排除 `cannot_target_others`）的近战 Dash 追击、`toward_positions` 围绕掩体侧切、网格边界安全风筝（`away_position`）、`SelfTarget` 附赠防御动作 OA 安全保护以及空中飞行高度保留，附 7 项单元测试（`tools/combat-sim/tests/ai_tactics.rs`）。
  - 在 `tools/combat-sim/tests/ai_tactics_bench.rs` 保留原 `phase_d1_tactical_benchmark` 6 场景评分口径不变，新增基于真实 2014 内容层（`spell-slot-1`/`spell-slot-2` 与 `Spellcasting`）的 5 场景结构化法术战术基准 `phase_k1_structured_spell_benchmark`（`misty_step_escape`、`silence_avoidance`、`globe_barrier_bypass`、`temp_hp_non_stacking`、`sustained_reactivation`）及含逐场景规则行为断言的确定性 CI 冒烟测试 `all_five_structured_spell_scenarios_run_cleanly_and_deterministically`（结构化法术 YAML 保持 2014: 145 / 2024: 150 封板不变）。
- **Phase K2.2：双版真实 `combat-sim` CLI 法术与反应联动端到端回归（PR #587）**：
  - 在 `tools/talkdnd/tests/walkthrough_v2_e2e.rs` 新增 `walkthrough_v2_cli_spell_reaction_linkage_2014` 与 `walkthrough_v2_cli_spell_reaction_linkage_2024`，通过真实 `combat-sim` 子进程跨 `--state` 续档验证 `darkness` → `daylight` 驱散、`flaming-sphere` 当回合 `zone move` 失败关闭与次回合撞击、`bestow-curse --option 4` → `remove-curse` 关联 `bestow-curse-rider` 清理及 `counterspell` 反应挂起/确认与 2014/2024 法术位返还差异。

### 变更

- **Phase K2.3：CLI 与库级默认战斗 AI 统一切换为有界 `Search`（PR #588）**：
  - 经项目所有者批准，将库级默认（`AiStrategy::default` / `Ai::prepare`）与 CLI 默认（`AiStrategyArg::default` / `combat-sim simulate --ai`）统一切换为 `AiStrategy::Search`（`search`，保留 `--ai utility|legacy` 与 `Ai::prepare_with` 显式选择，并内置 `Search → Utility → LegacyHeuristic` 自动回退链），同时更新 `LetsPlay/docs/combat.md`、`tools/combat-sim/docs/AI-TACTICS.md` 与 `docs/PROJECT-CHARTER.md`。
  - 在 `--release` 双基准与 10 线程 `--runs 2000` 实测（`0 err / 0 to / 0 fb`）中，`phase_d1_tactical_benchmark` 达 `search_vs_legacy 62/96 (64.6%)`、`search_vs_search 61/96 (63.5%)`（均优于 `legacy_vs_legacy 60/96 / 62.5%`）；`phase_k1_structured_spell_benchmark` 达 `search_vs_search 40/80 (50.0%)`、`search_vs_legacy 39/80 (48.8%)`（均优于 `legacy_vs_legacy 37/80 / 46.2%`）；`simulate --encounter ai-fight --party ai-striker,ai-ranger --runs 2000` 默认 `search` 耗时 `0.093s (21,542 runs/s)`、`--ai utility` `0.025s (79,879 runs/s)`、`--ai legacy` `0.014s (146,458 runs/s)`。
- **Phase K2.1：三大近 2,000 行生产文件预防性拆分（PR #587）**：
  - 零 `pub` API 变更、零生产 `.unwrap()` 拆分 `tools/talkdnd/src/settings.rs`（2,014 → `123` + 6 个子模块 `221–619` 行）、`tools/combat-sim/src/space/movement.rs`（1,976 → `698` + `stepping.rs` `695` + `planning.rs` `592`）与 `tools/talkdnd/src/advancement_recovery.rs`（1,949 → `565` + 4 个子模块 `177–601` 行）；全工作区最大生产 `.rs` 文件降至 `tools/combat-sim/src/content/loader.rs`（1,752 行）。
- **Phase K0：`v1.22.0` 文档校准与仓库分支卫生收尾（PR #587）**：
  - 校准 `CHANGELOG.md` `v1.22.0` 与 `2026-12-18-v1-22-0-53eu-acceptance.md` 测试数（`2,048` → `2,050`）并补记 PR `#586` 审后修复；删除本地遗留空目录 `temp/` 与 8 个已合入远端分支（`#542`–`#549`）。
- 工作区零新增第三方依赖，`LetsPlay/AGENTS.md` 保持 150 行上限，`tools/combat-sim/src` 维持只读（`0` 可写文件）。

### 修复

- **战术规划器有害持续区域相对增量规避、`opening` 重放与友方 `Buff` 估值（PR #588）**：
  - 在 `tools/combat-sim/src/ai/tactics/planner.rs` 新增相对当前格的 `zone_threat_delta`（`engine::zone_threat_at`，无持续区域时零开销跳过）并按 `zone_threat_at` 稳定排序 approach 候选，使 `Search`/`Utility` 在避开有害持续区域时保持等威胁格确定性并让 `silence_avoidance` 在 `search_vs_search` 与 `utility_vs_utility` 均达到 `16/16`；
  - 在 `execute.rs` 为 `profile.opening` 补上 `!opening_used` 门控，在 `planner.rs` 将友方 `AiRole::Buff` 的 `outcome.control` 纳入 `ally_risk_reduction` 并过滤零机械收益的非防御动作，确保 `opening` 能力只施放一次而不被无收益刷新（`tests/ai.rs` 15/15、`tests/zones_ai.rs` 2/2 全部通过）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.23.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1，主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变（单职业 1、兼职 2）。
- 四 crate 版本同步从 `1.22.0` 升至 `1.23.0`；全工作区测试 **2,061 passed / 0 failed / 11 ignored**（129 suites），隔离 53-EU 复跑 `total=53, fails=0, not_run=0, S=95.4738`（见 `docs/decisions/2026-12-19-v1-23-0-53eu-acceptance.md`）。

### 已知限制

- 默认战斗 AI 已切换为 `search`（`Search → Utility → Legacy` 自动回退）；如需更高吞吐的大批量 `--runs 2000` 推演可显式指定 `--ai utility` 或 `--ai legacy`。
- 区域近似：`fire-storm` 的十个 10 尺立方按 30 尺立方结算；`meteor-swarm` 每次施放只建一个 40 尺球；`wall-of-thorns` 环墙按 10 尺高（直墙高度）近似；`wall-of-ice` 的结构 HP 与破口后的寒冷气流由 DM 裁定。
- 兼职的 schema-12 D 协议派生、Windows / macOS 受保护成长提交、SQLite Phase F3、`#264` 与 `#343` 保持既有冻结边界。

## v1.22.0 — 2026-12-18

### 新功能

- **Wave B14：双版防护、机动、放逐与法术屏障法术 5 个（两版，PR #585）**：
  - `feather-fall` 新增 `ConditionDef.negate_fall_damage`（现归入 `ConditionMovement`），抵消坠落伤害并在着陆时自动解除。
  - `spider-climb` 新增 `ConditionDef.climb_speed_equals_walk`（现归入 `ConditionMovement`），赋予等同步行速度的攀爬速度。
  - `warding-bond` 新增 `ConditionDef.{share_damage_with_source, max_source_distance_ft, unique_per_source}`（现归入 `ConditionDefense`），提供 +1 AC、+1 全豁免、全伤害抗性及 3D 60 尺内与施法者分担伤害。
  - `banishment` 新增 `ConditionDef.untargetable`（现归入 `ConditionTargeting`），放逐期间目标不可被指定且自动排除出范围效果。
  - `globe-of-invulnerability` 新增 `ZoneSpec.{blocks_spells_up_to_level, blocks_spells_scale_with_slot}`，10 尺屏障内自动阻断 5 环及以下法术效果（支持升环提高屏蔽上限）。
- **Wave B15：双版武器附魔、诅咒与控场法术 5 个（两版）**：
  - `shillelagh` 新增 `ConditionDef.weapon_enchant`，按版别切换施法属性近战攻击与伤害骰成长（2014 固定 `1d8` 钝击 vs 2024 `1d8/1d10/1d12/2d6` 钝击或力场）。
  - `heat-metal` 接入双版火焰伤害、`--sustain` 持续触发与 `heat-metal-disadv` 攻击/检定劣势。
  - `bestow-curse` 新增 `Ability.no_concentration_at_slot`，支持 5 环及以上自动取消专注并按环阶覆盖持续时间。
  - `confusion` 新增 `UpcastSpec.extra_radius_ft_per_level` 与 `ConditionFlag::NoBonusActions`，支持升环扩大半径与混乱状态限制。
  - `resilient-sphere` 新增 `ConditionDef.cannot_target_others`（现归入 `ConditionTargeting`），实现球内外的双向隔绝。
- **Phase J2.1：高频纯战斗法术最终精选波次与波次结项（双版 7 个 + 2024 独有 4 个，PR #586）**：
  - 新增 `ZoneTag::BrightLight`（自动驱散重叠且 `<= 3` 环施放的 `ZoneTag::MagicalDarkness`）、通用伴生状态清理 `cleanup_linked_companion_conditions`（`remove-curse` / `Dispel Magic` 清除目标法术条件时同步清理其他生物身上的关联伴生状态，如 `bestow-curse-rider`）、持续区域 `extra_radius_ft_per_level` 升环半径扩展与 `Effect::Choice` 分支主骰缩放。
  - 双版落地 `fog-cloud`、`flaming-sphere`、`hideous-laughter`、`blink`、`remove-curse`、`daylight`、`true-strike`，2024 SRD 5.2.1 独有落地 `chromatic-orb`、`dissonant-whispers`、`sorcerous-burst`、`starry-wisp`，配套 5 个辅助条件（`hideous-laughter`、`blinking-2014`、`blinking-2024`、`true-strike-2014`、`starry-wisp-lit`），零新增 `ConditionDef` 顶层字段。
  - **结构化法术批量波次正式结项**：手写法术总数定格为 **2014 共 145 个、2024 共 150 个**；其余叙事、召唤、变形与大型幻术法术长期保留在 `spell_catalog` + M3 DM 裁定边界内。
- **Phase J2.2：战术 AI 适配 Wave B5–B15 新原语与基准评估（PR #586）**：
  - 在 `tools/combat-sim/src/ai/` 中接入 `Effect::TempHp`、`Effect::Teleport`（含 `require_sight` / `Cover::Total` 视线校验与 `BlocksMovement` 阻挡区域排除）、`untargetable`、`cannot_target_others`、`blocks_verbal_spells`、`blocks_spells_up_to_level` 与 `--sustain` 持续动作评估，并优化掩护站位、远程拉扯与 `closing_gap` 门控。
  - 重跑 `phase_d1_tactical_benchmark`（6 场景 × 16 种子 = 96 场/对局，0 错误/超时/回退，`search_vs_legacy` 升至 57/96 / 59.4%，`legacy_vs_utility` 保持 72/96 / 75.0%，决策报告见 `docs/decisions/2026-12-18-phase-j2-tactical-ai-benchmark.md`）；默认 AI 仍保持 `LegacyHeuristic`。
- **Phase J2.3：双版 AI DM 实战走查（Walkthrough v2）与扩展端到端回归（PR #586）**：
  - 在隔离 Play Root 走查 `5e-srd` (2014) 与 `5.5e-srd` (2024) 完整 DM/玩家流程（兼职、混合生命骰、可选规则 `combat/options.yaml`、沙盒/时钟/补给/时间/旅行、`save.db`、checkpoint、integrity、`combat-sim` 战术 AI 与 Boss `aboleth`），并新增永久集成测试 `tools/talkdnd/tests/walkthrough_v2_e2e.rs`（`acceptance_53eu` 原口径不变）。

### 变更

- **数据清理与 `content check` 告警收敛（PR #586）**：退役历史遗留 `LetsPlay/Rules/combat/2014/srd/srd-spells.yaml`（其 220 条法术均已由随包 `srd-5.1-spells.pack.json` 覆盖），并清理 `LetsPlay/Rules/combat/2024/monsters/*.yaml` 注释中的非 SRD 术语；手写法术计数定格为 **2014 共 145 个、2024 共 150 个**，双版 `combat-sim content check` 均为 `0 error(s)`（2014 从 195 降至 **4 warning**，2024 从 12 降至 **6 warning**）。
- **游玩文档同步与工程门禁（PR #586）**：同步 `LetsPlay/docs/{combat-senses,combat,spellcasting}.md` 以匹配 Wave B6–B15 及 Phase J2.1 行为；新增全工作区生产路径零 `.unwrap()` 集成守卫测试（`tools/talkdnd-dev/tests/no_prod_unwrap.rs`）与 `talkdnd-dev check-letsplay` 的缺失 `docs/*.md` 链接校验。
- **测试套件整合提速（PR #586）**：将 20 个 `structured_spells_b*.rs` 独立集成测试二进制合并为单个 `tools/combat-sim/tests/structured_spells/`（共享 `OnceLock<ContentRegistry>` 缓存），并将 `spell_data.rs`（5,274 行）拆分为 `spell_data/{main,expected_2014,expected_2024}.rs`，消除重复编译链接与内容重复加载。
- **预防性模块拆分与 `ConditionDef` 正交收敛（Phase J2.4，PR #586）**：将 4 个超过 2,000 行的生产文件拆分为清晰子模块（`advancement-lock/src/{lib,registry,tests}.rs`、`talkdnd/src/migrate{,/meta,/tests}.rs`、`talkdnd/src/progress{,/level_up,/tests}.rs`、`combat-sim/src/state{,/combatant,/encounter,/placement}.rs`，零 `pub` API 回归，全仓最大生产 `.rs` 文件降至 `tools/talkdnd/src/settings.rs` 2,014 行）；在 `tools/combat-sim/src/content/schema/scene.rs` 将 `ConditionDef` 顶层专用字段收敛为 `ConditionMovement`、`ConditionDefense`、`ConditionTargeting` 三个正交子结构（保留 `weapon_enchant`），通过 `ConditionDefWire` + `deny_unknown_fields` 保持既有平铺 YAML 与新分组 YAML 100% 兼容并拒绝同块混写与未知字段。
- 工作区零新增第三方依赖，`LetsPlay/AGENTS.md` 保持 150 行上限，全工作区生产 `.rs` 源文件均保持 ≤ 2,500 行且生产路径零 `.unwrap()`。

### 修复

- **封闭状态零副作用前置校验（Phase J0.1，PR #586）**：将 `cannot_target_others` 校验（`ensure_can_target_other`）前移至武器攻击、擒抱/推撞/徒手/副手/顺劈与施法扣费及反制反应之前，保证被隔绝生物试图指定外部目标失败时不消耗动作、附赠动作、攻击次数、法术位或触发敌方反应。
- **武器附魔精准匹配与魔法加值保留（Phase J0.2，PR #586）**：`weapon_enchant` 改用 ASCII 词边界匹配（`club` 不再误匹配 `greatclub`），统一使用 `creature.proficiency_bonus()`，并在附魔命中与伤害计算中保留武器既有正魔法加值。
- **守护之链共享伤害管线与 3D 距离（Phase J0.3，PR #586）**：`apply_shared_bond_damage` 改走标准伤害管线（`allow_bond_share: false` 防止递归，保存/恢复 `nonlethal_active`），确保 `death-ward`、巨额伤害、死亡清理与 `EndsOn::DamageTaken` 完整触发；`max_source_distance_ft` 改用 3D `spatial_body_distance`（含 2D 回退）。
- **静态内容校验补全（Phase J0.4，PR #586）**：`combat-sim content check` 补齐 `no_concentration_at_slot`、`blocks_spells_up_to_level`、`fly_speed_ft`、`max_source_distance_ft`、`weapon_enchant` 与 `upcast.extra_radius_ft_per_level` 校验规则及负例测试。
- **生产路径 `.unwrap()` 清零（Phase J0.5，PR #586）**：移除 `tools/talkdnd/src/progress.rs` 剩余 9 处生产路径 `.unwrap()`。
- **审后修复：`remove-curse`/`Dispel Magic` 伴生状态清理与 AI 瞬移视线/阻挡校验（PR #586）**：`remove_condition_from` 与 `engine/dispel.rs` 接入 `cleanup_linked_companion_conditions`，解除主法术条件时同步清理其他生物身上的关联伴生状态；`choose_teleport_destination` 补齐 `require_sight`（`Cover::Total`）、高架障碍物与 `BlocksMovement` 区域排除校验。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.22.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1，主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变（单职业 1、兼职 2）。
- 四 crate 版本同步从 `1.21.0` 升至 `1.22.0`；全工作区测试 `2,050 passed / 0 failed / 10 ignored`（129 suites），53-EU 复跑 `total=53, fails=0, not_run=0, S=95.4738`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- 区域近似：`fire-storm` 的十个 10 尺立方按 30 尺立方结算；`meteor-swarm` 每次施放只建一个 40 尺球；`wall-of-thorns` 环墙按 10 尺高（直墙高度）近似；`wall-of-ice` 的结构 HP 与破口后的寒冷气流由 DM 裁定。
- 兼职的 schema-12 D 协议派生保持冻结；Windows / macOS 的受保护成长提交与 SQLite Phase F3 保持既有冻结边界。

## v1.21.0 — 2026-12-18

### 新功能

- **Wave B12：双版恢复、空间区域与飞行/传送法术 5 个（两版，PR #581）**：
  - `lesser-restoration` 严格区分 2014（动作 / 5 选项含疾病）与 2024（附赠动作 / 4 选项），自动解除目盲/耳聋/麻痹/中毒状态。
  - `darkness` 新增 `ZoneTag::MagicalDarkness`，在 `engine/senses.rs` 中将魔法黑暗处理为对普通视觉与普通黑暗视觉均重度遮蔽，仅范围内的盲视与真实视觉可看穿。
  - `silence` 新增 `ZoneTag::Silenced` 与 `ConditionDef.blocks_verbal_spells`，在扣费前失败关闭阻断需言语成分的施法，并附带 `silenced` 光环条件（蕴含耳聋与雷鸣免疫）。
  - `fly` 新增 `ConditionDef.{fly_speed_ft, hover}`，授予 60 尺飞行速度（2014 无悬浮 vs 2024 悬浮）与升环每环 `+1` 目标，并在飞行状态结束时自动触发空中坠落判定。
  - `dimension-door` 扩展 `TeleportEffect.{require_sight, mishap_damage}`，支持 500 尺无视线要求传送及目标格被占时的 `4d6` 力场反噬伤害。
- **Wave B13：双版机动、稳固与战斗增益法术 5 个（两版，PR #582）**：
  - `expeditious-retreat` 复用 `Effect::Action(BasicAction::Dash)` 与 `sustained_action`，支持附赠动作持续疾走。
  - `jump` 严格区分 2014（动作 / 3 倍跳跃距离）与 2024（附赠动作 / 30 尺跳跃与升环每环 `+1` 目标）。
  - `spare-the-dying` 新增 `Effect::Stabilize`（支持 `exclude_creature_types`）与 `CantripScaling.range_by_character_level`，区分 2014（触及且排除不死/构装体）与 2024（15 尺射程并按角色等级扩展至 30/60/120 尺）。
  - `enlarge-reduce` 新增 `ConditionDef.size_delta` 与 `Modifier.min_total`，支持双选项与体质豁免、体型 ±1 级、力量检定与豁免优劣势及武器伤害 `±1d4`（下限 1）。
  - `mirror-image` 新增 `ConditionDef.mirror_duplicates`（`PreRollD20` 与 `OnHitD6`）与 `ActiveCondition.charges`，严格区分 2014（d20 6/8/11 转火且镜像 AC `10+DEX`）与 2024（命中后 d6 3+ 消耗镜像），并尊重盲视/真实视觉/目盲免疫。

### 变更

- **模块体积治理（PR #583）**：零行为改动拆分 `tools/combat-sim/src/engine/abilities.rs`（2,284 行 → `abilities.rs` + `casting.rs` + `targeting.rs` + `resolution.rs` + `entrypoints.rs`，单文件最大 755 行）与 `tools/talkdnd/src/knowledge.rs`（2,253 行 → `knowledge.rs` + `index.rs` + `sources.rs` + `context.rs` + `helpers.rs`，单文件最大 854 行），全工作区 `.rs` 源文件均保持 ≤ 2,500 行（当前最大 `tools/talkdnd/src/progress.rs` 2,252 行）。
- 手写法术计数提升至 **2014 共 128 个、2024 共 129 个**；双版 `combat-sim content check` 均为 `0 error(s)`（2014 195 warning，较 v1.20.0 下降 10 条；2024 12 warning）；新增设计记录 `docs/decisions/2026-12-17-wave-b12-restoration-spatial-spells-design.md` 与 `docs/decisions/2026-12-17-wave-b13-mobility-buff-spells-design.md`；工作区零新增第三方依赖，`LetsPlay/AGENTS.md` 保持 150 行上限。

### 修复

- 无（本版为 Wave B12 / B13 双版结构化法术与模块体积治理发布）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.21.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1，主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变（单职业 1、兼职 2）。
- 四 crate 版本同步从 `1.20.0` 升至 `1.21.0`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- 区域近似：`fire-storm` 的十个 10 尺立方按 30 尺立方结算；`meteor-swarm` 每次施放只建一个 40 尺球；`wall-of-thorns` 环墙按 10 尺高（直墙高度）近似；`wall-of-ice` 的结构 HP 与破口后的寒冷气流由 DM 裁定。
- 兼职的 schema-12 D 协议派生保持冻结；Windows / macOS 的受保护成长提交保持既有冻结边界。

## v1.20.0 — 2026-12-17

### 新功能

- **Wave B10：双版战斗强化与反伤法术 5 个（两版，PR #577）**：
  - `fire-shield` 接入 `ConditionDef.triggers` 的 `TriggerWhen::OnHitTaken` 反伤触发，区分暖盾（火焰反伤 + 寒冷抗性）与冷盾（寒冷反伤 + 火焰抗性），5 尺内近战命中自动造成 `2d8` 反伤。
  - `freedom-of-movement` 新增 `ConditionDef.ignore_difficult_terrain`（贯通空间与传统移动路径），免疫束缚与麻痹，并严格区分 2014 单目标与 2024 升环每环 `+1` 目标。
  - `magic-weapon` 新增 `Predicate::CastLevelAtLeast` 按施法环阶分档提供 `+1/+2/+3` 攻击与伤害加值，严格区分 2014（专注 + 4/6 环档）与 2024（非专注 + 3/6 环档）。
  - `ray-of-enfeeblement` 新增 `ModifierEffect::Half` 并将 `attack_ability` 传入伤害修正路径，区分 2014（远程法术攻击命中使力量武器伤害减半）与 2024（体质豁免成功下次攻击劣势、失败伤害 `-1d8` 且力量 D20 检定劣势）。
  - `haste` 新增 `ConditionDef.speed_doubled`（移动速度翻倍）与 `ConditionDef.on_remove_condition`（法术结束/破专注/驱散时自动施加 1 回合 `haste-lethargic` 嗜睡失能），并提供 `+2` AC 与敏捷豁免优势。
- **Wave B11：双版机动、防护与战术辅助法术 5 个（两版，PR #578）**：
  - `misty-step` 新增 `Effect::Teleport` 与暂态目标坐标解析，支持 30 尺附赠动作无借机攻击瞬移。
  - `protection-from-evil-and-good` 新增 `Predicate::AttackerCreatureType` 与 `ConditionDef.immune_conditions_from_types`，对异怪/天界/元素/精类/邪魔/不死生物施加攻击劣势并免疫其施加的魅惑/恐慌/附身状态。
  - `hunters-mark` 修复 `ApplyCondition` `to: self, link: true` 目标绑定并新增 `ModifierFilter.skill` 与检定 `Bonus`/`Penalty` 收集，区分 2014 武器伤害与 2024 力场伤害、升环持续时间档位与 `--sustain` 转移标记。
  - `enhance-ability` 接入顶层 `Choice` 与属性检定优势，严格区分 2014 六选项（含熊之坚韧 `2d6` 临时生命）与 2024 五选项。
  - `pass-without-trace` 新增 `ZoneSpec.ally_only` 友方光环，提供 30 尺范围内隐匿检定 `+10` 加值。

### 变更

- **模块体积治理（PR #579）**：零行为改动拆分 `tools/combat-sim/src/content/check.rs`（2,357 行 → `check.rs` + `registry.rs` + `rules.rs` + `scenes.rs` + `walker.rs` + `spells.rs`，单文件最大 946 行）与 `tools/talkdnd/src/advancement_commit.rs`（2,322 行 → `advancement_commit.rs` + `backup.rs` + `candidate.rs` + `fs_ops.rs` + `publish.rs`，单文件最大 710 行），全工作区 `.rs` 源文件均保持 ≤ 2,500 行（当前最大 `engine/abilities.rs` 2,259 行）。
- 手写法术计数提升至 **2014 共 118 个、2024 共 119 个**；双版 `combat-sim content check` 均为 `0 error(s)`（2014 205 warning，较 v1.19.0 下降 9 条；2024 12 warning）；新增设计记录 `docs/decisions/2026-12-17-wave-b10-combat-enhancements-design.md` 与 `docs/decisions/2026-12-17-wave-b11-tactical-utility-design.md`；工作区零新增第三方依赖，`LetsPlay/AGENTS.md` 保持 150 行上限。

### 修复

- **自施放绑定目标（`to: self, link: true`）修复（PR #578）**：修正 `ApplyCondition` 对施法者自身施加 `link: true` 状态时未绑定目标猎物的问题，确保 `hunters-mark` 在目标死亡或状态联动时正确解析绑定对象。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.20.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1，主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变（单职业 1、兼职 2）。
- 四 crate 版本同步从 `1.19.0` 升至 `1.20.0`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- 区域近似：`fire-storm` 的十个 10 尺立方按 30 尺立方结算；`meteor-swarm` 每次施放只建一个 40 尺球；`wall-of-thorns` 环墙按 10 尺高（直墙高度）近似；`wall-of-ice` 的结构 HP 与破口后的寒冷气流由 DM 裁定。
- 兼职的 schema-12 D 协议派生保持冻结；Windows / macOS 的受保护成长提交保持既有冻结边界。

## v1.19.0 — 2026-12-17

### 新功能

- **Wave B8：双版战斗增减益与控制法术 5 个（两版，PR #573）**：
  - `blur` 新增 `Predicate::AttackerHasBlindsightOrTruesight`（复用 `engine::senses` 距离与感官解析）与辅助条件 `blurred`，对缺乏范围内盲视/真实视觉的攻击者施加攻击劣势。
  - `invisibility` 双版结构化落地（2014 `ends_on: [own_attack, own_spell]` vs 2024 `[own_attack, own_spell, deals_damage]`），并接入升环每环 `+1` 目标。
  - `longstrider` 新增辅助条件 `longstrider`（移动速度 `+10` 尺，非专注，1 小时），支持升环每环 `+1` 目标。
  - `blindness-deafness` 双版接入顶层 `Choice`（目盲 / 耳聋）与 `save_ends`（回合结束体质豁免），严格区分 2014（30 尺）与 2024（120 尺）射程并支持升环每环 `+1` 目标。
  - `heroism` 新增 `ConditionDef.immune_conditions`（免疫恐慌并抑制对应修正/触发）与 `EffectSource.condition_source`（在回合开始条件触发中透传施法者 `{spell_mod}` 赋予临时生命），支持升环每环 `+1` 目标。
- **Wave B9：双版控场与防护法术 5 个（两版，PR #575）**：
  - `entangle` 新增 `ZoneSpec.exclude_caster`（2014 包含施法者 vs 2024 排除施法者），接入困难地形、力量豁免束缚与动作脱困检定。
  - `grease` 双版落地非专注困难地形区域，支持出现/进入/回合结束敏捷豁免倒地。
  - `barkskin` 新增 `ModifierEffect::Minimum`（`ModifierApplies::Ac` 护甲等级下限及 `content/check` 校验）与 `barkskin-16` / `barkskin-17` 辅助条件，严格区分 2014（动作 + 专注 + AC 下限 16）与 2024（附赠动作 + 非专注 + AC 下限 17）。
  - `beacon-of-hope` 新增 `ModifierApplies::DeathSave`（接入 `engine/flight.rs::death_save_at`）与 `ModifierEffect::Maximize`（`DiceExpr::roll_max` 贯通法术与直接治疗），提供感知豁免优势、死亡豁免优势与受治疗骰值最大化。
  - `death-ward` 新增 `ConditionDef.prevent_drop_to_zero`，将首次由 `> 0` HP 降至 0 HP 的致命伤害钳位为 `1` HP 并消耗状态，同时可抵消即死效果（`KillEffect`）并消耗状态。

### 变更

- **PR CI 去重提速（PR #572）**：将 `.github/workflows/ci.yml` 的 `on.push` 限定为 `branches: [main]`，消除 PR 推送触发的双重工作流运行（单次 PR 检查由 26 项收敛为 13 项）。
- **模块体积治理（PR #574）**：零行为改动拆分 `tools/talkdnd/src/chargen.rs`（2,396 行 → `chargen.rs` + `validate.rs` + `sheet.rs` + `tests.rs`，单文件最大 689 行）与 `tools/combat-sim/src/engine/zones.rs`（2,391 行 → `zones.rs` + `triggers.rs` + `geometry.rs`，单文件最大 1,044 行），全工作区 `.rs` 源文件均保持 ≤ 2,500 行。
- 手写法术计数提升至 **2014 共 109 个、2024 共 110 个**；双版 `combat-sim content check` 均为 `0 error(s)`（2014 214 warning，较 v1.18.0 下降 10 条；2024 12 warning）；新增设计记录 `docs/decisions/2026-12-17-wave-b8-combat-buffs-control-design.md` 与 `docs/decisions/2026-12-17-wave-b9-control-protection-design.md`；工作区零新增第三方依赖，`LetsPlay/AGENTS.md` 保持 150 行上限。

### 修复

- **自施放 `EndsOn::OwnSpell` 误清除修复（PR #573）**：将 `engine/abilities.rs` 中 `EndsOn::OwnSpell` 的触发顺序前移至非攻击法术效果结算之前，修复对自身施放 `invisibility` 或 `sanctuary` 时新施加状态被本次施法立即移除的问题。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.19.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1，主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变（单职业 1、兼职 2）。
- 四 crate 版本同步从 `1.18.0` 升至 `1.19.0`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- 区域近似：`fire-storm` 的十个 10 尺立方按 30 尺立方结算；`meteor-swarm` 每次施放只建一个 40 尺球；`wall-of-thorns` 环墙按 10 尺高（直墙高度）近似；`wall-of-ice` 的结构 HP 与破口后的寒冷气流由 DM 裁定。
- 兼职的 schema-12 D 协议派生保持冻结；Windows / macOS 的受保护成长提交保持既有冻结边界。

## v1.18.0 — 2026-12-16

### 新功能

- **Wave B6：多投射物/多射线/多光束法术与持续时间精确化（两版，PR #569）**：
  - `magic-missile` 接入 `split_repeated_damage` + `upcast.extra_targets_per_level: 1`（兼容契约魔法与法术点数），支持单目标承受全部 `3 + (slot - 1)` 发飞弹或多目标分配并保留护盾术反应。
  - `scorching-ray` 与 `eldritch-blast` 新增 `TargetSpec.split_repeated_attack` 与 `CantripScaling.attacks_by_character_level`（`{5: 2, 11: 3, 17: 4}`），逐束独立掷命中并在目标中途死亡时安全跳过剩余射线。
  - `acid-arrow` 新增 `AttackEffect.half_on_miss`、条件 `cast_level` → `slot_level` 透传与 `acid-arrow-burning`（目标下回合结束造成 `{slot_level}d4` 强酸伤害）及 3–9 环升环表。
  - `shocking-grasp` 新增 `DurationUntil::StartOfTargetNextTurn`（`start_of_target_next_turn`），精确在目标下回合开始解除 `no-opportunity-attacks`。
- **Wave B7：高频攻防增减益与临时生命法术 5 个（两版，PR #570）**：
  - `false-life` 新增 `Effect::TempHp`（非叠加 `max(current, rolled)`），接入升环 `dice_by_level` 与 `content/check`（2014 `1d4+4`、2024 `2d4+4`，2–9 环每环 +5）。
  - `ray-of-frost` 复用 `ModifierApplies::Speed`，新增 `ray-of-frost-slowed`（移动速度 `-10` 尺，持续至施法者下回合开始）。
  - `chill-touch` 在 `apply_heal_effect` 与 `damage::heal` 接入 `ModifierApplies::HealingReceived` 的 `Immunity`（`chill-touch-no-heal`；2014 至施法者下回合开始，2024 至施法者下回合结束），阻断治疗与 0 HP 复苏。
  - `bane` 新增 `ModifierEffect::Penalty` 并贯通攻击、豁免、伤害、治疗、AC、速度与 AI 评分，`baned` 接入攻击与豁免 `-1d4` 减值。
  - `divine-favor` 在攻击命中路径接入 `ConditionDef.triggers`（`on_hit`），新增 `divine-favor`（非魔法攻击命中附加 `1d4` 光耀伤害；2014 专注 vs 2024 非专注）。

### 变更

- **数据去重与模块治理（PR #569）**：移除两版 `spells.yaml` 中潜伏的 4 条重复高环法术定义（`chain-lightning`、`delayed-blast-fireball`、`sunbeam`、`eyebite`），从 `tools/combat-sim/src/content/check.rs` 拆分 `content/check/spells.rs` 保持全仓所有 `.rs` 源文件 ≤ 2,500 行（当前最大 2,396 行）；新增设计记录 `docs/decisions/2026-12-15-wave-b6-multi-projectile-spells-design.md` 与 `docs/decisions/2026-12-16-wave-b7-combat-buffs-debuffs-design.md`。
- 双版 `combat-sim content check` 均为 `0 error(s)`（2014 224 warning，2024 12 warning，较 v1.17.0 下降 5 条）；工作区零新增第三方依赖，`LetsPlay/AGENTS.md` 保持 150 行上限；`.gitignore` 新增忽略本地 `temp/` 临时目录。

### 修复

- 无（本版为 Wave B6 / B7 战斗法术自动化及数据去重发布）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.18.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1，主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变（单职业 1、兼职 2）。
- 四 crate 版本同步从 `1.17.0` 升至 `1.18.0`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- 区域近似：`fire-storm` 的十个 10 尺立方按 30 尺立方结算；`meteor-swarm` 每次施放只建一个 40 尺球；`wall-of-thorns` 环墙按 10 尺高（直墙高度）近似；`wall-of-ice` 的结构 HP 与破口后的寒冷气流由 DM 裁定。
- 兼职的 schema-12 D 协议派生保持冻结；Windows / macOS 的受保护成长提交保持既有冻结边界。

## v1.17.0 — 2026-12-13

### 新功能

- **Batch 3 B5b：6–9 环多目标、蓄能区域与持续重放法术 4 个（两版，PR #566）**：`chain-lightning`（6 环）、`delayed-blast-fireball`（7 环）、`sunbeam`（6 环）与 `eyebite`（6 环）在两版 `LetsPlay/Rules/combat/{2014,2024}/spells.yaml` 结构化落地，2014 的四个旧占位已从 `2014/srd/srd-spells.yaml` 移除；新增三项与版别无关的引擎原语（`TargetSpec.{unique_targets, secondary_range_ft}` + `UpcastSpec.extra_targets_per_level`、`ZoneTriggers.on_end` + `ZoneSpec.charge_dice_per_turn` + `ActiveZone.charge_stacks` 与 `engine/zones_end.rs`、`Ability.sustained_action` + `ConcentrationState.immune_targets` + `cast --sustain`）。
- **Wave B5c：`call-lightning`、`--sustain` 升环缩放与多目标间距校验（PR #566、PR #567）**：
  - 新增 `TargetSpec.max_target_spread_ft`（强制多目标两两间距上限，同时保留施法者射程与掩蔽校验），并在 `engine/abilities.rs` 的 `--sustain` 分支接入 `spell.upcast.dice_by_level` 按原施法环阶自动缩放骰值。
  - 两版手写层新增结构化 `call-lightning`（3 环德鲁伊、`sustained_action`、4–9 环 `4d10`–`9d10`、`manual` 逐字取自各自 SRD pack，2014 旧占位已移除）。
  - 为 `bless`、`bane`、`command`、`hold-person`、`hold-monster` 接入 `unique_targets: true` 与 `extra_targets_per_level: 1`（`hold-person` 补齐 `save_ends`；2014 `command`/`hold-person`/`hold-monster` 启用 `max_target_spread_ft: 30`，2024 依 SRD 5.2.1 不设 30 尺限制），并为 `vampiric-touch` 接入 `sustained_action`。

### 变更

- 手写法术计数：2014 **94 → 99**、2024 **95 → 100**；新增设计记录 `docs/decisions/2026-12-13-batch-3-b5b-spells-design.md`，并同步更新 `docs/SPELLCASTING.md` 与 `LetsPlay/docs/spellcasting.md`。
- **工程整理与模块治理（PR #566、PR #567）**：`.gitignore` 补充忽略 `.DS_Store` 并清理过期本地索引，归档已结项的 `POST-V1.12-EXECUTION-PLAN.md` 至 `docs/archive/`；将 `tools/combat-sim/src/state.rs` 拆分为 `state.rs` + `state/placement.rs`，全工作区已无超过 2,500 行的 `.rs` 源文件。
- 双版 `combat-sim content check` 均为 `0 error(s)`（2014 229 warning，2024 17 warning）；工作区零新增第三方依赖，`LetsPlay/AGENTS.md` 保持 150 行上限。

### 修复

- 无（本版为 Batch 3 B5b/B5c 高环与多目标/持续施法自动化及模块治理发布）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.17.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1（`charge_stacks`、`immune_targets` 等新增可选字段均为加法且向后兼容），主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变（单职业 1、兼职 2）。
- 四 crate 版本同步从 `1.16.0` 升至 `1.17.0`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- 区域近似：`fire-storm` 的十个 10 尺立方按 30 尺立方结算；`meteor-swarm` 每次施放只建一个 40 尺球；`wall-of-thorns` 环墙按 10 尺高（直墙高度）近似；`wall-of-ice` 的结构 HP 与破口后的寒冷气流由 DM 裁定。
- 兼职的 schema-12 D 协议派生保持冻结；Windows / macOS 的受保护成长提交保持既有冻结边界。

## v1.16.0 — 2026-12-13

### 新功能

- **Batch 3 B5a：6–9 环阈值与持续恢复法术 5 个（两版，#562 第 1 项，PR #563）**：`harm`（6 环）、`divine-word`（7 环）、`regenerate`（7 环）、`power-word-stun`（8 环）与 `power-word-kill`（9 环）在两版 `LetsPlay/Rules/combat/{2014,2024}/spells.yaml` 结构化落地，2014 的五个旧占位已从 `2014/srd/srd-spells.yaml` 移除；新增五项与版别无关的引擎原语（`Predicate::TargetHpAtMost`、`Effect::If`、`Effect::Kill`、`DamageEffect.{min_hp, reduce_max_hp}` 及长休清除的 `CombatantState.max_hp_reduction`、`ConditionDef.triggers` 在死亡豁免前运行 `start_of_turn`），两版差异（`harm` 2014 下限 1 HP vs 2024 归零、`power-word-stun` 2024 减速条件、`power-word-kill` 2024 `12d12` 心灵伤害）全部留在数据层。
- **2024 `Cleave` 武器精通自动化（#562 第 2 项，PR #564）**：`MasteryDef` 新增数据驱动字段 `extra_adjacent_attack`（含 `max_targets`、`no_ability_mod_damage`、`once_per_turn`），`combat-sim attack` 新增 `--adjacent <目标>` 显式指定第二个相邻敌人；命中后校验触及与距离 ≤ 5 尺、扣除每回合一次精通预算并掷不加正属性调整值的附加伤害；2014 规则集严格拒绝（未配置精通数据），旧战斗状态 JSON 完全向后兼容。

### 变更

- 手写法术计数：2014 **89 → 94**、2024 **90 → 95**（Batch 3 B5a 共 5 个）；新增设计记录 `docs/decisions/2026-12-11-batch-3-b5-spells-design.md`，并同步更新 `docs/SPELLCASTING.md` 与 `LetsPlay/docs/{spellcasting,combat-actions}.md`。
- 双版 `combat-sim content check` 均为 `0 error(s)`（2014 239 warning，2024 22 warning）；工作区零新增第三方依赖，`LetsPlay/AGENTS.md` 保持 150 行上限。

### 修复

- 无（本版为 Batch 3 B5a 高环法术与 2024 `Cleave` 武器精通功能发布）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.16.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1（新增 `max_hp_reduction` 等可选字段均为加法且向后兼容），主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变（单职业 1、兼职 2）。
- 四 crate 版本同步从 `1.15.0` 升至 `1.16.0`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- 剩余需要小扩展的 6–9 环法术仍为手动结算：`chain-lightning`（多骰升环）、`delayed-blast-fireball`（延迟引爆与累积伤害）、`sunbeam`（可重新指向的线形区域）、`eyebite`（每回合切换目标），见 Batch 3 设计记录。
- 区域近似：`fire-storm` 的十个 10 尺立方按 30 尺立方结算；`meteor-swarm` 每次施放只建一个 40 尺球；`wall-of-thorns` 环墙按 10 尺高（直墙高度）近似；`wall-of-ice` 的结构 HP 与破口后的寒冷气流由 DM 裁定。
- 兼职的 schema-12 D 协议派生保持冻结；Windows / macOS 的受保护成长提交保持既有冻结边界。

## v1.15.0 — 2026-12-10

### 新功能

- **职业战斗特性按等级授予并随升级同步（#556 第 1 项，PR #558）**：
  - 建卡、`talkdnd level-up` 与 `char <角色> set subclass` 现在按两版职业数据把 `actions:` / `features:` 引用写入角色卡战斗块：盗贼（偷袭 1 / 灵巧动作 2 / 直觉闪避 5）、战士（回气 1 / 动作如潮 2 / 额外攻击 5·11·20）、野蛮人（狂暴 1 / 鲁莽攻击 2 / 额外攻击 5）、武僧（疾风连击 / 耐心防御 / 疾风步 2 / 额外攻击 5）、圣武士（圣疗 1 / 至圣斩 2 / 额外攻击 5）、游侠（额外攻击 5）、吟游诗人（激励 1）、术士（超魔 2014 三级 / 2024 二级）、生命领域牧师（生命门徒 2014 一级 / 2024 三级）。数据错误（等级、`ref`、列表名、模板名）失败关闭。
  - 两版 `Rules/combat/<版本>/features.yaml` 新增被动特性 `extra-attack` / `two-extra-attacks` / `three-extra-attacks`（`extra_attacks: 1/2/3`）；引擎取被动特性的最大值，兼职获得的额外攻击不叠加（SRD 5.2.1 多重职业规则）。无引擎改动。
  - 新增 `talkdnd char <角色> features sync`：为旧存档一次性补齐职业特性引用；幂等、只增不删、不移动列表、不覆盖手写参数，只刷新程序自己写过的 `Nd6` 偷袭骰。
- **Batch 3 B4a：6–9 环结构化法术 8 个（两版，#556 第 2 项，PR #559）**：`circle-of-death`、`disintegrate`、`freezing-sphere`、`heal`、`finger-of-death`、`fire-storm`、`sunburst`、`meteor-swarm`。两版数值与职业表按各自随包 SRD 文本；2014 的八个生成占位已删除；未自动化的子句（解离灰烬、丧尸、不死/软泥劣势、点燃、其余落点、冻结水面等）写入 `notes`。
- **Batch 3 B4b：6–9 环持续区域/墙法术 4 个（两版，#556 第 3 项，PR #560）**：`blade-barrier`、`wall-of-ice`、`wall-of-thorns`、`incendiary-cloud`。复用既有区域内核，零引擎改动；两侧差异（`blade-barrier` 2014 斩击/回合开始 vs 2024 力场/回合结束；`incendiary-cloud` 2024 区域移入算进入）只写在数据里。
- **文档漂移修正（#556 第 4 项，PR #557）**：SQLite RFC 状态改为「存储层与 `db` 命令面已实现；F3 未实现」并新增 §7 as-built（完整性清单不含 `save.db`、WAL checkpoint 的调用点、`knowledge search` 的召回校验）；DM 指南索引补 `docs/entities.md` 与 `docs/campaign-continuity.md`；`acceptance_53eu` 的 `#[ignore]` 补原因串。

### 变更

- 手写法术计数：2014 **77 → 89**、2024 **78 → 90**（Batch 3 共 12 个）；`docs/SPELLCASTING.md` §1.4 的滞后计数更正并指向新的 Batch 3 设计记录 `docs/decisions/2026-12-10-batch-3-l6-9-spells-design.md`（DEC-B4-1..18、测试矩阵）。
- `LetsPlay/docs/character-data.md`、`combat-actions.md`、`spellcasting.md` 同步职业特性授予规则与 12 个新法术的边界。

### 修复

- 游荡者从 1 级升到 5 级后偷袭骰一直停在 `1d6`，且不获得 `cunning-action` / `uncanny-dodge`；现在升级按职业等级补齐引用并把骰子更新到 `3d6`。
- 玩家角色从未真正获得 Extra Attack（`tools/talkdnd/src` 没有任何 `extra_attacks` 写入）；战士 5 级起现在自动获得第二次攻击。
- 1 级野蛮人有 `rage` 资源却没有 `rage` / `reckless-attack` 动作引用，资源无法通过 `use` 花费；现在建卡即写入。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.15.0` 发布包覆盖到现有游玩目录，存档原样保留。`STATE_SCHEMA_VERSION` 保持 1，主存档 schema 保持 10（Linux ext4 成长协议存档保持 11），`CharFile.version` 规则不变。
- 旧角色卡可用 `talkdnd char <角色> features sync` 补齐职业特性引用；不运行也会在下次 `level-up` 时自动补齐。
- 四 crate 版本同步从 `1.14.0` 升至 `1.15.0`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- 需要小扩展的 6–9 环法术仍为手动结算：`harm`（HP 下限与上限削减）、`power-word-stun` / `power-word-kill` / `divine-word`（当前 HP 阈值谓词）、`chain-lightning`（多骰升环）、`regenerate`（持续恢复）、`delayed-blast-fireball`（延迟引爆与累积伤害）、`sunbeam`（可重新指向的线形区域）、`eyebite`（每回合切换目标），见设计记录 §7。
- 区域近似：`fire-storm` 的十个 10 尺立方按 30 尺立方结算；`meteor-swarm` 每次施放只建一个 40 尺球；`wall-of-thorns` 环墙按 10 尺高（直墙高度）近似；`wall-of-ice` 的结构 HP 与破口后的寒冷气流由 DM 裁定。
- 兼职的 schema-12 D 协议派生保持冻结；Windows / macOS 的受保护成长提交保持既有冻结边界。
## v1.14.0 — 2026-12-09

### 新功能

- **DMG 可选规则与规则硬度引擎接线（Phase H3 Feature 1，#553）**：
  - **Sidecar 与遭遇快照冻结**：`talkdnd settings hardness` 与 `talkdnd settings optional-rules` 原子同步 `<存档>/combat/options.yaml`（纳入 `integrity::after_write`）；`combat-sim new` / `quick` 在未显式传入 `--mode` 或可选规则旗标时自动读取并冻结进 `<enc>.state.json`，命令行参数（`--mode`、`--flanking`、`--massive-damage`、`--morale`、`--spell-points`、`--options-from`）优先覆盖。
  - **夹击（Flanking）**：`Rules/combat/common/rules.yaml` 的 `rules.optional_rules.flanking` 默认提供网格模式 `+2` 近战命中加值（可配置为 `advantage`），同步接入 AI 预测；ToTM 模式自动忽略并记一行日志。
  - **巨额伤害与混合士气（Massive Damage & Hybrid Morale）**：数据驱动巨额伤害（单次伤害 ≥ 50% 最大 HP 且剩余 > 0 HP 时做 CON DC 15 豁免与系统休克 d10 表，即死溢出优先）；混合士气在首次重伤 / 领袖倒地 / 己方半数倒下时触发 WIS DC 10 豁免——普通 NPC 施加 `morale-broken` 并驱动三套 AI 撤退，Boss 仅输出 `[MORALE]` DM 建议行，PC 与 `undead`/`construct`/`morale-immune` 免疫。
  - **法术点数（Spell Points）**：跨 `combat-sim` 与 `talkdnd` 接线 DMG 环位点数表（`spell-points` 与 `spell-points-high-6..9`，6–9 环各 1/长休），契约魔法与秘法奥义保持独立。
- **两版严格隔离的多职业成长 M1 + M2（Phase H3 Feature 2，#554）**：
  - **数据驱动的两版兼职规则**：`classes-2014.yaml` 与 `classes-2024.yaml` 补齐全部 12 个 SRD 职业的 `multiclass_prereq` 与 `multiclass_proficiencies`；按所选版本计算合并有效施法者等级（ECL：2014 半施法向下取整、2024 SRD 5.2.1 半施法向上取整）、兼职熟练项、目标职业生命骰与子职解锁等级。
  - **RAW 先决条件与 DM 桌规豁免审计**：`talkdnd level-up <角色> --class <职业>` 默认严格校验原职业与目标职业属性先决条件；支持 `--ignore-prereq --dm-confirm "<理由>"` 显式豁免并在命令输出、会话日志与角色卡升级记录中留痕。
  - **按卡隔离 `CharFile.version = 2`**：兼职角色卡在 `sheets/<id>.yaml` 升级为 `version: 2`（含 `classes` 与 `spells_by_class`），单职业队友保持 `version: 1` 零强制迁移；旧版二进制读到 `version: 2` 失败关闭。
  - **混合生命骰与分职业子职/施法管理**：支持多池生命骰（`hit-dice-d10`、`hit-dice-d6` 等）、`char <角色> rest short --hd N [--die dN]` 与两版长休恢复（2014 恢复总生命骰数一半、至少 1、优先最大面数；2024 全额恢复）；`char <角色> set subclass <子职> --class <职业>` 与 `char <角色> spells|prepare|unprepare|learn|scribe|ritual --class <职业>` 分职业管理，契约魔法独立记在 `pact-slot` 并兼容 `optional_rules.spell_points`。

### 变更

- **文档与宪章同步**：更新 `docs/PROJECT-CHARTER.md`、`LetsPlay/docs/combat.md`、`LetsPlay/docs/character-data.md` 与 `LetsPlay/docs/spellcasting.md`；`LetsPlay/AGENTS.md` 保持 150 行上限。
- **零新增依赖与稳定格式**：工作区无新增第三方依赖；战斗状态 `STATE_SCHEMA_VERSION` 保持 1；主存档 schema 保持 10（已启用成长协议的 Linux ext4 存档保持 11）。

### 修复

- 无（本版为 Phase H3 可选规则引擎接线与多职业成长功能发布）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.14.0` 发布包覆盖到现有游玩目录，存档目录原样保留。单职业角色卡保持 `CharFile.version = 1` 无需迁移；仅在角色执行跨职业 `level-up --class` 时按卡升级为 `version = 2`。
- 四 crate 版本同步从 `1.13.0` 升至 `1.14.0`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- 冻结中的 Linux ext4 schema-11 D 协议（`advancement identity-preview` / `submit`）对兼职角色（`version > 1`）保持失败关闭，兼职升级统一走 `talkdnd level-up`。
- Windows / macOS 的受保护成长提交继续保持既有冻结边界（M3.5 审计手改）。

## v1.13.0 — 2026-12-09

### 新功能

- **双版 SRD 主流职业战斗特性扩充与武器精通自动化（Phase H2.1）**：在 `LetsPlay/Rules/combat/{2014,2024}/features.yaml` 新增 11 项双版 SRD 职业战斗特性（狂暴、鲁莽攻击、动作如潮、至圣斩、疾风连击、直觉闪避、闪避等），新增数据驱动的 `offhand_in_attack_action` 支持 2024 `Nick` 武器精通自动结算，并为 `combat-sim content check` 增加按版别 `SpatialProfile` 静态校验 `zone.area.shape`。
- **确认后设置子职 CLI（Phase H2.2）**：新增 `talkdnd char <角色> set subclass <id>`，并与 `level-up` 提示联动，支持 1 级开局升至子职解锁等级后通过命令安全写入子职而无需手改角色卡。
- **知识检索接入沙盒/时钟与 `save.db` FTS5 实时联动（Phase H2.4）**：`talkdnd knowledge search` 纳入 `sandbox.yaml` 与 `clocks.yaml` 检索来源；当存档已存在 `save.db` 时，查询路径以严格只读模式（`immutable=1`）优先走 FTS5 索引召回（仍彻底排除 `dm-secrets.md`），写命令在提交后自动刷新已有 `save.db`（不给纯 YAML 存档强制建库）。
- **完整性清单与检查点全量闭环（Phase H1.2）**：将 `supplies.yaml` 纳入 `combat-sim` 完整性快照，并将 `sandbox.yaml`、`clocks.yaml`、`supplies.yaml` 纳入 `talkdnd checkpoint` 快照/恢复（`COVERED_FILES = 13`）与 `snapshot diff`，消除回滚后新旧台账割裂。

### 变更

- **隐私与版权防泄露加固（Phase H0）**：`.gitignore` 与 `talkdnd-dev check-leaks` 补齐对 `full-*.pack.json`、非白名单 pack、`.local/`、`dm-plan.md` 与 `secret-terms.yaml` 的硬拦截；清理 `LetsPlay/Rules/packs/README.md` 指向仓外的相对路径，保证 Play Root 完全自包含。
- **AI DM 可发现性与游玩文档补齐（Phase H1.3）**：在严守 `LetsPlay/AGENTS.md` 150 行上限的前提下，补齐 `v1.11`–`v1.12` 新增命令与文档索引（`sandbox`、`clock`、`supplies`/`downtime`、`check group|passive|hazard`、`settings hardness|tone|optional-rules`、`db`、`legendary`/`lair`/`budget`/`totm`/`aoe`），并同步更新 `LetsPlay/docs/{dice,world-time,layout}.md`。
- **跨平台 CI Clippy 门禁（Phase H1.1）**：在 `macos-15` 与 `windows-latest` 上同步开启 `cargo clippy --workspace --all-targets -- -D warnings`，消除平台条件编译回归盲区。
- **工程模块化治理与生产路径零 `unwrap()`（Phase H3）**：将全工作区 6 个超过 2,500 行的核心源文件（`savedb.rs`、`lib.rs`、`content/schema.rs`、`save_lock.rs`、`library.rs`、`classdata.rs`）拆分为职责清晰的子模块（全仓最大 `.rs` 文件降至 2,396 行），并彻底清零生产路径 `.unwrap()`；起草可选规则引擎接线与多职业成长两份待批 RFC（`docs/decisions/2026-12-09-phase-h3-*.md`）。

### 修复

- **3D 空间 AI 行为对齐与基准修复（Phase H2.3）**：统一 `LegacyHeuristic`、`Utility` 与 `Search` 的 3D 触及与移动判定，调优 `Utility` 评分并移除 `elevation_flight` 基准豁免项，消除 3D 飞行与 2014 对角网格场景下的越界/超距错误。
- **macOS 全目标 Clippy 告警清理（Phase H1.1）**：为 `tools/talkdnd/tests/advancement_submit.rs` 仅限 Linux 的测试辅助代码补充 `#[cfg(target_os = "linux")]` 门控。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.13.0` 发布包覆盖到现有游玩目录，存档目录原样保留。本版无主存档 schema 破坏性变更（仍为 schema 10；已启用成长协议的 Linux ext4 存档仍为 schema 11）；战斗状态 `STATE_SCHEMA_VERSION` 保持 1。
- 53-EU / 11 轴 CLI 验收基线复跑通过（`total=53, fails=0, not_run=0, S=95.4738 >= 90.00`）；双版 `combat-sim content check` 均为 `0 error(s)`。
- 四 crate 版本同步从 `1.12.0` 升至 `1.13.0`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- `settings.optional_rules`（`flanking`、`massive_damage`、`morale`、`spell_points`）与 `settings.hardness` 仍为 `save-meta.yaml` 中的 DM 裁定配置项，引擎接线方案已在 Phase H3 RFC 中待审。
- 多职业成长与 Windows / macOS 受保护成长提交（M3.5 审计）保持既有边界，待对应 RFC 与跨平台证据通过后再推进。

## v1.12.0 — 2026-12-09

### 新功能

- **战术 AI 策略切换与基准套件（Phase D1，#540）**：`combat-sim` 新增战术 AI 策略切换（`legacy|utility|search`）与可复现的多场景战术基准套件（覆盖掩护、高低差/飞行、远程拉扯、施法者保护、借机攻击规避与集火收割）；默认仍保持 `legacy`，通过显式参数按需启用 `utility` / `search`。
- **双档规则硬度与一等剧场模式（Phase D2，#541）**：`talkdnd settings hardness` 支持存档级及场景/遭遇覆盖的双档规则硬度（`tactical` 重战术 / `narrative` 重叙事）；`combat-sim quick --mode grid|totm` 新增一等剧场思维（ToTM）抽象距离段（`engaged`/`near`/`far`）战斗流程，并新增 `combat-sim aoe` 估算范围法术命中目标数，同时保留真实 OS 掷骰与资源消耗记录。
- **战役基调护栏与局部生长原创沙盒（Phase E1，#542）**：新增 `talkdnd settings tone` 锁定魔力等级、科技上限、画风与允许能力边界，以及 `sandbox.yaml` 局部生长原创沙盒台账（1 起始城镇 + 2–3 周边 POI + 1 当前危机），让 `adventure none` 脱离官方冒险书的原创团成为一等玩法。
- **势力/反派倒计时时钟与玩家共创持久化（Phase E2，#543）**：新增 `clocks.yaml` 与 `talkdnd clock` 命令组管理势力与反派无干预行动时间线，并与世界时钟（`world-time`）联动推进与预警；支持将玩家共创事实持久化进实体、关系与正典记录。
- **剧本偏离度 v2（Phase E3，#544）**：升级既有 `deviation` 模型为三态弹性模式（`anchored` / `branching` / `detached`），新增 `talkdnd original branch|premise|detach` 记录已改写的原书前提与受影响节点，支持官方冒险书自然分叉并在彻底离轨时平滑转入局势沙盒。
- **嵌入式 SQLite 与 FTS5 存储引擎（Phase F0–F3，#545，#546，#547，#548）**：新增架构 RFC（`docs/decisions/2026-12-09-phase-f-sqlite-storage-rfc.md`）并引入 `rusqlite`（`bundled`，零外部运行库依赖）；落地单文件 `save.db`、FTS5 影子索引（`talkdnd db status|rebuild|search`）、Schema v2 台账表及 YAML 双向同步与查询（`talkdnd db import-yaml|export-yaml|query`），以及与快照/备份联动的 WAL checkpoint 与只读校验（`talkdnd db verify`）。
- **探索经济轻量补齐与可选规则开关（Phase G1–G2，#549，#550）**：新增 `talkdnd check group`（群体检定半数通过结算）、`talkdnd check passive`（小队被动察觉/洞察/调查摘要）、`talkdnd settings optional-rules`（DMG 可选规则 `flanking`/`massive_damage`/`morale`/`spell_points`，默认全部关闭）；新增 `supplies.yaml` 补给/消耗品/3 槽魔法物品同调/Downtime 轻量台账、`talkdnd char <角色> rest long --consume-supplies` 长休补给联动与 `talkdnd check hazard` 环境危险检定辅助。

### 变更

- **新增依赖与许可配置（#546）**：工作区引入已批准的 `rusqlite = { version = "0.41", features = ["bundled"] }`（并在 `deny.toml` 中允许其传递依赖 `foldhash` 的 `Zlib` 许可），保持 Play Root 完全自包含。
- **文档同步与 `LetsPlay/AGENTS.md` 上限守恒（#540–#550）**：同步更新游玩文档、架构 RFC、路线图与章程；`LetsPlay/AGENTS.md` 维持 150 行上限。

### 修复

- **Windows 调试构建 CLI 启动栈溢出修复（#550）**：在 `talkdnd::run` 中改用 8 MiB 工作线程执行命令解析与分发（与 `combat-sim` 保持一致），解决子命令树扩大后 Windows 默认 1 MiB 主线程调试栈溢出问题。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.12.0` 发布包覆盖到现有游玩目录，存档目录原样保留。本版无主存档 schema 破坏性变更（仍为 schema 10；已启用成长协议的 Linux ext4 存档仍为 schema 11）；战斗状态 `STATE_SCHEMA_VERSION` 保持 1。
- 新增的 `save-meta.yaml` 可选字段（`settings.hardness`、`settings.tone`、`settings.optional_rules`、`deviation` v2 字段）及按需生成的存档文件（`sandbox.yaml`、`clocks.yaml`、`supplies.yaml`、`save.db`）均向后兼容现有存档，旧存档无需迁移即可继续打开。
- 四 crate 版本同步从 `1.11.0` 升至 `1.12.0`。

### 已知限制

- 默认战斗 AI 仍保持 `legacy`；`utility` / `search` 策略通过显式参数按需启用。
- 确认后的角色卡仍没有设置子职的 CLI 命令（`chargen set subclass` 只改建卡草稿）。
- Windows / macOS 的受保护成长提交保持冻结，采用角色卡维护 + `integrity accept --reason` 留痕（M3.5）；macOS 实机未手工实测（以 GitHub Actions `macos-15` CI 与发布构建为准）。

## v1.11.0 — 2026-12-08

### 新功能

- **传奇抗性（Legendary Resistance，#529）**：`Creature` 新增数据驱动的 `legendary_resistance`（`max`、`lair_bonus`、`auto_use: auto_on_fail|manual`），战斗初始化新增 `--in-lair` 标志以支持 2024 巢穴额外次数；豁免失败前自动或按 `--use-legendary-resist` / `--no-legendary-resist` 拦截改为 `PASS` 并输出标准日志（死亡状态、死亡豁免与主动放弃豁免不触发）；`status` 在 DM 视图展示 `LR: <rem>/<max>`，在 `--player` 视图隐藏未公开次数。
- **传奇动作与巢穴动作（Legendary & Lair Actions，#530）**：`Activation` 新增 `legendary` / `lair`，`Creature` 新增 `legendary_actions`，`Scene` 与 `Encounter` 新增 `lair_actions`（支持遭遇层覆写、先攻 20 同值居后触发与 `no_consecutive_repeat`）；新增 `combat-sim legendary <boss> <ability>` 与 `combat-sim lair <ability>`，统一走既有能力执行管线并完整兼容玩家反应窗口与重放；回合结束不阻塞 `next` 推进，仅提示可用传奇动作点数；自动化模拟接入 `Ai::try_lair_action` 与 `Ai::try_legendary_actions`。
- **CR / XP 元数据与双版高 CR / 施法 SRD 怪物补全（#531）**：`Creature` 新增可选 `cr` 与 `xp` 元数据并在加载期自动回填两版 SRD 怪物包全部 334 / 341 种生物（不改写 `.pack.json` 与 FNV-1a 哈希）；新增数据驱动的伤害类型触发条件与 `regeneration-suppressed` 状态；在 `LetsPlay/Rules/combat/{2014,2024}/monsters/` 补齐 6 种代表性高 CR / 施法 SRD 怪物（`adult-red-dragon`、`lich`、`aboleth`、`troll`、`vampire`、`mage`），严格保留两版数值、施法、传奇动作费用与巢穴加成差异。
- **遭遇预算与难度评估只读 CLI（#532）**：在两版 `rules.yaml` 分别落盘独立的 `encounter_budget` 规则表（2014 Basic Rules/DMG 阈值与数量/人数乘数表；2024 DMG `Low`/`Moderate`/`High` 直接预算表、无数量乘数）及 CR→XP 映射表；新增只读子命令 `combat-sim [--rules 2014|2024] budget --party <levels> [--monsters ...] [--cr ...] [--json]`，支持手写与全部 SRD 怪物开箱评估。

### 变更

- **Phase C 架构与游玩文档同步（#528，#532）**：新增 `docs/MONSTER-BOSS-DESIGN.md`，同步更新 `LetsPlay/docs/combat.md`（传奇抗性、传奇/巢穴动作与遭遇预算用法）与 `docs/POST-V1.9-ROADMAP.md`；`LetsPlay/AGENTS.md` 维持 150 行上限。
- **内容加载三层优先级收口（#531）**：明确 `*.pack.json` → `srd/` & `srd-*` 覆盖层 → 手写内容的加载优先级，确保两版手写怪物确定性覆盖 SRD 基线。

### 修复

- 无（本版为 Phase C 怪物与遭遇进阶功能发布）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.11.0` 发布包覆盖到现有游玩目录，存档目录原样保留。本版无存档 schema 变更（仍为 schema 10；已启用成长协议的 Linux ext4 存档仍为 schema 11）；战斗状态 `STATE_SCHEMA_VERSION` 保持 1，新增 `in_lair`、`turn_token`、`lair` 与 `legendary_after_turn_token` 字段均向后兼容。
- 四 crate 版本同步从 `1.10.0` 升至 `1.11.0`。

### 已知限制

- 复杂 Boss 区域效应、定制巢穴地形变化与非 SRD 怪物仍由 DM 按规则文本裁定或通过战役本地 `combat/` 扩展。
- 确认后的角色卡仍没有设置子职的 CLI 命令（`chargen set subclass` 只改建卡草稿）。
- Windows / macOS 的受保护成长提交保持冻结，采用角色卡维护 + `integrity accept --reason` 留痕（M3.5）；macOS 实机未手工实测（以 GitHub Actions `macos-15` CI 与发布构建为准）。

## v1.10.0 — 2026-12-08

### 新功能

- **两版 `Dispel Magic` 自动与交互结算（#494，#498，#499，#500）**：条件与专注记录施法环级 `cast_level`；`Effect::DispelMagic` 按来源分组，自动解除不超过施法环级的法术效果，对高环效果执行施法属性检定（DC = 10 + 法术环级）；新增 `UpcastSpec.dice_unchanged` 支持无主伤害/治疗骰的升环；双版 `dispel-magic` 结构化入库并移除 2014 旧占位。
- **持续区域与墙体内核（#501，#502，#503，#505，#507，#508，#511，#512，#515）**：`combat-sim` 新增持续区域（`ZoneSpec` / `ActiveZone`）、静态与移动触发（`on_appear`、`on_enter`、`on_leave`、`on_turn_start`、`on_turn_end`、`on_move`）、墙体几何与单侧触发（直线墙、`--ring` 环形墙、`--facing`、`--side near|far`、`on_turn_end_side`）、区域命令（`zone list|move|escape|remove`、`--exempt`、`--unanchored`）以及区域遮蔽接入 `can_see`。
- **首批持续区域法术（#513，#514，#518，#519，#520）**：双版 `moonbeam`、`spirit-guardians`、`spike-growth`、`web`、`wall-of-fire` 升级为结构化持续区域，严格区分 2014 与 2024 的形状、触发时机与脱困检定差异。
- **Batch 2（L3–L5）结构化法术扩充（#521，#523，#524，#525，#526）**：
  - **B3a（#521）**：双版 `cone-of-cold`、`greater-invisibility`、`protection-from-energy`（顶层 `Choice` `--option 1..5` 预扣费校验与单属性抗性条件）、`hold-monster`。
  - **B3b-1（#523）**：双版 `fear`、`hypnotic-pattern`、`blight`、`slow`、`mass-cure-wounds`、`flame-strike`、`stoneskin` 及三个共享辅助条件。
  - **B3b-2（#524）**：`HealEffect` 新增按实际造成伤害一半治疗施法者（`half_damage_dealt`），新增 `Effect::AdjustExhaustion`；双版 `vampiric-touch`、`greater-restoration` 入库。
  - **B3c（#525）**：区域内核新增 `auto_move_away_ft`、`hostile_only`、`damage_pool`、`ZoneEscape.alt_ability` 与多段伤害首段升环；双版 `stinking-cloud`、`sleet-storm`、`black-tentacles`、`cloudkill`、`insect-plague`、`ice-storm`、`guardian-of-faith` 入库。
  - **B3d（#526）**：区域内核新增 `ZoneTag::BlocksMovement` 接入移动寻路（尊重免疫、敌方限定、跟随施法者排除与墙体垂直高度）；双版 `plant-growth`、`wind-wall`、`wall-of-force`、`wall-of-stone`、`antilife-shell` 入库。
  - 手写法术层扩充至 **2014 共 77 个、2024 共 78 个**；双版 `content check` 均为 0 error（2014 256 warning，2024 23 warning）。

### 变更

- **手动结算闸门收窄（#508）**：`cast` / `use` / `ready --ability` 仅在法术无任何自动化效果或无升环骰表的升环时要求 `--confirm-manual`；主效果已自动结算的法术直接执行并以 `MANUAL:` 日志提醒未自动化条款。
- **法术设计与游玩文档同步（#489，#496，#504，#506，#509，#510，#517，#522）**：`docs/SPELLCASTING.md`、`docs/SPELLCASTING-TASK-ARCHIVE.md` 与 `LetsPlay/docs/spellcasting.md` 同步 Phase B 契约、决策记录与区域法术用法。

### 修复

- **SRD 法术勘误与依赖安全更新（#497，#516）**：修正两版 SRD 法术包已知勘误，并更新 `serde_json` 以修复安全通告。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.10.0` 发布包覆盖到现有游玩目录，存档目录原样保留。本版无存档 schema 变更（仍为 schema 10；已启用成长协议的 Linux ext4 存档仍为 schema 11）；战斗状态 `STATE_SCHEMA_VERSION` 保持 1，新增区域与施法环级字段均向后兼容。
- 四 crate 版本同步从 `1.9.1` 升至 `1.10.0`。

### 已知限制

- `death-ward`、`beacon-of-hope`、`remove-curse` 及未入批的复杂叙事 / 召唤 / 变形 / 幻术法术保持 M3 手动裁定。
- `content check` 暂不按规则版的 `SpatialProfile` 静态校验 `zone.area.shape`（如 2014 误写 `emanation` 会在运行期报错）。
- 墙体面板 AC/HP、不透明度/全掩护视线阻挡、永久化及特殊生物类型豁免（如 `antilife-shell` 对构装体/不死生物）仍通过 `notes`/`manual` 由 DM 裁定。
- 确认后的角色卡仍没有设置子职的 CLI 命令（`chargen set subclass` 只改建卡草稿）。
- Windows / macOS 的受保护成长提交保持冻结，采用角色卡维护 + `integrity accept --reason` 留痕（M3.5）；macOS 实机未手工实测（以 GitHub Actions `macos-15` CI 与发布构建为准）。

## v1.9.1 — 2026-12-06

### 修复

- **自源 / 点中心范围法术只命中施法者（#484）**：`target: self` 且带 `area` 的结构化范围法术此前只有施法者本人做豁免并受到伤害，范围内的敌人不受影响；指定敌人作为目标则报 `` targets self ``。现在按区域内的**其他**生物逐个结算并排除施法者；锥形 / 立方 / 直线以命令中的第一个生物名为瞄准方向，既不给瞄准点、场景里也没有朝向时报错并给出可直接照抄的用法；以某点为中心的法术（Fireball、Shatter、Web、Faerie Fire，2024 另有 Acid Splash）改为以生物或 `x,y` 为中心。准备动作、嵌套 `use` 与 AI 路径一致；遗留网格按形状模板判定，纯区域图场景按半径近似并写一行日志。
- **2024 徒手打击伤害（#486）**：`rules.combat_actions.unarmed_strike.damage` 此前在 2024 规则数据里被写成 `1d3 + 力量调整值`（v1.5a 引入），与随包 SRD 5.2.1 原文不符。两版徒手伤害均为 `1 + 力量调整值`，数据移到公共层；借机攻击不再使用角色卡上写死的徒手条目，与 `attack --unarmed` 一致按规则数据结算。
- **`combat-sim` 命令行体验（#486）**：`quick --distance` 现在是队伍与敌人的实际相距英尺（此前任何距离都多 5 尺）；`encounter close` 成功后打印 `closed <登记 id> — <原因>`（`--player` 视图不泄露原因）；`status` 在 0 HP 生物的血量后标记 `dead` / `dying` / `stable`（非致命击昏显示 `stable`），`--player` 视图同样可见；没有配置 campaign 时 `--state <名字>` 找不到文件会点明缺少 campaign 并给出 `--campaign` / `COMBAT_SIM_CAMPAIGN` 用法；`party sync` 不带 `--from-state` 时提示用法；短休在满血时不再消耗生命骰；防御反应（如护盾术）之后仍然命中时，也打印按新 AC 复核的结果。
- **休息清除倒地（#486）**：`rest short` / `rest long` 与 `talkdnd char <角色> rest` 之后不再残留倒地状态；倒地条件取自规则数据，其他无时限条件保持不变，由 DM 用 `condition remove` 处理。
- **`talkdnd` 建卡、摘要与同伴体验（#485）**：已确认草稿上的 `chargen set` 明确提示只改建卡草稿、不改已确认角色；`chargen set background-equipment` 空值 / 未知值报错并列出选项；`chargen set adventure none` 表示不使用冒险书，不再创建占位书夹；`time casting start` 接受显示名与大小写；Windows 上 `time enable` 不再显示 `\\?\` 前缀；`start` 摘要标签改为「队伍最低等级」「本章已揭示」；`chargen validate` 的技能警告合并为一句自洽说明，准备法术数量只在角色卡生成后报告；`level-up` 如实提示当前没有确认后设置子职的命令；随机同伴按职业 / 背景获得起始装备；`combat-sim quick` 临时遭遇的自动化覆盖以状态名为遭遇 id。

### 变更

- **53-EU 验收复跑工具（#487）**：`tools/talkdnd-dev` 新增默认不运行的集成测试 `acceptance_53eu`，对任意含两个二进制的 play root 复跑 53 个 EU / 11 轴并输出 `total=53, fails=0, not_run=0, S=…`；它不是新的子命令，用法见 `AGENTS.md`。

### 更正

- v1.9.0「法术结算第一批」的手写法术数量更正为 **2014 共 47 个、2024 共 50 个** L0–3 法术（原记 51 / 54；以提交时 `spells.yaml` 的条目为准）。
- 章程与归档决定日志中「2024 徒手伤害为 `1d3 + 力量`」的表述有误，两版相同，以本版为准；归档日志不改写。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.9.1` 发布包覆盖到现有游玩目录，存档目录原样保留。本版无存档 schema 变更（仍为 schema 10；已启用成长协议的 Linux ext4 存档仍为 schema 11）。
- 建卡草稿 `chargen.json` 新增可选字段 `adventure_none`，旧档无需迁移即可读取。
- 四 crate 版本同步从 `1.9.0` 升至 `1.9.1`。

### 已知限制

- `dispel-magic`、持续区域法术（如 Moonbeam、Spirit Guardians 的区域触发）与未结构化的叙事 / 召唤 / 变形 / 幻术法术保持 M3 手动裁定（Phase B）。
- 确认后的角色卡仍没有设置子职的 CLI 命令（`chargen set subclass` 只改建卡草稿）。
- 没有显式空间字段的遗留网格 / 区域场景里，超出剩余速度的移动只提示不截停（既有设计，见 `LetsPlay/docs/combat.md`）。
- Windows / macOS 的受保护成长提交保持冻结，采用角色卡维护 + `integrity accept --reason` 留痕（M3.5）。
- 天气、觅食、群体社交与 Downtime 仍由 DM 裁定；macOS 实机未手工实测（以 GitHub Actions `macos-15` CI 与发布构建为准）。

## v1.9.0 — 2026-12-06

### 新功能

- **两版 `Counterspell` 自动与交互结算（#473）**：新增 `on_spell_cast` 触发时机、`source_has_any_component` 谓词与 `interrupt_spell` 效果；支持 NPC 自动反制、PC 通过 `reaction <ID> take|pass` 确认、LIFO 反制链，以及 2014 施法属性检定（不退槽）与 2024 体质豁免（失败法术消散并退还法术位、清除本回合已用槽记录，含 2024 Ready 预付与长施法中断）。
- **旅行步速与地形（#415，#474）**：新增 `talkdnd travel plan|commit`，严格隔离 2014（SRD 5.1 p.84-85 困难地形减半，拒绝 `--good-road`）与 2024（SRD 5.2.1 p.12/p.192 地形最高步速钳制、`--good-road` 提高一档、拒绝 `waterborne`），区分小时列（4/3/2）与日列（30/24/18），>8 小时仅提示强制行军体质豁免 DC，提交一次推进 v2 精确世界时钟并写入结构化旅行日志。
- **社交态度、PC 关系与 2024 Influence 检定辅助（#421，#474）**：`entity add --attitude` 与 `entity attitude` 记录 NPC 态度（`friendly|indifferent|hostile`）；`relation` / `knowledge` / 跨引用审计支持 `char:<id>` 角色卡端点并保持 `dm_only` 隐藏；`talkdnd check` 新增 2024 专用 `--attitude` / `--npc` 优劣势映射（2014 严格拒绝）。
- **法术结算第一批（#475）**：手写战斗法术层扩充至 **2014 共 51 个**、**2024 共 54 个** L0–3 法术（补齐两版对齐缺口与高频战斗法术，严格区分两版规则差异并新增辅助状态），同步移除 `2014/srd/srd-spells.yaml` 中 29 条被手写层覆盖的旧条目。

### 变更

- **`start` 摘要与文档补充**：v2 精确时钟存档在 `start` 摘要新增 `已过秒数` 与 `最近旅行`；新增 `LetsPlay/docs/travel.md` 与 `LetsPlay/docs/social.md`，`LetsPlay/AGENTS.md` 保持 150 行上限。
- **53-EU 体验验收基线**：完成 `#435` 53 单元 / 11 轴跑团体验验收与本地四规则集验证（见 `docs/decisions/2026-12-06-v1-9-0-cli-final-acceptance.md`）。

### 修复

- **Windows 调试构建启动栈稳定性**：装箱 `talkdnd` CLI 大体积子命令，消除调试构建下 `enum Cmd` 导致的栈溢出风险。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.9.0` 发布包覆盖到现有游玩目录，存档目录原样保留。本版无存档 schema 变更（仍为 schema 10；已启用成长协议的 Linux ext4 存档仍为 schema 11）。
- 四 crate 版本同步从 `1.8.1` 升至 `1.9.0`。

### 已知限制

- 未进入第一批的复杂叙事/召唤/变形/幻术法术及 `dispel-magic` 保持 M3 手动裁定。
- Windows / macOS 的受保护成长提交保持冻结，采用角色卡维护 + `integrity accept --reason` 留痕（M3.5）。
- 天气、觅食、群体社交与 Downtime 仍由 DM 裁定；macOS 实机未手工实测（以 GitHub Actions `macos-15` CI 与发布构建为准）。

## v1.8.1 — 2026-12-05

### 新功能

- **两版 SRD 法术只读目录元数据全量覆盖（#373，#471）**：`srd-5.1-spells.pack.json`（319 条）与 `srd-5.2.1-spells.pack.json`（339 条）每条法术均补齐只读 `spell_catalog`（基础字段 100% 覆盖；可确定解析的升环/戏法骰表 73/78 条；多条目伤害与 2024 缺成长表戏法保守拒绝并保留 `manual`/`source`）。生成命令位于 `tools/combat-sim/src/srd_pack.rs`，重跑字节一致；引擎结算边界与手写层优先级不变。
- **建卡确认后的施法准备引导**：施法职业（`prepared` / `spellbook`）在 `chargen confirm` 后若尚未准备法术，会输出 `talkdnd char <id> prepare` 与 `spells sync` 的下一步提示，减少进入战斗时才发现未同步的摩擦。

### 变更

- **项目聚焦与清理（2026-12-05 所有者决定）**：Web RPG 方向与专属设计文档/原型/素材已拆分为独立 `WebDND` 仓库，AgentOrch 套件已从本仓库卸载；TalkDND 专注独立 CLI 跑团游戏的完善、验收与发布（#472 方向调整）。
- **工程安全加固与跨平台清理（#374，#470；#466，#469）**：收敛 `panic` 与 `unsafe` 边界，修复 Windows 全目标 Clippy 告警。
- **DM-only 到期事件标识**：`worldtime::audit_due` 在 `check`/`start` 交叉核对警告中为 `dm_only` 世界时间事件明确加上 `[DM] ` 前缀。

### 修复

- **2024 擒抱/推撞豁免语义反转（#410，#413）**：修复 `resolution: save` 下把目标豁免成功误判为攻击者成功的缺陷，补充双向确定性回归用例（`PASS → 目标自由 / FAIL → 受条件`）。
- **玩家视图关系可见性对齐（#430）**：隐藏实体端点在玩家关系视图中不再参与解析。
- **多角色建卡起始金币与草稿恢复（#442，#465/#467）**：修复同一战役建立第二名 PC 时起始金币未发放、同名覆盖与草稿确认边界，修正起始武器重复选名提示。
- **短休生命骰与死亡豁免写入 `rolls.log`**：`talkdnd char <名字> rest short --hd N` 与 `char <名字> death-save roll` 在提交后将掷骰结果同步记入 `Saves/<存档>/rolls.log`。

### 更新说明 / 迁移

- **覆盖式更新**：下载 `v1.8.1` 发布包覆盖到现有游玩目录，存档目录原样保留。本版无存档 schema 变更（仍为 schema 10；已启用成长协议的 Linux ext4 存档仍为 schema 11）。
- 四 crate 版本同步从 `1.8.0` 升至 `1.8.1`。

### 已知限制

- 当前随包 SRD 法术的只读 `spell_catalog` 不触发引擎自动结算；自动结算仍以手写 `spells.yaml`（17/19 个法术）与 `Counterspell` 后续分包为准。
- Windows / macOS 的受保护成长提交仍按 2026-11-30 决策保持冻结，非 Linux 平台升级采用角色卡维护 + `integrity accept --reason` 留痕。

## v1.8.0 — 2026-11-27

### 新功能

- **schema 11：成长身份受控迁移（#330，#352）**：schema 9/10 → 11 为每名队伍角色建立严格 v1 身份——结构化卡末尾的顶层 `talkdnd_identity` 字段（或纯 Markdown 卡末尾的独立注释行）与 `advancement/<id>.yaml` 成长记录（`version: 1`、`history: unknown`）保存同一 128 位非秘密标识。首次绑定需 DM 确认前像：`talkdnd migrate --dry-run` 列出每张未绑定卡的前像摘要与确认参数，`talkdnd migrate --confirm-binding PATH=DIGEST` 完成入籍。整个 10→11 步骤走成长协议 D 流程：写入前复查 #344 准入（首批可写环境为已验证的本地 Linux ext4）、整份备份并验证 ACL/xattr 元数据、意图记录与显式恢复；`save-meta.yaml` 与 sidecar 与载体同轮发布，失败时存档停在 schema 10，不存在半迁移。sidecar 已存在（包括空文件）时拒绝自动入籍，走人工核对或显式恢复；孤儿/无效记录、双侧已有标识、摘要不符的确认均失败关闭。同 ID 重绑不在本批。

### 变更

- 普通 `talkdnd migrate` / `talkdnd start` 在身份未确认或环境未准入时停在 schema 10 并报告原因与待确认摘要，不再产生无谓重写；存档结构变化按 `docs/versioning.md` 升次版本，四个 crate 同步 1.7.1 → 1.8.0（#352）。
- `advancement_commit` 的登记发布/恢复目标纳入 `advancement/*.yaml` 与 `save-meta.yaml`；D 备份清单在准入通过后使用 ext4 元数据清单（捕获/恢复/复验 ACL 与 xattr、fchown 保所有者）（#352）。
- ext4 发布路径不再用默认权限的临时文件 rename 覆盖原文件：在替换既有文件前，把已验证 D 备份中该条目的权限、所有者/组、ACL/xattr 与可恢复的 atime/mtime 应用到独占创建（0600）的暂存文件并重新读回核验，通过后才 rename；无法应用或核验时在目标被替换前停止并保留证据。显式恢复（回滚或继续到目标）对带 ext4 清单的原操作采用同一路径。`ctime` 仍只作审计，Linux 不作创建时间声明；没有前像的新 sidecar 不虚构所有者或 ACL。旧 D 请求、旧格式备份与非准入平台保持原有行为（#330 跟进，#352）。
- `talkdnd migrate --confirm-binding` 先解析并核对确认，再走 D 协议：已确认的 schema 10→11 路径不再先取得普通迁移的 checkpoint 锁或改写 ruleset；已启用协议的存档不再开第二个 SAVE 描述符。首次迁移只有在完整确认、准入与复制前置条件（存档与备份同设备、遭遇间隙）通过后才创建协议控制文件（#330，#352）。

### 修复

- 已确认迁移不再在 D 提交成功后再追加会话日志：D 的 `publish_logs` 是提交内的唯一日志步骤，避免数据已发布却因事后追加失败而报告错误（#352）。
- 确认摘要现在绑定到规划时 DM 核对的前像；在只读核对与候选构建之间修改过的载体（含结构化卡）会被拒绝并要求重新核对，而不会用新字节覆盖旧确认（#352）。

### 更新说明 / 迁移

- 旧存档（schema ≤ 10）第一次运行新版本时行为不变：先整份备份到 `Saves/_backups/` 再迁移到 schema 10；schema 10 → 11 需按上述确认流程单独完成。新开存档也从 schema 10 起，建角色后经同一确认流程入籍到 11。schema 11 存档在旧版二进制下按既有语义拒绝打开（`update talkdnd`）。
- 契约与交付边界见 `docs/ADVANCEMENT-IDENTITY-CONTRACT.md` §6「迁移交付记录」；存档目录变化见 `LetsPlay/docs/layout.md`。

### 已知限制

- 端到端取证在 GitHub Actions Ubuntu（ext4）上以合成存档覆盖：绑定发布、ACL/xattr 保真、幂等重跑、未来/损坏版本拒绝与中断后的显式恢复；真实 ENOSPC（磁盘写满）只以 D 协议故障注入等价覆盖（复制/清单失败目标字节原样），真实设备的写满取证待首个准入环境实测时补记。
- ext4 元数据保留（发布与显式恢复）在准入 Linux ext4 的合成 fixture 上验证**被实际替换的** `sheets/<id>.yaml`：0600 起始权限、用户 xattr、真实 POSIX ACL、uid/gid 与 mtime 在发布前后逐项相等，回滚在人为改动元数据后恢复原值；另一条故障注入证明 rename 前的失败不改动活动目标的字节与元数据。`ctime` 与 Linux 创建时间不作恢复声明；CI 结果待本次 head 运行，真实存档未验证。
- macOS/Windows 上的 10→11 按准入失败关闭（存档保持 schema 10）；macOS 的可写准入证据待后续任务。

## v1.7.1 — 2026-11-26

### 新功能

- **自动游玩反馈试点（默认关闭）**：受控 DM 主机可开启开局/续档、检查点保存/恢复与战斗反应的结构化结果记录，队列落在游玩根目录 `.talkdnd/playtest-feedback/`（存档之外）。符合条件的故障由独立后台流程以固定白名单字段向固定仓库去重发单：检查点回滚确认失败立即入队，其余已分类技术故障在最近两场累计三次入队；断网与未启动请求保持待发重试，创建结果不明只查询远端不重复发单。Issue 仅含版本、平台、规则版、阶段、事件码、计数档位与指纹；玩家路径、姓名、命令参数、错误原文与令牌留在本机。启用、停止与回退见 `LetsPlay/docs/playtest-feedback.md`（#323）。按所有者决定以补丁号发布（见章程 Decision Log 2026-11-26）。

### 变更

- 项目级允许路径显式登记 `CHANGELOG.md` 与 `docs/ADVANCEMENT-*.md`（#321）。
- `docs/ADVANCEMENT-WRITER-INVENTORY.md` 的只读命令外层审计状态列与 gate 登记表现状对齐（#325，#285 收口）。

### 已知限制

- 试点主机的真实游玩授权与实测记录待主机所有者配置；战斗反应阶段的打包端到端冒烟由同版本 CI 测试覆盖，受权主机试运行时补实测。

## v1.7.0 — 2026-11-25

### 新功能

- **跨探索与战斗的长施法**：同一个施法 ID 保存进度。探索按世界秒推进，战斗每回合继续施法时使用一个动作并维持专注。返回探索时合并战斗时间。中断保留法术位，确认完成只扣一次资源，法术效果由 DM 裁定。
- **战斗施法**：按版别校验同回合施法，准备与反应共用记录。手动效果在扣资源前需要确认，战斗日志和状态可隐藏 DC。
- **魔法飞弹与护盾术**：基础飞弹可分配给多个目标，符合条件的玩家可在任意飞弹结算前选择护盾术反应。
- **遭遇登记与结束**：新战役遭遇登记为开放，DM 可以记录胜负、撤退或中止。正在处理反应或接管时钟的遭遇须先结清。旧遭遇可以经 DM 核对登记。
- **旧角色身份预览**：DM 可核对 Markdown 或结构化角色卡与成长记录，查看拟追加的字节数、缺失、错配和重复标识。结构化卡需同时通过原字节与解析结果校验。

### 修复

- 普通存档的只读查询保留完整性基线。秘密词检查与列表仍可刷新派生缓存。

### 更新说明 / 迁移

- 首次推进分钟、秒或登记长施法时，旧世界时间自动换算成整秒并保存为 `world-time.yaml` v2。队伍状态在首次记录已经完成的长施法时升级到 v2。登记后的遭遇使用 v5–v8，旧遭遇的 v1–v4 仍可读取。沿用 `save-meta.yaml` 的 schema 10。
- 精确时钟的检查点包含世界时间和队伍状态。已有长施法记录时，恢复缺少时钟的旧检查点会被拒绝。请用当前版程序继续写入启用了新存档字段的存档。

### 已知限制

- 长施法首版覆盖具有分或小时施法时间的结构化普通施法。仪式资格、材料库存和手动效果仍按 DM 流程处理。

## v1.6.0 — 2026-11-01

### 新功能

- **法术元数据层**（TASK-0122，PR #241）：`Ability` 新增可选 `spell` 元数据块（环级/学派/施法时间/成分/仪式/范围与持续文本/升环表/戏法成长表/职业列表），SRD 导入按上游字段填充，`content check` 对带 `spell` 块的数据启用对应检查；没有 `spell` 块的旧内容加载、校验、执行与 v1.5 完全一致。
- **法术列表块与职业数据**（TASK-0123，PR #243）：角色卡 `sheets/<id>.yaml` 新增 `spells` 块（模式/施法属性与 `cantrips` / `prepared` / `known` / `book` / `always_prepared` / `arcanum` / `legacy` 列表），是法术列表的唯一数据源。两版 8 个 SRD 施法职业带基础法术表与子职授予（Life/Devotion/Land 常备、Fiend、Magical Secrets、2024 子职常备表），2014 职业级仪式资格与 2024 edition 级仪式规则（wizard Ritual Adept、抄书 2 小时 + 50 gp 每环）、邪术师 Mystic Arcanum（11/13/15/17 级 `arcanum-6..9` 资源）；建卡数量校验支持结构化法术列表（旧自由文本仍可用）。
- **法术列表命令与角色卡引用**（TASK-0124，PR #245）：`talkdnd char <名字> spells [--json]` 只读视图；`prepare` / `unprepare` / `learn` / `scribe` / `ritual` 按来源、环级、数量与法术书校验，失败不写任何文件；`spells adopt` 把遗留文本精确对号（未匹配进 `legacy`），`spells sync [--dry-run]` 维护战斗块法术引用（契约施法者成本覆盖为 `spell-slot-L`、Mystic Arcanum 为 `arcanum-N`、未受管引用保留并记日志）；`chargen set spells` 自动填充结构化列表，`chargen sheet` 生成 `spells` 块与法术引用，升级时重算数量、契约槽与奥术资源。
- **战斗内施法结算**（TASK-0126，PR #249）：`combat-sim cast` / `use` 接入唯一施法执行器——`--slot N` 升环扣 `spell-slot-N` 并把 `{slot_level}` 上下文设为 N（N ≥ 基础环且 ≤ 9）；`upcast.dice_by_level` 命中时替换主伤害/治疗骰，缺表且 N > 基础环失败关闭，无表允许并记 `UPCAST NOT MODELED`；戏法按角色等级 5/11/17 自动成长（`cantrip_scaling`）且拒绝 `--slot`；契约施法者按契约环扣费与选骰表、Mystic Arcanum 消耗 `arcanum-N` 不扣法术位，两者都拒绝 `--slot`；昂贵/消耗材料要求非空 `--material`（只声明写日志，`--ignore-components` 是 DM 显式越权并写 `COMPONENTS IGNORED`）；施法时间分钟/小时的法术在战斗内失败关闭拒绝。
- **法术数据与 DM 文档**（TASK-0127，PR #251）：两版手写 `spells.yaml` 17（2014）/18（2024）个常用法术带完整结构化 `spell` 元数据（升环/戏法骰表、材料成分、职业表、范围与持续文本）；2024 四个瞬时 AoE（Burning Hands / Fireball / Lightning Bolt / Thunderwave）从手动升级为结构化豁免+半伤结算（Thunderwave 豁免失败另推 10 尺）；新增玩家/DM 文档 `LetsPlay/docs/spellcasting.md`（战斗内外施法、成分声明、仪式、手动结算清单、同回合与长施法指引、两版差异）。

### 变更

- **存档 schema 9 → 10**（PR #243）：`spells` 块成为法术列表唯一数据源，迁移见下方"更新说明 / 迁移"；角色卡 `CharFile.version` 保持 1。
- **`--slot` 真正扣费**（PR #249）：带 `spell` 元数据的有环法术，`--slot N` 从"只改上下文"变为按 `spell-slot-N` 实际扣费（有意的行为修复）；无 `spell` 元数据的旧能力保持旧 `--slot` 语义不变。
- **材料与长施法边界**（PR #249）：有价格门槛或会消耗的材料缺少非空 `--material` 时施法失败；施法时间为分钟/小时的法术战斗内拒绝，走战斗外流程。
- **2024 数据修复**（PR #251）：Detect Magic 两版补 `cost` / `slot_level` / `concentration`——1 环法术此前缺槽成本，战斗内施放现在正确扣 1 环槽。

### 修复

- **扣费前校验**（PR #249）：升环骰表的替换目标（主伤害/治疗）在计划阶段、任何状态变更之前校验；带骰表但找不到可替换主效果的法术在计划阶段失败，动作、法术位与专注零变化。
- **2024 AoE 结构化**（PR #251）：四个瞬时 AoE 法术从 note+manual 升级为结构化豁免+半伤，战斗内自动结算；2014 的同名法术保持各自 SRD 文本形状。
- **旧内容兼容**（PR #241/#249）：无 `spell` 元数据的能力逐字节不变，旧 pack、旧 YAML 与旧战斗状态照常加载；旧自由文本法术列表路径保留可用。

### 更新说明 / 迁移

- **存档 schema 9 → 10（自动迁移）**：首次 `talkdnd start` / `talkdnd migrate` 先把整份存档备份到 `Saves/_backups/<存档>-<时间>-schema9`，再给每张角色卡补 `spells` 块：优先从 `chargen.json`、其次从角色卡正文 `## 法术` 段**精确**对号（法术 id 或名字的 slug；对不上的进 `legacy`，不猜测）。迁移幂等，重复执行不二次改写；DM 手改过的角色卡（完整性清单标记 dirty）保持原样不被重写。回退：恢复对应备份目录。
- **先升级程序再开旧存档**：旧版 talkdnd 会在 `save-meta` 拒绝读取 schema 10 的存档（失败关闭）；不要用旧版程序打开已迁移的存档。
- **覆盖式更新**：下载 1.6.0 发布包，把包内 `TalkDND/LetsPlay/` 的内容覆盖到现有游戏文件夹，覆盖同名文件；存档目录原样保留。不要用旧包整个替换。
- 行为基线是 main `74dc5c371caf905746441e9bc5ea92d13bdd37c8`（PR #251 合并后）。该提交上 combat-sim 556、talkdnd 383、talkdnd-dev 45、AgentOrch 套件 676（19 skipped）个测试通过，`validate_kit.py --project-ready`、`check-leaks`、`check-letsplay` 退出码 0。发布提交只改三个 crate 的版本号与锁文件、本更新日志、章程和 `LetsPlay/README.md`，不含源码、测试或 CI 行为变更。
- 本任务不创建或推送 tag；合并后由 Master 在 main 上打 `v1.6.0` 并触发 release workflow。

### 已知限制

- **tracked SRD pack 未重新生成**：pack 内 300+ 法术仍只有原文文本，没有结构化元数据；要新增结构化法术，改手写层 `Rules/combat/<edition>/spells.yaml`（同 id 覆盖 pack）。
- **非主骰升环与持续区域仍是手动**：多发魔矢、多目标、2014 睡眠 HP 池这类"升环不加骰"的效果不会自动发生（无骰表的升环记 `UPCAST NOT MODELED`，DM 按文本手动补）；Moonbeam / Spirit Guardians 等持续区域与召唤/变形/传送/反制等效果类别保持 note+manual。
- **材料不查库存**：`--material` 只原样声明（写 `MATERIAL DECLARED` / `MATERIAL CONSUMED` 日志），不匹配文本、不查物品栏；V/S 成分只展示，引擎不判断手部与沉默状态。
- **同回合限制、长施法与魔祈仪式由 DM 手动**：2014"附赠动作施法后不能再施法"与 2024"每回合一个法术位"引擎不强制；分钟/小时长施法战斗内拒绝，跨回合由 DM 手动推进并记日志；2014 魔祈（Patron）授予法术的仪式资格失败关闭，由 DM 裁定。
- **契约槽等价边界**：契约槽等级 L 恰等于法术基础环时（如 5 环法术在 L=5 契约槽），该法术与普通法术在引擎侧数据等价，`--slot` 按普通法术放行且行为与不带 `--slot` 一致；其余契约法术 `--slot` 一律拒绝。
- **抄书跨文件非原子**：`scribe` 先扣金币（progress.yaml）再写角色卡，两个文件无法跨文件原子；金币扣减后角色卡写入失败会留下"钱已扣、法术未入书"，校验失败会报错且输出留有花费记录，DM 可用 `gold add` 手工补偿。
- **土地圈（2014 Land）按地形常备的法术**在迁移中不自动填入：需要玩家选地形后用列表命令处理。
- **默认战斗 AI 与完整书 pack 不变**：战斗 AI 仍是 legacy，Utility/Search 仍是库级 opt-in；完整书 pack 仍是可选资产，托管 CI 不构建也不上传。

## v1.5.0 — 2026-10-28

### 新功能

- **v1.5a 战斗核心动作**（TASK-0115，PR #227）：`combat-sim` 扩展擒抱（`grapple`）、推撞（`shove`）、徒手打击（`attack --unarmed`）、双武器战斗（`--offhand`）与额外攻击。规则由 `rules.combat_actions` 数据决定：2014 的擒抱/推撞是运动对抗（目标选运动或特技），2024 是徒手打击选项、目标力量或敏捷豁免（DC = 8 + 力量调整 + 熟练）；徒手伤害 2014 为 `1 + 力量`、2024 为 `1d3 + 力量`；副手伤害去掉正的能力调整。攻击动作有按回合的攻击次数预算：擒抱/推撞只消耗一次攻击，有额外攻击的生物可继续用剩余次数；`attack --one` / `--unarmed --one` 只结算一次并保留剩余次数。非法 `--defense` 在消耗动作前失败，失败或非法尝试不会多花动作/附赠动作。
- **v1.5b 战斗条件**（TASK-0116，PR #229）：血怒按当前 HP ≤ 有效最大 HP 一半即时派生（含 0 HP、治疗后与临时 HP），并向数据特性提供 `bloodied` / `target_bloodied` 谓词；力竭 1–6 级由 `rules.exhaustion` 提供 2014 六级阈值与 2024 每级 -2 d20 / -5 尺速度，长休降级，6 级死亡；魅惑记录来源并拒绝攻击（含擒抱/推撞）与伤害性能力指定来源，来源死亡清除；恐惧在来源存活、未隐藏且视线内时给攻击/属性检定劣势并拒绝主动靠近，来源消失或遮挡后解除。`condition add exhaustion --level N` 设置机械等级；不带 `--level` 仍是旧的 0 级手动标记。
- **v1.5c 准备动作**（TASK-0117，PR #231）：新增结构化 `ready`、`trigger`、`ready-clear`。Ready 消耗动作并保存一个响应（武器/徒手攻击、动作能力或移动）与结构化触发（`manual` / `enter-reach` / `attacked` / `ability` / `turn-start`）；显式触发与自动触发都走正常攻击/能力/移动路径，反应只花一次，被拒绝的触发保留准备。能力响应在设置时按 RAW 付法术位/资源并开始专注，触发时不再重复支付或开始专注；未触发、过期、清除或死亡都不退资源；清理只结束该准备自己开始的专注。旧战斗状态缺字段按默认加载，`STATE_SCHEMA_VERSION` 仍为 1。
- **v1.5d 感官与遮蔽**（TASK-0118，PR #233）：`senses` 自由文本解析为黑暗视觉、盲视、震颤感知、真实视觉与被动察觉的范围；`Scene` / `Zone` 新增可选 `obscured`；`can_see` 统一返回 clear / lightly obscured / heavily obscured / blocked，并带光照、遮蔽、距离、感官与原因。攻击者看不见目标时劣势、目标看不见攻击者时优势，两者同时成立按正常掷骰抵消；躲藏/隐形的条件修正与感官不重复计算。`status --json` 输出原始 `senses` 与解析后的视觉，文本 `status` 增加遮蔽/未看见标记；旧内容与旧战斗状态不变。
- **玩家 / DM 文档**（PR #227、#229、#231、#233）：新增 `LetsPlay/docs/combat-actions.md`、`combat-conditions.md`、`combat-ready.md`、`combat-senses.md`，DM 手册的战斗参考行给出四个入口；开发者文档在 `tools/combat-sim/docs/`。

### 变更

- **存档 schema 仍为 9**：v1.5 没有 `save-meta` 结构变化，也没有新的 `talkdnd` 迁移；v1.3 的 8 → 9 自动迁移继续有效。新增战斗字段都是可选并带默认值，旧战斗状态可加载。
- **战斗状态仍为 schema 1**：v1.5a–d 都没有提升 `STATE_SCHEMA_VERSION`；新可选字段序列化时跳过空值，内容包 hash 与旧状态保持稳定。
- **规则分层不变**：四组规则都走 `rules.combat_actions`、`rules.exhaustion`、`rules.condition_behaviors`、`rules.ready` 与现有的光照/遮蔽数据；2014/2024 差异由数据层提供，引擎不按职业、生物或法术名硬编码。
- **默认 AI、四规则集与完整书 pack 不变**：战斗 AI 仍是 legacy，Utility/Search 仍是库级 opt-in；5.5e FULL / 5e FULL / 5.5e SRD / 5e SRD 与完整书 pack 可选资产的处理与 v1.2.0–v1.4.0 相同。

### 修复

- **v1.5a 攻击预算与防御校验**（PR #227，commit `e39b69d`）：非法防御在动作开始前拒绝；擒抱/推撞与 `attack --one` 共用同一个攻击动作槽预算，额外攻击生物不会因为先擒抱而丢掉剩余攻击；整动作路径（`--multi` / `use`）会清掉遗留槽位，不能继承未完成的攻击动作。
- **v1.5b 条件收口**（PR #229，commit `ff48f92`）：力竭 6 级走正常 `on_death` 清理（来源死亡条件、自身专注、它施加的专注条件），重复设置不重复清理；魅惑也覆盖擒抱/推撞；来源敏感的 `--source` / `--linked` 未知或歧义时 fail closed；旧式 `condition add exhaustion` 保持 0 级手动标记。
- **v1.5c 准备动作收口**（PR #231，commit `a98cd89`、`364d22d`、`e79b9ee`）：准备法术在设置时支付并开始专注（RAW），触发不再重复支付；准备的移动响应在移动者状态改变时停止，不会继续走完旧路线；结束准备专注时按解析后的规范能力 id 匹配，避免别名或大小写导致清错或清不掉。
- **v1.5d 未见来源去重**（PR #233，commit `8d579a0`、`cda6827`）：躲藏/隐形的条件修正与 `can_see` 的未见劣势/优势只计一次；文档澄清全掩护按掩护规则处理，不再重复算成“看不见目标”的劣势。

### 更新说明 / 迁移

- **覆盖式更新**：下载 1.5.0 发布包，把包内 `TalkDND/LetsPlay/` 的内容覆盖到现有游戏文件夹，覆盖同名文件；存档目录原样保留。不要用旧包整个替换。
- **无需存档迁移**：schema 仍是 9；v1.3 的 8 → 9 迁移继续有效。战斗状态仍是 schema 1，旧 `combat/*.state.json` 直接加载；v1.5 没有新增 `talkdnd` 迁移。
- **新增战斗文档**：`LetsPlay/docs/combat-actions.md`（擒抱/推撞/徒手/双武器/额外攻击）、`combat-conditions.md`（血怒/力竭/魅惑/恐惧）、`combat-ready.md`（准备动作）、`combat-senses.md`（感官/光照/遮蔽）；DM 手册已加指引，按需读即可。
- **默认 AI 与完整书 pack 不变**：战斗 AI 仍是 legacy；完整书 pack 仍是可选资产，托管 CI 不构建也不上传；只用 SRD 的玩家不需要额外步骤。
- 行为基线是 main `a0bcffcb8cde7752a7ac865cb8b823e40ae6e17f`（PR #233 合并后）。该提交上 combat-sim 501、talkdnd 337、talkdnd-dev 45、AgentOrch 套件 676（19 skipped）个测试通过，`validate_kit.py --project-ready`、`check-leaks`、`check-letsplay` 退出码 0。发布提交只改三个 crate 的版本号与锁文件、本更新日志、章程和 `LetsPlay/README.md`，不含源码、测试或 CI 行为变更。
- 本任务不创建或推送 tag；合并后由 Master 在 main 上打 `v1.5.0` 并触发 release workflow。

### 已知限制

- **v1.5a 装备与目标限制**：引擎没有装备栏，双武器战斗检查生物的轻近战攻击条目而不是左右手；2024 增加副手能力调整的战斗风格仍是后续显式数据开关；擒抱者在失能或目标离开触及时不会自动解除擒抱；一次多攻击命令始终打同一目标。
- **v1.5b 条件限制**：魅惑的社交优势仍由 DM 手动处理，引擎不掷社交检定；包含施加者的范围能力不会自动改目标；区域场景没有几何视线阻挡，沿用区域掩护标志；`talkdnd` 的战斗外队伍长休是另一条 party-state 路径，本版 `combat-sim rest` 降力竭只覆盖战斗状态。
- **v1.5c 准备限制**：只有动作可以准备（不含附赠动作/反应）；准备的法术在设置时预付，专注被打断或替换后不能释放且不退资源；准备好的移动被阻挡时停在阻挡处并消耗反应；嵌套准备链被抑制；引擎没有 `remove combatant` 命令，死亡 / `ready-clear` / 休眠负责清理。
- **v1.5d 感官限制**：魔法黑暗未建模（需要区域时可用 `dark` + `heavy` 遮蔽表达）；光照按场景/区域而不是逐格；察觉不自动掷骰，主动搜索仍由 DM 手动处理；震颤感知按接触感官处理，忽略掩护；区域场景没有几何视线阻挡。
- **完整书 pack 不在普通包内**：托管 CI 不构建、不上传；没有 pack 时 5e SRD / 5.5e SRD 仍可完整游玩，FULL 会 fail closed。
- **默认战斗 AI 仍是 legacy**：与 v1.2.0–v1.4.0 相同，Utility/Search 仍是库级 opt-in；完整书识别、空间数据与合成基准的 v1.2.0 限制未在本版改变。

## v1.4.0 — 2026-10-28

### 新功能

- **只读 Agent 知识 API**（TASK-0113，PR #223）：新增 `talkdnd knowledge search|get|cite|context|related`，把六类来源放在同一组稳定命令后面：`ruling`（存档 `Rules/rulings*.md`，本机副本缺失时读 `Rules/defaults/rulings*.md`）、`save`（`entities.yaml` / `relations.yaml` / `memory.yaml` / `reveals.yaml`）、`book`（玩家自备书的 `index/structured.json` 与页码版）、`srd`（随程序分发的 `Rules/combat/<edition>/srd/*.pack.json`）、`adventure`（冒险索引、页码版与玩家可见资料图）、`original`（`original.yaml`）。`search` 支持 `--scope` 与 `--limit`（默认 20，最大 500）；`get` 取完整条目；`cite` 只输出引用；`context` 固定按场景 → 队伍 → 已知 → 关系 → 规则汇总；`related` 沿关系与共享引用展开 1–2 层。
- **稳定 id 与固定字段**（PR #223）：每条结果带 `id`、`authority`、`title`、`citation`、`excerpt`、`known`、`visibility`，`related` 另带 `via`。id 编码来源与锚点（`srd:<kind>:<id>`、`book:<edition>:<slug>:<anchor>`、`adventure:<slug>:<anchor>`、`save:<entity|memory|reveal|relation>:<id>`、`original:<id>`、`ruling:<edition|common>:<anchor>`）；同一输入重复运行给出相同 id 与确定性排序，结果有固定上限。引用用游戏相对路径、书名 + 页码或文件 + 条目 id，不输出个人绝对路径。
- **默认玩家已知视图与 `--include-hidden` DM 视图**（PR #223）：`reveals.yaml` 的事实按玩家已知处理，`memory.yaml` 只有 `player-confirmed` 默认可见；`dm_only` 实体/关系隐藏，关系的任一端是 `dm_only` 时整条关系按 DM 内容处理；未揭示的原创隐藏面、超出进度或 DM-only 的冒险小节、DM-only 资料图默认不出现；没有 `progress.yaml` / 自定义 track 时，`Chapter` / `Part` / `第 N 章` 且 N > 1 的章节按未来内容隐藏。`--include-hidden` 只扩大 save / adventure / original 的 DM 视图并标 `visibility: dm`、`known: false`，不会输出 `dm-secrets.md`，跨条目命中未揭示秘密词的条目仍被拒绝。
- **只读秘密过滤**（PR #223）：知识 API 复用 `guard` 的只读 `collect_uncached` 收集秘密词（`dm-secrets.md`、`dm-plan.md`、手动秘密词、未揭示原创隐藏面、未来/DM-only 冒险专名），不写 `secret-terms.cache.json`；来自其他条目的秘密命中项不输出，错误与提示不回显带秘密的 id 或查询词。
- **知识 API 文档**（PR #223）：新增开发者文档 `tools/talkdnd/docs/KNOWLEDGE.md` 与玩家/DM 参考 `LetsPlay/docs/knowledge.md`；`LetsPlay/AGENTS.md` 增加一行指引（仍为 149 行）；`docs/PLAN.md` 与本章程同步设计目标与决策。

### 变更

- **存档 schema 仍为 9**：v1.4 没有存档结构变化，也没有新的迁移步骤；v1.3 的 8 → 9 自动迁移继续有效。知识 API 不写 `integrity.yaml`、不建持久化索引、不写任何台账。
- **只读边界**：`knowledge` 缺失的 sidecar/index 视为空来源，损坏或更新的索引 fail closed（退出码 1）；空搜索结果不是错误。`cite` 不接受 `--include-hidden`。无新增依赖、无网络调用、无引擎或规则变更。
- **默认 AI、规则与四规则集不变**：战斗 AI 仍是 legacy，Utility/Search 仍是库级 opt-in；战斗规则、骰子与 5.5e FULL / 5e FULL / 5.5e SRD / 5e SRD 的分层没有变化。完整书 pack 仍是与 v1.2.0 / v1.3.0 相同的可选发布资产。

### 修复

- **关系端点 DM-only 隐藏**（PR #223，commit `1c10a35`）：关系任一端实体是 `dm_only` 时，`context` 与 `related` 整条隐藏，即使关系行本身没有 `dm_only`。
- **无进度时未来章节隐藏**（PR #223，commit `1c10a35`）：没有 `progress.yaml` / track 时，编号大于 1 的 `Chapter` / `Part` / `第 N 章` 默认按未来内容隐藏；当前章节、前言与玩家可见资料图仍可见。
- **秘密词与秘密 id 不回显**（PR #223，commit `84ba6aa`、`1c10a35`、`0b2cd3d`）：跨条目命中未揭示秘密词的条目在默认视图与 `--include-hidden` 下都不输出；错误提示不回显带秘密的查询词或 id。知识 API 回归测试覆盖这些路径。

### 更新说明 / 迁移

- **覆盖式更新**：下载 1.4.0 发布包，把包内 `TalkDND/LetsPlay/` 的内容覆盖到现有游戏文件夹，覆盖同名文件；存档目录原样保留。不要用旧包整个替换。
- **无需存档迁移**：schema 仍是 9；v1.3 的 8 → 9 迁移继续有效。知识 API 只读，不新增存档文件，也不要求在首次运行前做任何设置。
- **知识索引可选**：书籍/冒险条目依赖 `index/structured.json`；还没有索引时搜索结果为空并提示 `bin/talkdnd adventure index build --book "<书名>"`。SRD 与裁定不需要额外步骤。
- **用法**：`bin/talkdnd knowledge search "<词>"`、`get <id>`、`cite <id>`、`context <实体或场景>`、`related <id> [--depth 2]`；默认只给玩家已知内容，`--include-hidden` 只给 DM 自己看。说明见 `LetsPlay/docs/knowledge.md`。
- **默认 AI 与完整书 pack 不变**：战斗 AI 仍是 legacy；完整书 pack 仍是可选资产，托管 CI 不构建也不上传；只用 SRD 的玩家不需要额外步骤。
- 行为基线是 main `691dab84aca696a807449390fec8a1edd03b46cf`（PR #223 合并后）。该提交上 combat-sim 390、talkdnd 337、talkdnd-dev 45、AgentOrch 套件 676（19 skipped）个测试通过，`validate_kit.py --project-ready`、`check-leaks`、`check-letsplay` 退出码 0。发布提交只改三个 crate 的版本号与锁文件、本更新日志、章程和 `LetsPlay/README.md`，不含源码、测试或 CI 行为变更。
- 本任务不创建或推送 tag；合并后由 Master 在 main 上打 `v1.4.0` 并触发 release workflow。

### 已知限制

- **知识 API 依赖已构建索引**：书籍/冒险搜索需要 `index/structured.json`；未构建时为空结果加提示，不是错误。归档书正文摘录只在本机 CLI 输出，不进入 Git / Issue / PR / CI。
- **`--include-hidden` 是 DM 视图，不是玩家内容**：结果标 `visibility: dm`、`known: false`，不应直接贴给玩家或用于写选项；`dm-secrets.md` 永远不会成为输出源。
- **没有全局权威排序**：`authority` 只是来源标签，规则裁定仍以存档 `Rules/rulings*.md` 为准；不要把冒险事实当规则，也不要把原创当正典。
- **完整书 pack 不在普通包内**：托管 CI 不构建、不上传；没有 pack 时 5e SRD / 5.5e SRD 仍可完整游玩，FULL 会 fail closed。
- **默认战斗 AI 仍是 legacy**：与 v1.2.0 / v1.3.0 相同，Utility/Search 仍是库级 opt-in；完整书识别、空间数据与合成基准的 v1.2.0 限制未在本版改变。

## v1.3.0 — 2026-10-27

### 新功能

- **每存档自动化开关**（TASK-0111，PR #219）：`save-meta.yaml` 的 `settings.automation`（schema 9）给每个存档一组 DM 自动化默认值，并可按场景、遭遇两级 id 覆盖，生效顺序是 **遭遇 > 场景 > 存档默认**。固定六类：`resolution`、`combat`、`npc`、`player_choice`、`reaction`、`near_limit`；级别只有 `manual` / `assisted` / `auto`。章程默认是无选择的结算与战斗流程 `auto`，NPC 台词、玩家选择、玩家反应与接近上限提醒 `assisted`；`player_choice` / `reaction` 永不接受 `auto`。
- **`talkdnd settings automation` CLI**（PR #219）：`show` 显示存档默认与全部覆盖，并逐项标出每个值的来源（存档默认 / 场景 `<id>` / 遭遇 `<id>`）；`set` / `reset` 支持 `--scene` 或 `--encounter`，`reset all` 清空一层，`--reason` 必填；每次改动把旧值、新值、层级、时间和理由写进当前会话日志。`start` 摘要新增一行自动化生效值与覆盖数量。`settings` / `settings dice on|off` 保持不变。
- **存档 schema 8 → 9 自动迁移**（PR #219）：旧存档第一次被 `start`、`migrate` 或任何 `settings` 写入使用时，先把整份存档备份到 `Saves/_backups/<slot>-<stamp>-schema8`，再按章程默认补齐缺失类别，写入迁移记录（8 → 9）和一条点名备份的会话日志，并刷新完整性清单。已有 `settings.dice_display`、`settings.style` 与部分自动化值原样保留；写入失败时旧文件不动，重试仍会迁移；比 9 新的 schema 继续拒绝。
- **自动化文档**（PR #219）：新增玩家/DM 参考 `LetsPlay/docs/automation.md` 与开发者文档 `tools/talkdnd/docs/AUTOMATION.md`；`LetsPlay/AGENTS.md`、`LetsPlay/docs/layout.md`、`LetsPlay/docs/narration.md`、`docs/PLAN.md` 与本章程同步自动化开关的类别、层级、优先级、审计与迁移说明。

### 变更

- **存档结构升到 schema 9**：`save-meta.yaml` 增加 `settings.automation`（块版本 1）；这是 v1.3 唯一的存档结构变化，8 → 9 自动迁移。
- **默认值即章程原则**：旧存档迁移后写入章程默认，迁移前后的解释一致；`dice_display` / `style` 与已有自动化值不变。自动化开关只决定 DM 何时自己结算、何时先问、何时等待玩家，不改变战斗规则、骰子或战斗 AI。
- **四规则集与完整书 pack 不变**：5.5e FULL / 5e FULL / 5.5e SRD / 5e SRD 的选择、解锁与分层与 v1.2.0 相同；完整书 pack 仍是可选发布资产，托管 CI 不构建、不上传。

### 修复

- **自动化 id 读取只保留场景/遭遇元数据**（PR #219，commit `0ce1024`）：`settings automation` 在读取 `progress.yaml`、战斗状态与冒险 `combat/` 文件时改为类型化解析，只保留场景 id/名称、遭遇 id 与所属场景；描述、备注、日志、成员块、战斗者等其他字段一律忽略且不保留。新增回归测试验证这些内容不会出现在命令输出、审计日志、`save-meta.yaml` 或 `start` 摘要中；章程与两份自动化文档的读取范围表述同步校正。
- 本版没有其他玩家可见缺陷修复；自动化设置的非法类别、级别、id、重复键与空覆盖图仍按 fail-closed 拒绝，失败的 `set` / `reset` 不写 meta、不记日志。

### 更新说明 / 迁移

- **覆盖式更新**：下载 1.3.0 发布包，把包内 `TalkDND/LetsPlay/` 的内容覆盖到现有游戏文件夹，覆盖同名文件；存档目录原样保留。不要用旧包整个替换。
- **schema 8 → 9**：第一次 `start` / `migrate` / `settings` 写入时自动迁移；先整档备份到 `Saves/_backups/`，再写章程默认、迁移记录与日志。想回退就恢复该备份。`dice_display`、`style` 与已有自动化值保留；比 9 新的存档拒绝加载。
- **自动化开关可选**：不改也能玩，默认值见 `LetsPlay/docs/automation.md`；要改就在游戏文件夹运行 `bin/talkdnd settings automation ...`。玩家选择与反应永远不会被设为 `auto`。
- **默认 AI 与规则不变**：战斗 AI 仍是 legacy；Utility/Search 仍是库级 opt-in；战斗规则、骰子与四规则集分层没有变化。
- **完整书 pack 是可选资产**：与 v1.2.0 相同，普通发布包不含 PHB/DMG/MM 内容，托管 CI 不构建也不上传 full pack；只用 SRD 的玩家不需要额外步骤。
- 行为基线是 main `a61b8d038e5e08d2b047b8706f62d2a608de6985`（PR #219 合并后）。该提交上 combat-sim 390、talkdnd 322、talkdnd-dev 45、AgentOrch 套件 676（19 skipped）个测试通过，`validate_kit.py --project-ready`、`check-leaks`、`check-letsplay` 退出码 0。发布提交只改三个 crate 的版本号与锁文件、本更新日志、章程和 `LetsPlay/README.md`，不含源码、测试或 CI 行为变更。
- 本任务不创建或推送 tag；合并后由 Master 在 main 上打 `v1.3.0` 并触发 release workflow。

### 已知限制

- **自动化开关是桌规约定，不是引擎强制**：程序负责校验设置、解析优先级、拒绝非法值与记录审计；DM 是否按开关执行仍由 DM 手册约束，引擎不会替 DM 判断每一句叙述。
- **场景/遭遇覆盖需要已知 id**：只能引用存档当前场景、`combat/*.state.json` 或冒险 `combat/` 数据里的 id；临时编的场景/遭遇要先有元数据，未知 id 会被拒绝。
- **默认战斗 AI 仍是 legacy**：P8 的合成基准仍显示 Utility/Search 的团队战回退，v1.3 没有改变默认；改默认仍需真实或非木桩内容的质量门。
- **完整书 pack 不在普通包内**：托管 CI 不构建、不上传；没有 pack 时 5e SRD / 5.5e SRD 仍可完整游玩，FULL 会 fail closed。
- v1.2.0 记载的完整书识别、空间数据覆盖与合成基准限制未在本版改变，仍以 v1.2.0 小节为准。

## v1.2.0 — 2026-10-27

### 新功能

- **完整书内容包构建与发布打包**（TASK-0102，PR #203）：`combat-sim content pack build --edition <2014|2024> --book <phb|dmg|mm> --index <pdf2md-index> --out <dir>` 从本地 pdf2md 索引构建 `distribution: full` 的完整书 pack（规则章节、页码、章节结构与图片索引），`content pack release` 校验目录并生成确定性的 full-packs 清单。完整书 pack 是**可选发布资产**，不进入普通游戏包；托管 CI 不构建、不上传，由项目所有者从本地索引构建后另行上传。
- **完整书识别与解锁**（TASK-0103，PR #207）：`talkdnd library scan` 依据 pdf2md 前 16 页内容识别玩家自备 PHB/DMG/MM 的版次与书型，`talkdnd library choose` 处理歧义；FULL 存档只加载与已识别书匹配的 pack，缺包、未解锁或坏包会明确失败并指出缺什么，不会静默退回 SRD。识别按内容而非文件名或 PDF hash，程序不复制、上传或打印书正文。
- **四规则集**（TASK-0107，PR #209）：每个存档可选 **5.5e FULL / 5e FULL / 5.5e SRD / 5e SRD**（`5.5e-full` / `5e-full` / `5.5e-srd` / `5e-srd`）。`*-srd` 只加载该 edition 的 SRD 层；`*-full` 在 SRD 层之上加载已解锁的完整书 pack。旧值 `2014` / `2024` 继续可读并自动迁移为 `5e-srd` / `5.5e-srd`。
- **空间规则 P1–P5**（TASK-0086～0090，PR #204、#206、#208、#210、#211）：新增 additive 空间类型与存档状态、体积感知几何查询、footprint 感知移动边与 A* 寻路、飞行/垂直移动/坠落结算，并把统一空间内核接入引擎与 CLI（`combat-sim fly`、`combat-sim fall`）。显式带空间字段的存档走新内核；没有这些字段的旧存档继续得到原有 2D 结果。存档 schema 不变。
- **真实空间内容数据**（TASK-0094，PR #205）：为 2014 补入 7 个 hover、21 个 burrow 与 81 个结构化 AoE（sphere/cube/cylinder/cone/line），为 2024 补入 38 个 SRD 生物的 hover/burrow 覆盖与 6 个形状示例；缺口按 `docs/DATA.md` 记录。
- **战术 AI P6–P8（opt-in）**（TASK-0091/0092/0093，PR #212、#214、#215）：新增可解释的效用规划器与有界搜索规划器，搜索默认 2 层、top-K 8、384 节点、100 ms 软上限 / 300 ms 硬上限，并带效用→legacy 回退。**默认战斗 AI 仍是 legacy**：P8 质量门在合成基准上看到目标完成率改善（8/8 对 0/8），但团队战胜率回退（1/8 对 7/8），因此 Utility/Search 仅作为库 API 显式 opt-in，未改 CLI 默认。
- **搜索性能探测**（TASK-0095，PR #213）：记录搜索预算、节点数与耗时基线，后续 P7/P8 采用 1–2 层有界搜索而不是 MCTS。
- **AgentOrch 1.6.3**（TASK-0109，Issue #200，PR #201）：开发协作套件更新到 1.6.3，并完成 HD-10 冲突合并；内部流程变更，无玩家可见行为变化。

### 变更

- **规则集选择成为玩家选项**：`talkdnd new` / `start` 与错误提示改用四个玩家可选项；`2014` / `2024` 只作为 edition 标签与旧值保留。
- **FULL 是严格模式**：FULL 存档没有任何已解锁的对应 edition 完整书 pack 时，`start` 与 `content check` 失败并给出补 PDF/pack 的步骤，不回退 SRD。
- **默认 AI 不变**：CLI 与 `Ai::prepare` 继续使用 legacy heuristic；Utility/Search 只通过 `Ai::prepare_with(...)` / `prepare_with_search(...)` 显式启用。
- **发布资产拆分**：普通 `talkdnd-letsplay-*` 包仍只含程序、文档和 SRD 内容；完整书 pack 单独发布，托管 CI 不构建也不上传。

### 修复

- **战术 AI 撤退失败回退 legacy**（PR #212）：显式启用 Utility 时，撤退候选若无法执行会回到 legacy 路径，不会卡住回合。
- **书识别歧义不猜测**（PR #207）：内容同时匹配多本书或信号不足时不解锁任何 pack，必须由玩家用 `library choose` 明确选择；SRD 来源永不视为完整书。
- 本版没有其他玩家可见缺陷修复；新增边界均按 fail-closed 处理。

### 更新说明 / 迁移

- **覆盖式更新**：下载 1.2.0 发布包，把包内 `TalkDND/LetsPlay/` 的内容覆盖到现有游戏文件夹，覆盖同名文件；存档目录原样保留。不要用旧包整个替换。
- **规则集迁移**：存档 schema 仍为 8，无结构迁移；旧 `ruleset: "2014"` / `"2024"` 在下一次写 manifest 时分别迁移为 `5e-srd` / `5.5e-srd`，只改 `ruleset` 行并保留其他字段与注释。原先依赖完整书内容的旧档需要把 `ruleset` 重选为 `5e-full` / `5.5e-full`，并解锁对应 edition 的 full pack。
- **完整书 pack 是可选资产**：普通发布包不含 PHB/DMG/MM 内容，托管 CI 不构建也不上传 full pack。需要完整书内容时，把所有者另行提供的 full pack 解压到 `Rules/packs/`，把你自己的匹配 PDF 放进 `Rules/<edition>/` 的书文件夹，再运行 `bin/talkdnd library scan`（识别流程见 `tools/talkdnd/docs/BOOKS.md`）。只用 SRD 的玩家不需要任何额外步骤。
- **AI 无需设置**：默认仍是 legacy；Utility/Search 是库级 opt-in，不改变现有命令与存档。
- `pdf2md` 仍为 0.6.0；不需要重转已有书。
- 行为基线是 main `abc006b2a949423c751a723efc86cd8105eba8c2`（PR #215 合并后）。该提交上 combat-sim 390、talkdnd 310、talkdnd-dev 45、AgentOrch 套件 676 个测试通过，`validate_kit.py --project-ready`、`check-leaks`、`check-letsplay` 退出码 0。发布提交只改三个 crate 的版本号与锁文件、本更新日志、章程和 `LetsPlay/README.md`，不含源码、测试或 CI 行为变更。
- 本任务不创建或推送 tag；合并后由 Master 在 main 上打 `v1.2.0` 并触发 release workflow。

### 已知限制

- **AI 默认仍是 legacy**：P8 的合成基准不能证明 Utility/Search 在真实内容上不回归；在团队战中 Utility 1/8、Search 1/8，而 legacy 7/8。未来若要改默认，需先在真实或非木桩遭遇中满足质量门（目标完成率不降、团队胜率/终局 HP 不低于 legacy、party-only fallback ≤ 10%、P95 ≤ 300 ms 等）。
- **完整书解锁依赖本地 PDF**：只有提供匹配 PDF 并通过内容识别后才解锁；歧义或未知内容需要 `library choose`。识别不校验 PDF hash，不同扫描件也可识别。
- **完整书 pack 不在普通包内**：托管 CI 不构建、不上传；没有 pack 时 5e SRD / 5.5e SRD 仍可完整游玩，FULL 会 fail closed。
- **空间数据仍有缺口**：2014 的 wall 类 line 法术尚未映射；`AreaSpec` 的 cylinder 只有半径没有高度；2024 完整怪物包尚未用新生成器重生成；真实 SRD 的 shape/hover/burrow 覆盖不代表每个生物或法术都已覆盖。
- **空间与 AI 基准使用合成数据**：10 个空间回归与 3 个 AI 场景是通用 fixture，不是真实战役胜率或全量 SRD 覆盖证明。

## v1.1.0 — 2026-10-27

### 新功能

- **内容包基座**（TASK-0098，PR #188）：新增 ContentPack v1，带 pack 元数据、可选索引、FNV-1a 64 完整性 hash 与 schema 版本；`content pack list/show/verify` 可查看、校验与运行内容检查。旧的 YAML/JSON/Markdown 内容与旧存档继续按原路径加载。
- **通用领域实体**（TASK-0104，PR #192）：item、class、subclass、species、background、feat、rule-section、table 八类实体可写入 pack 并按 id/name 检索；pack 索引可引用这些类型。
- **SRD 5.1 / 5.2.1 全量内容**（TASK-0099，PR #193）：2014 八个 pack（334 怪物、319 法术、12 职业 + 12 子职 + 407 特性 + 12 等级表、9 种族 + 4 亚种 + 38 天赋、1 背景、1 专长、599 物品、39 规则章节）；2024 七个 pack（341 怪物、339 法术、12 职业 + 12 子职 + 232 特性 + 12 等级表、9 物种 + 24 亚种 + 67 天赋、4 背景、17 专长、457 物品含 14 毒素）。内置后不再需要 SRD PDF 才能检索/使用 SRD。
- **2024 规则章节**（TASK-0106，PR #195）：从本地 pdf2md 输出抽取 Playing the Game、Character Creation、Rules Glossary、Gameplay Toolbox 四章，生成 213 节 prose pack。
- **空间规则矩阵与契约**（TASK-0085，PR #197）：冻结 2014/2024 的距离、移动成本、占位、掩护、AoE、飞行/坠落与机会攻击语义，作为 P1–P5 的接口基线。
- **CLI**：`content import-srd-pack`、`content import-srd-prose`、`content pack list/show/verify`。

### 变更

- **pack 先加载、普通内容后加载**：手写 YAML/JSON 与旧 `srd-*.yaml` 仍按 id 覆盖 pack；2014 引擎的自动化攻击/法术字段不变。
- **分发说明**：`docs/PROJECT-CHARTER.md` 与 `docs/PLAN.md` 改为 SRD 内容包随程序分发；玩家不再必须自备 SRD PDF。
- **发布包变大**：新增约 9.9 MB 内容（两版 SRD pack 与 2024 prose），随 `LetsPlay/` 一起打包。

### 修复

无（本版是内容基座，不含缺陷修复）。

### 更新说明 / 迁移

- **覆盖式更新**：下载 1.1.0 发布包，把包内 `TalkDND/LetsPlay/` 的内容覆盖到现有游戏文件夹，覆盖同名文件；存档目录原样保留。不要用旧包整个替换。
- 无存档 schema 变更、无迁移：schema 仍为 8；旧 `ruleset: "2014"/"2024"` 继续有效。
- 内置内容按存档 `ruleset` 自动选层，不需要改 `campaign.yaml`。
- `pdf2md` 仍为 0.6.0；放入规则书 PDF 只用于书页图片/原文回退（v1.2 起支持完整书解锁）。
- 四规则集（5.5e FULL / 5e FULL / 5.5e SRD / 5e SRD）与完整 PHB/DMG/MM 内容在 1.2（#189、#190、#196）。
- 行为基线是 main `f34d523fd0af8c900e67a07ffc5b4cac0423569b`（PR #197 合并后）。该提交上 combat-sim 235、talkdnd 279、talkdnd-dev 45 个测试通过，`validate_kit.py`、`check-leaks`、`check-letsplay` 退出码 0。发布提交只改三个 crate 的版本号与锁文件、本更新日志、章程和 `LetsPlay/README.md`，不含行为源码变更。

### 已知限制

- SRD 是精简版：职业引言、2024 完整版挤压条款等不在 SRD 文本中；FULL 与 SRD 的差异要等 1.2 的完整书 pack。
- 2024 规则章节依赖 pdf2md 的标题结构；漏标题会缺节，章节/实体计数是可核对的审计线。
- 单次内容加载增加约 0.14–0.26 秒（release 构建）；两版内容合计约 9.9 MB。
- 同一存档仍只支持一个规则版本；四规则集选择在 1.2。
- Tiny 同格、生物掩护度数、zone 同区距离等空间细节已在契约中列为项目近似或待确认项。

## v1.0.3 — 2026-10-26

### 新功能

无（质量修复补丁）。

### 变更
- **`checkpoint restore` 对无法完整备份的存档先拒绝**（#156）。整档备份只复制普通文件和目录；存档里若存在符号链接、套接字等特殊条目，恢复现在会在改动任何文件之前以退出码 1 拒绝并点名条目，而不是静默跳过该条目继续恢复。普通存档的恢复行为不变。

### 修复
- **同一秒内再次 `checkpoint restore` 不再复用上一次的整份备份**（#164）。备份目录名是 `<slot>-<秒级时间戳>-restore-<检查点 id>`，复制进已存在的目录时不会删掉目录里多出来的旧文件。同一秒对同一检查点再恢复一次，第二次备份会混进第一次备份里已经不该存在的文件；若这次在部分提交后回滚，回滚会把那些旧文件当成本次恢复前的存档并仍报告回滚成功。现在与检查点 id、迁移备份一样，名字已被占用时使用 `-2`、`-3`… 后缀，并且只往新建的空目录复制。命令用法不变：同一秒内的第二次恢复仍然执行，各自有一份完整备份。备份失败仍不改存档；回滚失败仍报出这次的备份位置。1.0.1 与 1.0.2 记载的「同一秒撞名」已知限制在本版修复，那两版的历史条目不改写。
- **恢复在提交完成后的失败会点名阶段、检查点与备份**（#160）。检查点覆盖文件已经替换后，若旧 schema 迁移、恢复日志追加或完整性清单重定基失败，此前只返回底层错误，操作者看不到是哪个检查点、恢复前整份备份在哪里，也不知道存档是否已经改变。现在这三处失败都会报出失败阶段、检查点 id、恢复前整份备份路径，并明确「当前存档可能已被替换或改变，未自动回滚」；成功路径与不自动反向回滚的语义不变。
- **回滚不再误删完整性锁**（#156）。恢复期间若另一条工具命令创建并持有 `.talkdnd.integrity.lock`，提交失败后的镜像回滚此前会把它当作备份之外的残留删除；随后的写者会新建锁文件，在原持有者仍持锁时拿到锁，完整性清单的互斥被破坏。回滚现在与 `.talkdnd.lock`、`.cache` 一样跳过该锁文件。确定性回归测试在备份后模拟持锁写者，断言回滚后第二个句柄的 `try_lock()` 仍返回 `WouldBlock`、释放后可获取。
- **清理扫描的单项错误不再被静默忽略**（#156）。`remove_extras` 此前用 `filter_map(|e| e.ok())` 丢弃目录迭代的单项错误，可能漏掉残留却报告回滚成功；现在逐项上报，调用方无法再把未验证的树称为「已回滚」。
- **收口 restore / migrate 的内联完整性清单写并发缺口**（#154）。TASK-0075 给完整性清单的读-改-写加了专用锁之后，还剩两处内联写不经锁：`checkpoint restore` 末尾的清单重定基（读清单 → 拍快照 → 写对账基准 → 存回）和存档迁移收尾的 `carry_dirty_flags`（把手改同伴的旧指纹从 `NPCs/` 搬到 `Characters/`）。并发进程若在两处的读与存之间提交，其指纹会被旧清单覆盖——restore 会把检查点里的陈旧指纹写回去，被并发命令刚改过的文件从此一直被误报成「工具以外改动」。现在这两段都在同一把 `.talkdnd.integrity.lock` 内完成并在锁内重新读清单；锁顺序固定为先检查点锁 `.talkdnd.lock`、后完整性锁，全仓库无反向顺序，迁移内部的多次清单写逐次串行不嵌套，不会死锁。指纹算法、清单 schema、`check` 的文案与退出码、「脏文件永不洗白」语义均不变；新增确定性回归测试在修复前代码上可复现丢指纹。`LetsPlay/docs/table-integrity.md` 的已知限制相应更新为已收口。1.0.2 记载的「restore / migrate 清单写不经锁」在本版修复，该版的历史条目不改写。

### 更新说明 / 迁移
- **覆盖式更新**：下载 1.0.3 发布包，把包内 `TalkDND/LetsPlay/` 的内容覆盖到现有游戏文件夹，覆盖同名文件；存档目录原样保留。不要用旧包整个替换。
- 无存档 schema 变更、无迁移：schema 仍为 8，更新后直接可玩。
- pdf2md 仍为 0.6.0，不重转已转换的书；两个程序（combat-sim、talkdnd）随发布包更新。
- 1.0.3 的行为基线是 main `b45b749`（含 PR #154、#158、#160、#164）。该提交上 combat-sim 208、talkdnd 279、talkdnd-dev 45 个测试，`validate_kit.py`、`check-leaks`、`check-letsplay` 退出码 0。发布提交只改三个 crate 的版本号、本更新日志和章程，不含行为源码变更。PR #161 只稳定并发清单测试的时序，没有玩家可见变化。

### 已知限制

- `checkpoint restore` 需要完整的整档备份，因此含符号链接或其他特殊文件的存档会被明确拒绝恢复（退出码 1）；先移除或改用普通文件再恢复。
- 两个进程真的同时写同一个受保护文件时，后提交的一方仍会被保守地报成「工具以外改动」；这是「脏文件永不洗白」的设计取舍，按日志确认后用 `integrity accept --reason` 处理。
- 检查点不覆盖 memory/entities/relations/world-time、会话日志与 DM 工作文件，restore 不会回退这些内容（契约 §4.1 的冻结设计）。

## v1.0.2 — 2026-10-25

### 新功能

无（质量修复补丁）。

### 变更

无（本版只包含两处缺陷修复；命令行为与存档结构不变）。

### 修复
- **修复并发写入丢失完整性指纹导致的存档误报**（#151）。两个 `talkdnd` / `combat-sim` 进程交错更新同一存档的 `integrity.yaml` 时，后写者会用自己加锁前读到的旧清单覆盖先写者刚记录的指纹，而「脏文件永不洗白」让这条误报一直挂着。现在每次清单读-改-写（工具写入后的指纹记录、`check`/`start` 的对账基准写回、`integrity accept`、旧存档首次建基准）都在存档目录的专用锁文件 `.talkdnd.integrity.lock` 内完成，并在锁内重新读取清单；锁随进程退出由操作系统释放，没有陈旧锁，锁文件本身不纳入指纹。指纹算法、清单 schema、`check` 的退出码与文案都不变。已知限制：`checkpoint restore` 末尾与迁移流程里个别内联清单写仍不经锁（见 `LetsPlay/docs/table-integrity.md`）。
- **`checkpoint restore` 的回滚改为整档镜像**（#150）。提交阶段部分替换后失败进入回滚时，此前只把恢复前整份备份复制回存档：若快照时存在、恢复前已被删除的覆盖文件在提交阶段被重新创建，回滚不会清掉它（暂存重建的目录同理），却仍报告「已回滚到恢复前状态」。现在回滚会删除备份中不存在的残留文件与目录（锁文件与 `.cache` 等被特意排除的运行时数据除外），只有整个存档树确认一致才报告回滚成功；暂存中止路径同样清掉暂存创建的目录，残留删不掉时逐条如实报告。

### 更新说明 / 迁移
- **覆盖式更新**：下载 1.0.2 发布包，把包内 `TalkDND/LetsPlay/` 的内容覆盖到现有游戏文件夹，覆盖同名文件；存档目录原样保留。不要用旧包整个替换。
- 无存档 schema 变更、无迁移：schema 仍为 8，更新后直接可玩。
- pdf2md 仍为 0.6.0，不重转已转换的书；两个程序（combat-sim、talkdnd）随发布包更新。
- 1.0.2 包含 PR #150（TASK-0074）与 PR #151（TASK-0075）两处修复；两者在各自 head 的 CI 全绿，合并后在 main 重跑全部测试与检查（combat-sim 208、talkdnd 271、talkdnd-dev 45 个测试，`validate_kit.py`、`check-leaks`、`check-letsplay` 退出码 0）。

### 已知限制
- `checkpoint restore` 末尾与 `talkdnd migrate` 的内联清单写不经过 `.talkdnd.integrity.lock`；restore 自身由 `.talkdnd.lock` 串行化，但与其他进程的清单写仍可能交错（TASK-0075 范围外，留待后续任务）。
- 两个进程真的同时写同一个受保护文件时，后提交的一方会被保守地报成「工具以外改动」；这是「脏文件永不洗白」的设计取舍，按日志确认后用 `integrity accept --reason` 处理。
- 沿用 1.0.1 的已知限制：检查点整份备份目录名带秒级时间戳，同一秒内对同一检查点 restore 两次会撞名；检查点不覆盖 memory/entities/relations/world-time、会话日志与 DM 工作文件。

## v1.0.1 — 2026-10-25

### 新功能

无（质量修复补丁）。

### 变更
- **`talkdnd check` 新增契约 §3.4 跨引用审计**（#143）。无参数的 `check` 按冻结契约检查四类问题，各以一行 `cross-ref:` 前缀报出：`relations.yaml` 里指向不存在实体的悬空端点（按 id 精确比较，每个端点一行并带关系 id）、全台账内冲突的实体名/别名（大小写不敏感，含「名字等于自己的别名」）、世界时间中 `status: pending` 且 `due` 等于今天的事件（世界时间未启用时附带明确说明）、不可用的检查点（manifest 缺失或损坏、副本校验失败，与 `checkpoint list` 的 `problem` 口径一致）。全部是警告不是错误：`check` 仍退出 0，完整性语义不变；`start` 的 DM 警告节可能显示这些警告。只有跨引用警告、没有其他问题时，`check` 不再打印 `integrity: OK`（与既有 deviation 警告的 clean 语义一致）。
- **读不了的 sidecar 不再中断检查**（#143）。某个数据文件（YAML 损坏、schema 更新）读不了时，转为一条点名文件与错误原因的警告，其余检查继续。

### 修复
- **`checkpoint restore` 不再虚报回滚成功**（#143）。提交失败后的回滚会验证结果：只有整份存档回滚确实成功才打印「已从 … 回滚到恢复前状态」；否则明确报告回滚失败、当前存档可能不完整，并给出恢复前整份备份的位置与提交、回滚两处错误。暂存或提交失败后的临时文件清理失败改为逐条列出，不再静默忽略。
- **`secret import` dry-run 预览说明如实化**（#143）。文档与预览输出写明它本来就是的行为：仅限 DM 的本地审阅清单，最多列出 20 条待确认词，不写 `secret-terms.yaml` 也不写会话日志，不得用于玩家可见材料。预览行为本身没有变化。

### 更新说明 / 迁移
- **覆盖式更新**：下载 1.0.1 发布包，把包内 `TalkDND/LetsPlay/` 的内容覆盖到现有游戏文件夹，覆盖同名文件；存档目录原样保留。不要用旧包整个替换。
- 无存档 schema 变更、无迁移：schema 仍为 8，更新后直接可玩。
- pdf2md 仍为 0.6.0，不重转已转换的书；两个程序（combat-sim、talkdnd）随发布包更新。
- v1.0.1 的内容是 #143 的质量修复（经 PR #146 合并），并经 #144 在真实 Windows 终端完成 9 个场景 / 90 个步骤的实机验证（0 失败、0 意外写入、0 数据泄漏）。发布提交只改版本号、CHANGELOG 与章程，不含行为源码变更；行为基线与已验证候选一致（候选 commit `140e081`，Windows ZIP SHA-256 `f39b11843c8cffd432d8502eb40e2bca34563a44c7384d0c598e47648ed71dcd`）。项目所有者 2026-10-25 决定接受版本号差异（行为基线已在 140e081 验证），不再为 1.0.1 重建并重跑 Windows 矩阵；若未来要求最终制品与候选逐字节一致，再在打标签前重建复测。

### 已知限制
- 检查点整份备份的目录名带秒级时间戳，同一秒内对同一检查点 restore 两次会撞名。这是 v1.0.0 就有的行为（#144 Windows 实机记录），不在 1.0.1 修复。
- 检查点不覆盖 memory/entities/relations/world-time、会话日志与 DM 工作文件，restore 不会回退这些内容（契约 §4.1 的冻结设计）。
- 跨引用警告可能包含 dm_only 实体的名字/别名与关系 id/类型，属 DM 视图输出，不得粘贴给玩家。

## v1.0.0 — 2026-10-25

### 新功能
- **检查点与快照恢复**（P01，#126）。`checkpoint snapshot|list|show|restore` 把恢复所需的机械状态与已揭示/已识别知识（progress、reveals、save-meta、original、identified、canon、house-rules，以及 Characters/NPCs/sheets/combat）打进 `checkpoints/<id>/`，manifest 里每个文件记 sha256；`snapshot diff <idA> <idB|current>` 输出两个时点之间的结构化差异。`restore` 必须加 `--yes`：恢复前先把当前存档整体备份；快照的 schema 比当前旧时按正常流程迁移（整档备份 + 会话日志一行），比当前新则拒绝；恢复后补一条会话日志并刷新完整性基线，`check` 保持干净。检查点保留最新 10 份，超出自动淘汰最旧的。检查点是 DM 本地恢复数据，不回退会话日志、`rolls.log`、dm-secrets/dm-plan 等 DM 工作文件。`start` 摘要显示最后检查点与较上次的变化。
- **冒险结构索引**（P07，#125）。`adventure index build|show|search` 为每本书生成 `index/structured.json`：只存标题、页码、锚点，从不输出正文；重建幂等，源文件未变时跳过并报告「索引已跳过（来源未变）」。
- **长期记忆与叙事风格**（P03，#132）。`memory add|list|remove` 记录长期事实与偏好（带 `source` 与标签）；玩家视图只含 player-confirmed，`--all` 是 DM 视图。`settings style show|set` 调整 narration/detail/pace/npc_voice/options，`set` 必须给 `--reason`，每次改动写会话日志。
- **实体与关系台账**（P04，#133）。`entity add|list|show|rename|retire` 登记 npc/location/faction/quest/item，支持别名；`relation add|list|end|show|context` 记录实体间关系，可按会话时点过滤（关系在 since_session 到 until_session 之间有效）、按 dm_only 过滤；`relation add` 对同一关系幂等；`entity add` 遇同名或同别名冲突一律拒绝并列出冲突项，不静默复用旧 id。
- **世界时间与预定事件**（P06，#139）。`time show|enable|disable|set|advance` 与 `time event add|list|done|skip`。默认关闭，关闭时 set/advance/event 写入被拒绝（show/list/enable 可用）；只有 `time set` / `time advance` 推进时钟；到期判定按标签精确相等；`dm_only` 事件默认隐藏。`start` 在启用时显示世界时间与今天到期的事件（只列玩家可见的）。
- **即兴 Oracle 与 dm-plan 模板**（P08，#140）。`oracle yes-no|event|meaning` 给 DM 即兴灵感：yes-no 只打印 `yes`/`no`，event 输出事件焦点短语，meaning 输出「短语（混乱 N）」。短语全部是本任务手写的原创内容，不来自任何书籍或随机表；三个子命令共用骰子引擎，隐藏的 `--seed` 可完整复现输出。Oracle 严格只读：不写任何存档文件。`original plan` 模板在「计划」「伏笔与回收」之外新增六个可选小节（当前局面、参与者目标、冲突、线索、可能行动、不介入后果）；已有 `dm-plan.md` 永不覆盖。
- **战斗质量加固**（#134、#135、#136、#137、#138）。非当前行动者的攻击默认拒绝（`--force` 显式 DM 覆盖）；战斗状态 JSON 纳入完整性清单；`combat-sim add` 在已存在遭遇中加入新战斗者；`talkdnd check` 支持工具熟练项检定（`check <who> tool:<name> --ability <属性>`）；`secret scan` / `secret import` 提供 DM 秘密词清单的只读覆盖率报告与显式批量导入，`start` 在 dm-secrets.md 有内容但零标记时预警。

### 变更
- 存档 schema 7 → **8**（只有 P03 的 `settings.style`，存进 save-meta）。首次 `start` 或相关写入遇到 schema 7 的存档，先整份备份到 `Saves/_backups/` 再迁移，重复运行不重复迁移。其余新数据都是带版本的 sidecar：version 1，文件缺失 = 功能未启用，高版本拒绝。
- integrity 清单覆盖 memory/entities/relations/world-time/checkpoints 与战斗状态文件（存在时才计入）。工具自己的写入成功后自动刷新基线；手改由 `check` 报告，可用 `integrity accept --reason` 记录。
- `start` 摘要新增：最后检查点、较上次的变化、关键记忆（玩家确认的固定事实）、启用时的世界时间；`check` 支持工具熟练项；命令面新增九个命令组（P00a，#124）；数据契约（P00，#122）与 sidecar 完整性（P00b，#123）同期落地。
- 三个程序版本统一为 **1.0.0**（combat-sim、talkdnd、talkdnd-dev）；pdf2md 仍为 0.6.0，不重转已转换的书。

### 修复
- 非当前行动者的攻击不再默认放行（#135）。
- 战斗状态写入失败不再推进完整性基线；之后的手改会被正常报告（#134）。
- 同名/同别名实体重复登记不再静默复用旧 id，改为拒绝并列出冲突（#133）。
- `time show` 与 `time event list` 的 dm_only 事件不再进入玩家视图，包括计数——`time show` 的总数与待办数都不把隐藏事件算进去（#139）。
- `combat-sim add` 不再重建遭遇，已有战斗者的 HP、资源、状态、先攻与遭遇日志全部保留（#137）。

### 更新说明 / 迁移
- **覆盖式更新**：下载 1.0.0 发布包，把包内 `TalkDND/LetsPlay/` 的内容覆盖到现有游戏文件夹，覆盖同名文件；存档目录原样保留。不要用旧包整个替换（会丢存档、规则书和冒险书）。
- 更新后第一次 `bin/talkdnd start` 会把 schema 7 的存档备份到 `Saves/_backups/` 再迁移到 8；重复运行不重复迁移。确认无误后可删除旧备份。
- 旧存档不需要任何新 sidecar：memory/entities/relations/world-time/checkpoints 都按需启用，文件不存在 = 功能未启用。检查点、实体、世界时间默认不改变现有战役的行为。
- pdf2md 不重转：已转换的书保持原样；两个程序（combat-sim、talkdnd）随发布包更新。
- **1.0.0 是第一个稳定版**，把原计划的 v0.12/v0.13/v0.14 三个切片收为一个里程碑（项目所有者 2026-10-25 决定，见 docs/PROJECT-CHARTER.md Decision Log）。

### 已知限制
- 检查点不覆盖 memory/entities/relations/world-time、会话日志与 DM 工作文件，restore 不会回退这些内容。
- 检查点 id 精确到秒，同一秒内打多份快照靠 `-2`/`-3` 后缀区分；按 id 排序不代表真实创建先后。restore 不回退会话日志、`rolls.log`、dm-secrets.md/dm-plan.md 等 DM 工作文件。
- 实体/关系不会自动出现在 `known` 或 `start` 摘要；`check` 不做跨引用全表扫描，引用校验发生在写入时。
- 世界时间不做历法算术（月长、闰年、标签先后都不处理）；极端大的已过天数下 f64 精度可能吞掉纯小时增量，此时 `time advance` 报告「已过天数未变化」且不改动存档；`start` 遇到损坏的 world-time.yaml 会静默省略该节；手改由 check 的完整性报告兜底（YAML 解析错误本身不另报）。
- 冒险索引只存标题/页码/锚点，不自动抽取实体或线索。
- Oracle 短语表是手写原创，程序无法自动证明「不含书籍文本」；`--seed` 仅供测试复现。
- `start` 的零标记预警只看 dm-secrets.md；dm-plan.md 不在 #131 的扫描范围内。

## v0.11.0 — 2026-10-24

### 新功能
- **游玩中修正书页**（#108）。`pdf2md fix --book "<书名>" --page N [--from 文件] [--reason "原因"]` 把核对过的一页 Markdown 写进该书的 `index/fixes/pNNNN.md`，首行记录 PDF 的 sha256；没有转换进程时立即重组，下一次 `adventure section` 读到的就是修正版。`--no-apply` 只存修正；覆盖旧修正前自动备份到 `fixes/backups/`。页号越界、该页尚未转换、输入为空都会拒绝。
- **书库收口：整本与分卷并存**（#109）。`talkdnd library merge <slug> [--dry-run]` 把 `<slug>-a`、`-b`、`-2`、`-part-2` 等分卷文件夹整体归档到 `.talkdnd/book-backups/merge-<slug>/`，从不删除；分卷的 `combat/` 只在整本没有时移入；存档里的旧路径重指向整本。`library tidy` / `start` 发现整本与分卷并存时会提示这条命令，不会自己搬。

### 变更
- **开发契约与检查清单对齐代码**（#105）。`AGENTS.md` 与 `README.md` 现在写明玩家运行 `combat-sim` 与 `talkdnd` 两个程序；`fetch-binary` / `install-local` 装两个制品、做两次构建；补上 `check-leaks`、`edition: github` 禁止 `orchestrator.py init`、仓库地图、存档 schema/版本和 CI 检查入口；README 开发检查补齐 `tools/talkdnd`、kit unittest、pdf2md pytest、cargo deny、yamllint 与单测过滤。
- **pdf2md 游玩中修正流程**（#108）。`LetsPlay/docs/pdf2md.md` 新增「游玩中修正」；`LetsPlay/AGENTS.md` 在原有行内补一句，仍为 150 行。
- **开发命令说明**（#105）。新增 `tools/talkdnd-dev/README.md`，列出六个子命令、用法与退出码。

### 修复
- 修正 `AGENTS.md` / `README.md` 把玩家程序只写成一个 `combat-sim`、以及 `install-local` 只构建一个 crate 的错误描述（#105）。

### 更新说明 / 迁移
- 覆盖式更新：下载新发布包，解压到临时位置，把包内 `TalkDND/` 的内容复制到现有游戏文件夹，覆盖同名文件；存档目录原样保留。
- 无存档 schema 变化，`start` 不需要迁移。
- pdf2md 的 VERSION 仍是 0.6.0：`fix` 只是新增命令，不改变提取格式，升级不会重转已转换的书。
- 书库里有整本与分卷并存时，`bin/talkdnd start` 会提示 `bin/talkdnd library merge <slug>`；运行前先确认整本 PDF 完整。旧分卷不会被删除。
- 游玩中修正的页保存在该书 `index/fixes/`，只在本机，不入库；PDF 换 hash 后旧修正自动失效。

### 已知限制
- 不会自动判断两份不同文件名的 PDF 是同一本书；`library merge` 只处理整本 + 分卷的命名结构，且需要显式运行。
- `pdf2md fix` 需要该页已经转换；未转换的页先 `pdf2md run --book … --pages …`。

## v0.10.0 — 2026-10-23

### 新功能
- **书库统一标准：一本书一个文件夹**（#103）。冒险书放在 `Adventures/<slug>/`，里面是原始 PDF、pdf2md 转换结果 `index/` 和战斗数据 `combat/`；规则书放在 `Rules/<版本>/<slug>/`，里面是 PDF 和 `index/`。程序数据 `Rules/chargen/`、`Rules/combat/`、`Rules/defaults/`、`Rules/rulings*.md` 不是书，留在原处。
- **slug 规则固定、可复现**（`talkdnd` 与 pdf2md 共用）：取 PDF 文件名（不含 `.pdf`），ASCII 字母和数字转小写保留；撇号 `'`、`’` 去掉；其余每一段连续字符变成一个 `-`；去掉首尾的 `-`。例：`Storm King's Thunder` → `storm-kings-thunder`，`SRD_CC_v5.2.1` → `srd-cc-v5-2-1`。书名里没有任何 ASCII 字母或数字时，用 `book-` 加 8 位十六进制哈希（FNV-1a 32 位）。详见 `LetsPlay/docs/layout.md`「书库」。
- **自动整理书库**：每次 `bin/talkdnd start` 先整理一次；也可以手动运行新命令 `bin/talkdnd library tidy`（加 `--dry-run` 只报告、不改动）。
  - 直接丢在 `Adventures/`、`Rules/2014/`、`Rules/2024/` 下的 PDF，以及放在名字不对的文件夹里的 PDF，连同旧版转换结果 `.md/<书名>/`，移进 `<slug>/` 和 `<slug>/index/`。名字不对、但里面已有 `combat/` 的整本书文件夹整体改名。
  - 每一处移动都在输出里报告（「书库整理：已移动 A → B」），并记进 `.talkdnd/library-moves.yaml`，存档里引用旧路径的地方随之改写。
  - 不知道版本的规则书（放在 `Rules/` 顶层或其他子目录）只提示放进 `Rules/2014/` 或 `Rules/2024/`，不移动。
  - 从不删除书文件；目标位置已有同名文件时两份都保留并提示手动处理。可以重复运行，第二次不会再有改动。pdf2md 正在后台转换时不整理，等它结束后再运行。
  - 手工放的 `.md` 文本不是标准格式，程序不读取，整理时会提示。
- 新建存档（`new`）和 `chargen set adventure` 会沿用已有的书文件夹（例如书名带不带 `The` 都认同一本），不会再为同一本书建第二个文件夹。多卷冒险（如 A/B 两册）按卷各自一个文件夹，查书时自动合并。

### 变更
- **pdf2md 0.6.0：只生成一份 Markdown**。转换结果只保留页码版 `<书名>.pages.md`（`<a id="pN"></a>` = PDF 第 N 页），不再生成去掉锚点的阅读版 `<书名>.md`（两份逐行相同，只差锚点行）。`index.md` 的「Read:」和 `index.json` 的 `book` 都指向页码版。PDF 在书文件夹里时输出到 `<slug>/index/`，还没整理的 PDF 仍输出到旧位置 `.md/<书名>/`。
- **升级不重转**：pdf2md 从 0.5.0 升级到 0.6.0 不重做任何分块，也不重新组装；只删除多余的阅读版、改写 `index.md`/`index.json` 的指向，并把 `manifest.json` 的版本记为 0.6.0。`talkdnd start` 整理书库时也会删除页码版旁多余的阅读版（先确认页码版存在且带页锚点），并报告删除了哪些文件、节省了多少字节。`pdf2md verify` 发现残留的阅读版会提示。
- 所有读取书的地方改用新结构，同时继续兼容旧结构 `.md/<书名>/`：`adventure section`/`search`、`known`、`handout`（登记表移到 `Adventures/<slug>/index/handouts.yaml`）、`data status`/`data import`（从页码版导入，自动去掉锚点行，导入结果与之前逐字节相同）、`start` 摘要的「规则来源」（列页码版）。
- combat-sim 加载冒险目录时跳过 pdf2md 输出目录 `index/`；书文件夹里有 `combat/` 时只读 `combat/`，没有 `combat/` 的书文件夹整个跳过。
- 存档 schema 升到 **7**。`talkdnd start` / `talkdnd migrate` 遇到 schema 6 的存档，先整份备份到 `Saves/_backups/`，再把存档文本文件里指向书的旧路径（散放的 PDF、`.md/<书名>/…`、书库整理移动过的路径）改成新路径，同步更新存档完整性指纹，并在会话日志记一行。以后每次 `start` 也会把新的书库移动同步到存档。
- **裁定文件不再“重复”**：`Rules/defaults/rulings*.md` 是随版本发布的出厂默认，每次更新覆盖，DM 不读也不改；`Rules/rulings*.md` 是本机副本，牌桌上只以它为准。`start` 同步时：副本缺失就复制；副本没改过（与上次复制的默认或任何历史出厂版本相同）就自动换成新默认；副本改过则保留，若默认也变了，提示你对照 `Rules/defaults/` 手动合并。以前没改过的旧副本也会被认出来并自动更新。
- 文档改为只要求放 PDF，不再建议手工转 Markdown：`LetsPlay/README.md`、`Adventures/README.md`、`Rules/2014/README.md`、`Rules/2024/README.md`、`AGENTS.md`、`docs/layout.md`（新增「书库」「裁定文件」两节）、`docs/pdf2md.md`、`docs/chargen.md`、`docs/handouts.md`、`docs/narration.md`、`docs/deviation.md`，以及 pdf2md、talkdnd、combat-sim 的 README。
- `talkdnd-dev check-leaks` 把书文件夹里的 pdf2md 输出（`index/` 下的 `*.pages.md`、`manifest.json`、`img/` 等）也当作不得入库的生成文件。
- 所有程序版本统一升到 0.10.0（talkdnd、combat-sim、talkdnd-dev）；pdf2md 升到 0.6.0。

### 修复
- 同一本书可能出现两个文件夹（存档建的冒险文件夹和 PDF 所在文件夹名字不同）的问题：新建存档和整理都沿用已有的书文件夹。
- 原有测试全部通过。新增测试覆盖：slug 规则、整理（dry-run 与实跑计划一致、散放 PDF 与旧 `.md/` 移入、带 `combat/` 的文件夹改名、未知版本只提示、手工 `.md` 只提示、重名两份都保留、幂等、阅读版删除并改写 `index.md`/`index.json`）、schema 6→7 迁移与之后的移动同步、旧结构仍可读、combat-sim 跳过书文件夹、裁定副本自动升级、pdf2md 0.6.0 输出位置和升级不重转。

### 更新说明 / 迁移
- **覆盖式更新**：下载新发布包，解压到临时位置，把包内 `TalkDND/` 文件夹里的全部内容复制到现在的游戏文件夹，覆盖同名文件。存档目录原样保留。不要把旧包的 `TalkDND/` 整个替换掉（会丢存档、规则书和冒险书）。
- 更新后第一次 `bin/talkdnd start` 会整理书库并报告每一处移动和删除的阅读版（及节省的字节），然后把存档迁移到 schema 7（先备份）。想先看会动什么，可以先运行 `bin/talkdnd library tidy --dry-run`。
- 已转好的书不会重新转换；后台 pdf2md 只做 0.6.0 的升级记录。
- 以前手工放的 Markdown 书（例如 `Adventures/<书名>.md`、`Rules/2024/<书名>-2024.md`）程序不再读取，整理时会提示；确认有对应 PDF 后可以删除。

### 已知限制
- pdf2md 正在后台转换时，`start` 跳过本次整理（输出里会说明），下次再整理。
- 名字里没有 ASCII 字母或数字的书，文件夹名是 `book-` 加哈希，不直观，但固定不变。
- 书库整理只看 PDF；只有手工 Markdown、没有 PDF 的书不会被移动。

## v0.9.0 — 2026-10-23

### 新功能
- **队友统一放在 `Characters/`**：存档里的全部队伍成员——玩家角色和 DM 操控的同伴——都放在 `Saves/<存档>/Characters/<名字>.md`，仍由 `sheets/<id>.yaml` 生成。以前同伴放在 `NPCs/`（不可游玩角色），和“队伍成员”的身份不符。
- **用数据区分玩家角色和同伴**：`sheets/<id>.yaml` 新增 `controller:` 字段，`player` 表示玩家角色，`dm` 表示 DM 操控的同伴。生成的角色卡在程序生成部分第一行显示「**操控**：玩家角色（player）」或「**操控**：DM 操控的同伴（companion）」。没有该字段的旧数据按位置和战斗块推断：还在 `NPCs/` 或 `kind: npc` 的算同伴，其余算玩家角色。
- **新命令名 `bin/talkdnd companion random|sheet`**：`companion sheet <草稿号> --name <名字>` 把同伴写到 `Characters/<id>.md`（`kind: npc`，`controller: dm`），并加进 party。旧命令 `bin/talkdnd npc random|sheet` 继续可用，会提示已改名，写入位置同样是 `Characters/`。同伴不能占用玩家角色的 id（会报错，请换名字）。
- `start` 摘要的「队伍」一节给每人标上［玩家角色］或［同伴（DM 操控）］；若有队友仍在 `NPCs/`，会给出警告。`bin/talkdnd known` 的队伍行写成「名字（id，玩家角色/同伴）：职业 等级…」。

### 变更
- 存档 schema 升到 **6**。`talkdnd start` / `talkdnd migrate` 遇到 schema 5 及以前的存档，会先整份备份到 `Saves/_backups/`，再做以下迁移：
  - 只移动队友：`NPCs/` 里被 `sheets/*.yaml` 的 `file:` 指向的角色卡，以及战斗块 `side: party`、在 `combat/campaign.yaml` party 名单或 `party-state.yaml` 里的角色卡，移到 `Characters/`。
  - `NPCs/_party.md`（同伴总览）移到 `Characters/_party.md`。总览里原来指向 `../Characters/` 的相对链接会改成同目录链接。
  - 剧情 NPC（没有战斗块，或战斗块不在队伍一方）留在 `NPCs/`。`NPCs/` 文件夹保留，可以为空。
  - `sheets/<id>.yaml` 只做文本级修改：改 `file:` 路径，并在下一行加 `controller:`，注释、未知字段和原有格式都保留。
  - 已经生成过的角色卡（含程序生成部分）加上「操控」一行，其余内容不变。
  - 完整性清单同步到新路径。迁移前就被手改过的文件，换到新路径后仍然标记，不会被迁移“洗白”。
  - 会话日志记一行「存档结构迁移 schema 5→6 …；队友移到 Characters/：…」。
  - 重复运行不会重复迁移。
- 重名处理：如果 `Characters/` 里已有同名文件，两份都保留，移过来的那份改名为 `<原名>-companion.md`（`_party.md` 则为 `_party-companion.md`），对应 `sheets` 的 `file:` 同步修改，迁移报告给出警告，请人工核对。
- `known` 的队伍列表改为列出 `Characters/` 里的所有角色卡，加上 party 名单里的成员。以前只列 `kind: pc`，所以用 `npc sheet` 生成的同伴（`kind: npc`）会被漏掉；`NPCs/` 里的剧情 NPC 不再算进队伍。
- 同伴角色卡抬头的「玩家」一栏从「DM（同伴 NPC）」改为「DM（同伴，DM 操控）」。
- `LetsPlay/AGENTS.md` 改用 `companion` 命令，开场前改读 `Characters/_party.md`。`docs/layout.md`、`chargen.md`、`narration.md`、`dice.md`、`combat.md`、`table-integrity.md`、`Saves/README.md`、示例存档（`example/save/`：同伴卡移进 `Characters/`，`NPCs/README.md` 说明只放剧情 NPC）和工具 README 同步更新。
- 所有程序版本统一升到 0.9.0（talkdnd、combat-sim、talkdnd-dev）。

### 修复
- `known` 漏列 `kind: npc` 同伴的问题（见上）。
- 原有测试全部通过。新增测试覆盖：schema 5→6 迁移（dry-run 不写文件；队友和 `_party.md` 移走、剧情 NPC 留下；`controller` 写入；内容不丢；完整性干净；备份；日志；幂等）、重名两份都保留、手改标记跟随到新路径、`companion sheet` 写到 `Characters/`、旧 `npc sheet` 仍可用并提示、同伴不能占用玩家角色 id、`known` 标明玩家角色/同伴。

### 更新说明 / 迁移
- **覆盖式更新**：下载新发布包，解压到临时位置，把包内 `TalkDND/` 文件夹里的全部内容复制到现在的游戏文件夹，覆盖同名文件。存档目录原样保留。不要把旧包的 `TalkDND/` 整个替换掉（会丢存档、规则书和冒险书）。
- 更新后第一次 `talkdnd start` 会生成 schema 5→6 的迁移备份，把队友移到 `Characters/`，并在输出和会话日志里列出移动了哪些文件。确认无误后可删除 `Saves/_backups/` 里的旧备份。
- 迁移后，同伴总览在 `Characters/_party.md`。DM 以后把新的剧情 NPC 写进 `NPCs/`，同伴一律放在 `Characters/`。
- 已写好的旧命令不用改：`npc random`、`npc sheet` 仍然可用。

### 已知限制
- 没有专门修改 `controller` 的命令。同伴改由玩家操控（或反过来）时，目前只能由 DM 编辑 `sheets/<id>.yaml` 的 `controller:`，再用 `talkdnd integrity accept --reason "…"` 记录。
- 判断 `NPCs/` 里的文件是不是队友，依据是 `sheets` 数据、party 名单、`party-state.yaml` 和战斗块的 `side: party`。如果一个剧情 NPC 也写成了 `side: party` 的战斗块（例如临时随队的向导），也会被当作队友移走。迁移报告会列出每个移动的文件，请核对。
- 从未由程序生成过的旧角色卡（没有程序生成部分）要等下一次 `talkdnd char` 写入时，才会显示「操控」一行；`sheets/<id>.yaml` 里的 `controller:` 在迁移时就已写好。
- 历史会话日志和旧的 `digest.md` 里提到的 `NPCs/...` 路径不会被改写（日志是历史记录）。`digest.md` 下次 `start` 时会重新生成。

## v0.8.0 — 2026-10-23

### 新功能
- **按场景读冒险书**：新增 `bin/talkdnd adventure section <章节|地点|关键词> [--list] [--reason "<原因>"]`。程序在本地转换好的冒险 Markdown（`Adventures/<slug>/.md/<书名>/<书名>.md`）里按 Markdown 标题切分，只打印标题匹配的那一节（含它的子标题），不再把整本书倒出来。`--list` 只列标题，不显示正文。章节是否“超前”按存档的冒险进度轨和当前章节判断：超出当前进度默认拒绝；确有必要时加 `--reason`，程序会打印该节并在会话日志记「超前阅读」。标为 DM-only 的小节同样要 `--reason`。没有本地 Markdown 时给出转换/设置冒险的提示。`adventure section` 的标题匹配也做了查询时归一化（大小写、引号、标点、连字、断行连字符），不修改源 Markdown。
- **冒险按页搜索**：新增 `bin/talkdnd adventure search "<词或短语>" [--limit 20]`（别名 `find`），在页码版 `<书名>.pages.md` 中逐行查找，每个命中带 `p.<PDF 页码>`；精确命中在前，行首容错命中标「（模糊）」。查询时归一化大小写、弯/直引号、撇号、标点、空白、连字（`ﬁ`→`fi`）和跨行连字符（`exam-` + `ple`→`example`），每行开头允许丢 1–4 个字符（扫描页边遮挡），因此 `known` 能命中 `..mown`。只读 Markdown，不重写书；`--limit 0` 不限条数。
- **pdf2md 开书体检与章节起点**：转换一本书时统计文字层字符数、0 字页、乱码率、扫描/数字版判断与书签数，给出 `text layer usable` / `OCR needed` 结论，写入 `manifest.json`、`index.json`，并在 `index.md` 的「Intake audit」「Chapter starts」两节展示；重复运行结果不变。CropBox 超出 MediaBox 的页会先复制单页并夹取副本的 CropBox 再读文字层，原 PDF 不动，不会仅因此误报 `OCR needed`。`pdf2md status` 与 `adventure search`/`section` 会显示简短结论。没有书签的书可用 `--chapter-open "<每章开头短语>"` 或 `PDF2MD_CHAPTER_OPEN` 识别章节起点，结果存进 intake 元数据；`pdf2md audit --chapter-open` 同样生效。命令示例：`uv run --project tools/pdf2md python -m pdf2md run --chapter-open "The Adventure Begins"`、`uv run --project tools/pdf2md python -m pdf2md audit --book "书名" --chapter-open "The Adventure Begins"`。
- **玩家已知清单 `bin/talkdnd known`**：汇总 `reveals.yaml` 的已揭示事实、`handouts.yaml` 已展示资料图、`identified.yaml` 已识别怪物/物品、已出场或隐藏面已揭示的原创内容、队伍角色卡基础信息、当前章节与地点。`bin/talkdnd scene "<地点>"` 把当前场景写进 `progress.yaml`、记日志并自动打印完整 `known`；`bin/talkdnd start` 的摘要里也带压缩版。
- **秘密词与防剧透检查**：
  - `bin/talkdnd secret add <词> [--chapter N] [--note "…"]`、`secret list`、`secret remove <词>`，手动秘密词只存在 `Saves/<存档>/secret-terms.yaml`（已 gitignore）。
  - 自动来源：`dm-secrets.md` 与 `dm-plan.md` 里的 `- term: X` / `[[X]]`、当前进度之后的章节标题、DM-only 小节的标题/`[[词]]`/连续大写英文专名、原创内容 `--hidden`。已出现在 `reveals.yaml` 里的词自动排除。
  - `bin/talkdnd guard "<草稿>"`（或 stdin / `-`）不区分大小写：英文按整词、中文按子串匹配，每个命中打印「剧透词：X（建议改写为玩家已知的说法；来源：…）」；有命中退出码 1，干净为 0。清单缓存在 `secret-terms.cache.json`，源文件变化后自动失效，检查很快。
- **怪物/物品名称遮蔽**：
  - 新增 `bin/talkdnd identify <东西> [--how check|reveal|lore] [--reason "…"]`，把识别记进 `Saves/<存档>/identified.yaml`；`bin/talkdnd identify --appearance <东西> "<描述>"` 可设置识别前对玩家使用的描述。
  - combat-sim 的 `status`、`log`、`simulate` 支持全局 `--player`：未识别怪物显示 appearance 或默认的「体型 + 类型」描述（如“一只大型野兽”），已识别的恢复真名，PC/同伴 NPC 永远显示真名。DM 视图不加 `--player`。
  - 存档位置从 `--campaign` 指向的 `<存档>/combat/campaign.yaml` 推导，也可用 `--save Saves/<存档>` 或环境变量 `TALKDND_SAVE` 指定。
- **原创内容隐藏面**：`bin/talkdnd original add … --hidden "<隐藏面>"`，隐藏面只写 `original.yaml`（DM-only），并进入 `guard` 的秘密词清单。`bin/talkdnd reveal add --original O-001 [--source "…"]` 记录隐藏面已揭示（自动加 `original:o-001` 标签；不写事实文本时自动生成一条揭示记录）。`bin/talkdnd original plan` 创建 `Saves/<存档>/dm-plan.md` 长期计划模板（只给 DM，已 gitignore）。`bin/talkdnd check` 会报告已登记隐藏面（或其 `[[词]]`）原样出现在会话日志里、却没有揭示记录的情况。
- **骰子显示开关**：`bin/talkdnd settings` 查看，`bin/talkdnd settings dice on|off` 切换；默认开，局中可改，每次改动写会话日志，`bin/talkdnd start` 显示当前设置。关闭后 DM 只叙述结果，不报骰值/DC/修正/HP 数字；所有骰子仍由程序掷并记录。
- **掷骰日志**：`Saves/<存档>/rolls.log` 追加记录 `talkdnd check`、`chargen roll`、起始金币、`npc random`、`level-up --hp roll`、`combat-sim roll`，以及 combat-sim 战斗状态命令（`attack`、`cast`、`use`、`save`、`check`、`damage`、`init`、`deathsave`、`rest` 等）中带骰式的行。只含骰式的行会写入，条件/叙述行不会，战斗 state 日志不变。`bin/talkdnd log rolls [--last N]` 随时查看。`combat-sim roll` 加 `--save` 或 `TALKDND_SAVE` 即写入同一份日志。
- **选项写法与防剧透文档**：新增 `LetsPlay/docs/option-writing.md`，给出“只从 `known` 出发、不报未公开 DC/做法、未发现内容不进选项、模糊情报保持模糊”的规则，以及三个改写自劫案式冒险的正误示例（只揭示机关被触发却报 DC、把未发现的暗门写进选项、拿粗略草图认定哪扇门有警报）。`LetsPlay/AGENTS.md` 压到 150 行并加入对应摘要；`docs/anti-spoiler.md`、`docs/dice.md`、`docs/combat.md`、`docs/deviation.md`、`docs/layout.md` 同步更新。

### 变更
- 存档 schema 升到 **5**：`save-meta.yaml` 新增 `settings: { dice_display: true }`。旧存档（schema 4 及以前）在 `talkdnd start` / `talkdnd migrate` 时先整份备份到 `Saves/_backups/`，再迁移、写会话日志；骰子显示默认为开，可随时切换。重复运行不会重复迁移。
- `original.yaml` 台账版本升到 **2**：新增可选 `hidden:` 字段。版本 1 的台账仍可直接读；迁移或下一次 `original` 写入时升到 2，旧条目 `hidden` 为空，不丢数据。
- `progress.yaml` 新增可选 `scene:` 字段（当前场景/地点），旧存档无需迁移。
- 所有程序版本统一升到 0.8.0（talkdnd、combat-sim、talkdnd-dev）。
- combat-sim 的 creature 数据新增可选 `appearance:` 字段（`deny_unknown_fields` 下仍兼容旧数据），并与 `base:` 继承合并。

### 修复
- 同一行被不同字体拆成多个 span 时，先按顺序拼接再分词、识别标题和统计词数，修复 `exam` + `ple` 被当成两个词、标题识别丢失的问题（fallback、figures、headings、rooms 共用 `textutil.line_text`）。
- pdf2md 把超出 MediaBox 的 CropBox 夹到 MediaBox 后再提取、OCR 和渲染整页图；单页读取或渲染失败不再中断整个分块。开书体检遇到同类页时复制单页、夹取副本的 CropBox 再读文字层，原 PDF 不变。`cropbox-clamped`、`page-fallback`、`page-error`、`render-failed` 写进 manifest 页条目，并计入 `pdf2md status` 的 `page fallback` 与 `pdf2md audit` 的 `fallback_pages`。
- pdf2md worker 锁改为操作系统文件锁（POSIX `flock`、Windows `msvcrt.locking`），锁文件同时记录 pid 与时间戳，不再有“先删后建”的空窗；活进程的锁不会被抢，死 pid 或超过 600 秒未更新的旧锁自动接管。释放前先写 `released: true`，Windows 上删除失败留下的文件也会被下次启动当作陈旧锁接管。
- `known` 与 `start` 摘要里的队伍行改为读取结构化角色卡的职业（不再显示 `?`），摘要中子项缩进显示。
- `guard` 的英文秘密词要求整词匹配（`Inn` 不再命中 `inner`），并去掉转换残留的 `_`/`*` 标记；单个英文单词的章节标题（如 `Wharf`）太泛，不再自动当作秘密词（DM-only 小节里的专名照常收集）。秘密词缓存版本升级，旧缓存自动失效。
- `adventure search` 先列出精确（归一化后）命中，再列出行首容错命中，后者标注「（模糊）」。
- combat-sim 玩家视图里多个同类未识别怪物带编号区分（如「一只中型野兽 #1」「#2」）。
- 建卡、战斗、迁移、校验、资料图和偏离度流程保持兼容（原有测试全部通过，并新增覆盖：guard 命中/干净/已揭示排除/stdin/退出码、名称遮蔽与识别、`known` 内容、超前阅读拒绝与 `--reason` 日志、骰子设置切换、schema 4→5 迁移、原创 `--hidden` 进入 guard 与日志泄漏检查、模糊搜索页码、intake/章节起点、CropBox 与坏页兜底、锁并发与接管）。

### 更新说明 / 迁移
- **覆盖式更新**：下载新发布包，解压到临时位置，把包内 `TalkDND/` 文件夹里的全部内容复制到现在的游戏文件夹，覆盖同名文件。存档目录原样保留。不要把旧包的 `TalkDND/` 整个替换掉（会丢存档、规则书和冒险书）。
- 更新后第一次 `talkdnd start` 会生成 schema 4→5 的迁移备份，并在会话日志写「存档结构迁移 schema 4→5 …；骰子显示默认开」。确认无误后可删除 `Saves/_backups/` 里的旧备份。
- 新文件 `identified.yaml`、`secret-terms.yaml`、`rolls.log`、`dm-plan.md` 都只在存档里按需创建，均已 gitignore；不要提交。
- 已经写好的旧命令不用改；`original add` 不带 `--hidden` 时行为与 0.7.0 相同。

### 已知限制
- `adventure section` 依赖本地转换后的 Markdown，并且只按 Markdown 标题切分；PDF 没转换、标题层级混乱或一本书有多个 `.md` 子目录时，可能找不到想要的小节。先看 `--list`，必要时查 `index.md` 或 PDF。
- `adventure search` 是逐行子串/前缀模糊匹配，不是语义检索；只查页码版，扫描页 OCR 把词认错时仍可能漏。命中多时用 `--limit`，`--limit 0` 会输出全部命中。
- 章节起点短语按“每页第一行开头”匹配，短语太常见会误把正文页当章节；先 `--list` 或看 `index.md` 的「Chapter starts」核对。CropBox 夹取只作用于转换/渲染和体检时的单页副本，原始 PDF 不会被修改。
- “超前章节”靠进度轨名称、章节编号和当前队伍等级推断；没有进度轨的自制冒险不会阻止任何章节，DM 仍要自觉按场景读。
- `guard` 是英文整词/中文子串提醒，不是语义判断；改写过的泄密说法可能漏掉，查到同名词也不一定是剧透。已揭示的词靠 `reveals.yaml` 排除，DM 忘了记录时仍会误报。
- 秘密词中的中文只从 `- term:`、`[[…]]`、章节标题和原文中的标记收集；不会自动从任意中文段落里猜专名。需要检查的中文词请显式标记。
- 名称遮蔽只覆盖 combat-sim 的 `status`/`log`/`simulate` 文本和 `--player` JSON；攻击、伤害等逐条命令的输出仍是 DM 视图。不要把 DM 视图直接投给玩家。
- 骰子显示关闭只是叙述约定，程序不会阻止 DM 说出数字；所有掷骰仍会记录在 `rolls.log`（战斗状态命令只记录带骰式的行），DM 不能以“关显示”为由跳过掷骰。
- `identified.yaml`、`secret-terms.yaml`、`rolls.log` 不在 `integrity.yaml` 的指纹清单里；它们是 DM 工具数据，手改不会触发存档校验警告。

## v0.7.0 — 2026-10-22

### 新功能
- **每个存档的「剧本偏离度」**：开新档时用一个档位和一个比例锁定 DM 可以离冒险书多远，之后不能修改（没有修改命令）。
  - `scope 0`：不偏离，只能补必要空白（给未命名 NPC 起名、对白措辞、场景描述）；补空白不算原创。
  - `scope 1`：可以加入原创遭遇、NPC、物品、地点；稀有度上限 `uncommon`。
  - `scope 2`：在 1 的基础上可以加入完整支线；稀有度上限 `rare`。
  - `ratio` 是每章原创内容占「原创 + 正典进度」的比例上限，整数 5–25%；scope 0 不设比例。
  - 开档示例：`bin/talkdnd new --ruleset 2014 --scope 2 --ratio 15`。交互终端不带参数时程序用中文询问；非交互环境默认 scope 0 并打印提示。scope 3 及以上会被明确拒绝。
- **原创内容台账 `bin/talkdnd original`**（只给 DM）：
  - `original add --type <encounter|npc|item|location|sidequest> --name "<名字>" [--rarity <common|uncommon|rare|very-rare|legendary>] [--note "<备注>"] [--hook player]`
  - `original list`：列出本档全部原创条目（编号 `O-001` 起）。
  - `original status`：显示档位、比例、允许类型、稀有度上限（档位与队伍等级取较低者）、当前章节、本章正典进度、本章原创数与占比、剩余可登记项、全战役总数与占比。
  - 规则：先登记再引入；物品类型必须给 `--rarity`；超类型、超稀有度或超预算都会拒绝，预算不足时提示**回到主线**。采用玩家钩子加 `--hook player`，同样算原创、占预算。
- **预算按章计算**：原创 + 1 <= floor(ratio% × (原创 + 1 + 本章正典数))。正典数取 `progress.yaml` 的 `xp_log` 条数 + `reveals.yaml` 的已揭示事实数；本章从最近一次 `level-up --milestone` 起算（含该条），没有里程碑时按全战役累计。全战役总数只展示，不作为拒绝依据。规则和示例见 `docs/deviation.md`。
- **`char item add` 来源检查**：规则数据里的武器、护甲、盾牌和常见装备直接通过；其他名称需要 `--canon`（DM 查过书）或 `--original O-xxx`（本档已登记的物品原创），否则拒绝并给出提示。原创标记只存在 `sheets/<id>.yaml`，不会出现在给玩家看的角色卡、资料图或摘要里。
- **`talkdnd check` 扩展**：报告 `save-meta.yaml`（含 `deviation:`）和 `original.yaml` 在工具以外被改、台账条目类型/稀有度超出 scope 或队伍等级上限、角色卡物品标了原创但台账没有对应条目；旧存档迁移继续保留原有的手改标记。
- **`talkdnd start` 摘要新增「剧本偏离度（只看自己）」**：档位、比例、允许类型、稀有度上限、当前章节、本章预算和全战役总数，方便开场前核对。

### 变更
- 存档 schema 升到 **4**：`save-meta.yaml` 新增 `deviation: { scope, ratio }`。`talkdnd start` / `talkdnd migrate` 会先把整份存档备份到 `Saves/_backups/`，再迁移并写会话日志；重复运行不会重复迁移。
- 完整性清单（`integrity.yaml`）现在也跟踪 `save-meta.yaml` 和 `original.yaml`；旧清单里没有这两个文件时，第一次工具写入会把它们纳入基线，不会误报。
- 所有程序版本统一升到 0.7.0（talkdnd、combat-sim、talkdnd-dev）。
- 文档：新增 `LetsPlay/docs/deviation.md`；`AGENTS.md` 增加「剧本偏离度（必须遵守）」；建卡文档、存档结构、校验文档同步更新。

### 修复
- 无行为修复；本版主要是新功能与文档。已有建卡、起始装备、背景装备、`char` 物品/装备、迁移和校验流程保持兼容（原有测试全部通过，并新增覆盖）。

### 更新说明 / 迁移
- **旧存档自动变成 scope 0**：升级后第一次 `talkdnd start`（或 `talkdnd migrate`）会给旧存档写 `deviation: { scope: 0, ratio: null }`，表示「不偏离」。旧存档不能登记原创；想要原创只能开新档。
- **覆盖式更新**：下载新发布包，解压到临时位置，把包内 `TalkDND/` 文件夹里的全部内容复制到现在的游戏文件夹，覆盖同名文件。存档目录原样保留，不需要手工改 `save-meta.yaml`。不要把旧包的 `TalkDND/` 整个替换掉（会丢存档、规则书和冒险书）。
- 更新后第一次运行会生成迁移备份；确认无误后可以删除 `Saves/_backups/` 里的旧备份。

### 已知限制
- 章节根据队伍最低等级和进度轨推断；自制冒险没有 `track` 时全部算「未分章」，预算按整场战役累计。
- 正典计数是记录条数（经验/里程碑 + 已揭示事实），不是剧情重要性；需要 DM 按正常流程记录，不能为了腾预算灌水。
- 名称来源检查只覆盖规则数据里的武器、护甲、盾牌和常见装备；魔法物品、书里特有装备需要 `--canon` 或登记为原创。
- 偏离度没有修改命令，这是有意为之；开档时务必先向玩家解释清楚再执行 `new`。
- 存档校验用于防手滑，不是防作弊的安全边界；`original.yaml`、`dm-secrets.md` 和摘要都只给 DM 看。

## v0.6.1 — 2026-10-22

### 修复
- **游戏文件夹可以放在任意位置、叫任意名字**：以前程序要求玩家保留 `TalkDND/LetsPlay` 这样的目录结构，或者必须在 `LetsPlay/` 里运行，否则找不到游戏文件夹。现在 `talkdnd` 按以下顺序找游戏文件夹，与当前目录和文件夹名字都无关：
  1. `--root <文件夹>`（相对路径按当前目录解析）；
  2. 环境变量 `TALKDND_ROOT`（不是游戏文件夹时直接报错）；
  3. 程序所在 `bin/` 的上一级（解压出来的包就是这种情况，从哪个目录运行都行）；
  4. 当前目录及其上级（开发仓库里的 `LetsPlay/` 子目录仍然支持）。
  游戏文件夹以根部新增的标记文件 `.talkdnd-root` 识别（旧的 `AGENTS.md` + `Saves/` 判断仍然有效）。路径里有空格或中文也没关系。
- **combat-sim 同样不依赖当前目录**：`--campaign`（或 `COMBAT_SIM_CAMPAIGN`）给的是相对路径、而当前目录下没有这个文件时，会到游戏文件夹（`TALKDND_ROOT`，或程序所在 `bin/` 的上一级）里找，所以 `bin/combat-sim --campaign Saves/<存档>/combat/campaign.yaml …` 在任何目录下都能用。存档清单里的库路径本来就是相对清单文件的，不受影响。
- pdf2md 总是在游戏文件夹里以 `uv run --project tools/pdf2md` 启动，不依赖当前目录（原本如此，本次核对确认）。

### 变更
- **发布包的顶层文件夹改名为 `TalkDND/`**（以前是 `LetsPlay/`，那是开发仓库里的目录名）。里面的内容是自包含的完整游戏文件夹，可以随意移动和改名。
- 发布流程新增冒烟测试：把刚打好的包解压后改名为带空格和中文的文件夹，从另一个目录运行 `talkdnd new`、`chargen status`、`start` 和 `combat-sim roll`，任何一步失败都不发布。
- 新增集成测试 `tools/talkdnd/tests/portable.rs`：把最小游戏文件夹复制到任意命名的临时目录，从别的目录运行建档、建卡、接档和战斗内容检查，并确认当前目录里不会写入任何东西。
- 文档：`AGENTS.md`、`docs/` 各篇、`Rules/defaults/` 裁定、各 README 的路径说明都改成“相对于游戏文件夹”，不再写死 `LetsPlay/`。README 的解压和更新步骤按新的包结构重写。

### 更新说明 / 迁移
- 已经在玩的：照常更新。下载新包，解压到临时位置，把 `TalkDND/` 文件夹**里面的全部内容**复制到你现在的游戏文件夹（即使它还叫 `LetsPlay`，或者被你改过名），覆盖同名文件。这样会带上新的 `.talkdnd-root` 标记文件。存档不需要迁移。
- 新玩家：解压到任意位置，文件夹随意改名，在里面启动 Agent 即可。
- 请不要删除游戏文件夹根部的 `.talkdnd-root`。

### 已知限制
- 如果把 `bin/` 里的程序单独复制到别处运行，程序就找不到游戏文件夹了，这时需要 `--root` 或 `TALKDND_ROOT`。
- 通过符号链接调用程序时，按链接指向的真实位置找 `bin/..`。
- combat-sim 不加 `--campaign` 时仍然不读取存档（与以前相同）；DM 手册里的命令都带 `--campaign`。
- Windows 包没有跑解压冒烟测试（只在 Linux、macOS 上跑）；Windows 上的路径查找由同一套代码和单元测试覆盖。

## v0.6.0 — 2026-10-22

### 新功能
- **覆盖式更新**：把新版发布包直接解压覆盖到旧的 `LetsPlay/` 文件夹即可更新。发布包里只有程序文件和说明，不含任何会覆盖用户数据的文件（存档、规则书和冒险书、本地导入 `local/`、`fixes/`、`handouts.yaml`、用户的 `Rules/rulings*.md`、`.talkdnd/` 都不在包里，打包时自动检查，命中即发布失败）。
- **存档结构版本与自动迁移**：每个存档有 `Saves/<存档>/save-meta.yaml`（结构版本、上次使用的程序版本、迁移记录）。当前结构版本为 3。`talkdnd start` 发现存档结构比程序旧时，先把整个存档备份到 `Saves/_backups/<存档>-<时间>-schema<N>/`，再依次迁移（1→2：Markdown 角色卡转为 `sheets/<id>.yaml` 结构化数据；2→3：写入 `save-meta.yaml`，给 `progress.yaml`、`reveals.yaml`、`party-state.yaml` 加版本字段），在会话日志写一行迁移记录，并更新完整性清单。迁移本身不会被当成手改，但迁移前已经被标为手改的文件仍然保持标记。重复运行不会重复迁移。存档结构比程序新时会报错，提示先更新程序。
- 新命令 `talkdnd migrate [--dry-run]`：手动预览或执行迁移。
- **本地导入数据版本**：`Rules/chargen/local/imported-<规则>.yaml` 记录导入器版本（当前为 2）；版本过旧或书有更新时，`start` 自动重新导入。新导入的子职业和背景数量比旧的少时（例如某本书的 Markdown 缺失或识别变差），旧文件保留为 `.bak` 并给出警告。
- **规则裁定不再被更新覆盖**：仓库自带的裁定移到 `Rules/defaults/rulings*.md`，你的 `Rules/rulings*.md` 不在发布包里。缺失时 `start` 从默认值复制；默认值有更新而你的文件改过时，只提示你去合并，不会覆盖。
- **旧版遗留文件清理**：发布包带 `LetsPlay/.talkdnd-files.txt`（随包文件清单和 sha256）。`start` 对比上一版的清单，把新版已删除、且你没改过的旧程序文件移到 `.talkdnd/obsolete/<时间>/`，不直接删除；改过的只提示。
- **发布说明由更新日志生成**：`talkdnd-dev release-notes <版本>` 输出 `CHANGELOG.md` 对应小节和下载说明，发布流程直接用它作为 Release 正文。
- `TALKDND_TIMING=1` 时 `talkdnd start` 在 stderr 输出各阶段耗时。
- 新增 `CHANGELOG.md`（本文件）和 `docs/versioning.md`（版本号规范：`0.0.x` 小修小补，`0.x` 功能增删或大改，`x.0` 大版本；各位逐位递增，不按十进制进位）。

### 变更
- **`talkdnd start` 提速**：战斗内容检查的结果缓存在 `Saves/<存档>/.cache/content-check.json`，以 combat-sim 程序和它读取的每个文件（大小+修改时间）为键，没变化就不再启动 combat-sim；去掉了每次启动都要跑的 `uv --version` 探测（直接启动 pdf2md，缺 uv 时报告“未启动”）；会话日志追加不再读取整个文件；每条命令只做一次完整性快照。
- 升级（`level-up`）后自动重算法术位、契约法术位、职业资源上限和施法攻击/DC，当前值按新上限截断；结构化角色卡同样适用。
- README 新增「更新到新版本」步骤。

### 修复
- **存档写入改为原子写**：进度、角色卡、建卡记录、已揭示信息、资料图登记、本地导入、队伍状态、完整性清单等都先写临时文件再替换，中途断电或崩溃不会留下半个文件。pdf2md 的状态文件写入也会先落盘再替换。
- 重新运行 `chargen sheet` 不再清空游戏中积累的数据（物品、备注、DM 备注、专长、语言、工具、战斗风格、钱币），只刷新建卡推导出的字段。
- 角色和 NPC 名字转换成文件名时统一做安全处理，id 只允许小写字母、数字和连字符，任何路径都不能跑出存档目录（例如 `../../evil`）。
- 等级是 -1、0、25 之类的异常值或生命骰面数为 0 时，不再崩溃，给出明确错误。
- 队伍短休先检查生命骰够不够，再扣除；不会扣到一半出错。
- `handout build` 时如果某张图找不到了，保留原登记和标注（标为 `missing`）并警告，不再丢掉。
- `pdf2md status` 遇到格式不对的清单时显示错误行，不再整体中止。
- `chargen set gold` 的提示改成真实存在的命令。
- 优势和劣势同时存在时一律抵消为普通掷骰（包括先攻），不再取决于先后顺序。
- 抗性和易伤按伤害类型合计后只计算一次（两次 1 点挥砍对抗性 = 1，而不是 0）。
- 手动 `heal` 会计入目标的“受到治疗”加成。
- `char damage` 把 HP 降到 0 时自动加上“昏迷”等濒死状态；治疗、死亡豁免掷出 20、长休、`combat-sim party set-hp` 回到 HP>0 时自动移除。
- 角色卡和完整性清单的版本号会被检查，比程序支持的新时报错并指出文件。

### 更新说明 / 迁移
- 先存档并退出正在运行的 talkdnd / combat-sim（Windows 上运行中的 `.exe` 不能被覆盖），再把新包解压到 `LetsPlay/` 的上一级目录并选择全部覆盖。不需要挑文件，也不需要先删旧版。
- 第一次 `talkdnd start` 会自动备份并迁移存档、按需重新导入本地书籍数据、复制缺失的默认裁定；输出里会说明做了什么。备份在 `Saves/_backups/`，确认没问题后可以自行删除。
- 如果你改过旧版的 `Rules/rulings*.md`：这些文件不会再被覆盖。新版默认裁定在 `Rules/defaults/`，`start` 提示时可自行对照合并。

### 已知限制
- 旧版遗留文件只能在 v0.6.0 之后的更新中识别（v0.6.0 之前的发布包没有文件清单）。
- 自动迁移只覆盖已知的旧结构；手改过的存档迁移后仍会被完整性检查标出，需要 DM 确认。
- 审阅中的以下问题本版未处理：暴击范围（19–20）、力竭的实际效果、场外检定不计状态、`charsheet` 重算 AC 时不考虑职业无甲防御和护甲熟练、`rest all` 跨队伍不是原子操作、`char set class` 不清理旧熟练和攻击、冒险章节数据写死在程序里、休息和死亡豁免的重复代码合并、pdf2md 锁接管的竞争问题。

## v0.5.0 — 2026-10-22

### 新功能
- **资料图（handout）**（#91）：把本地 pdf2md 转换出的冒险书图片（地图、信件、物品图）给玩家看。
  - 每本转换后的书一个登记表 `Adventures/…/.md/<书名>/handouts.yaml`（本地、gitignore），由 pdf2md 的 `index.json`（地图图注、插图、整页图）和 `img/` 生成。
  - **默认全部「仅城主」**，只有图注写明玩家版（Player Version）的地图自动标为玩家可见。
  - `talkdnd handout show <id|关键词> [--crop x,y,w,h] [--png]`：只导出玩家可见的图到 `Saves/<存档>/handouts/`，打印文件路径和 Markdown 图片行，同时写入已揭示账本和会话日志；城主图一律拒绝。
  - `handout list [--dm]`、`handout mark <id> --player|--dm [--crop …]`、`handout build`。登记了裁剪区域后只能导出这一块。
  - AGENTS.md 新增资料图规则（何时展示、绝不展示城主图、不同宿主的展示方式），新文档 `docs/handouts.md`。

### 修复
- **迁移后的 AC 叠加防御风格**（#91）：旧角色卡迁移时，原 AC（已含防御 +1）被当作无甲基础值，`set fighting-style defense` 又加了 1（19 → 20）。现在迁移会把原卡写到的护甲和盾牌变成已装备物品（能算出原 AC 时），AC 由物品计算；算不出来就保留原 AC 并标记 `ac_base_has_style`，不再重复加防御。

### 更新说明 / 迁移
- 已经手动加了护甲物品绕过此问题的存档不受影响，不需要改。
- 资料图需要冒险书已经用 pdf2md 转换过。

### 已知限制
- 程序无法判断图片内容；能否给玩家看完全靠城主判断，所以默认仅城主。
- 图注、区域来自 pdf2md 的启发式结果；整页图常带正文，多半要裁剪。裁剪只能是矩形。
- 原卡写了无法识别的护甲时，AC 固定为原值，直到用 `char … item add/equip` 加上真实护甲。

## v0.4.0 — 2026-10-22

### 新功能
- **角色卡字段对齐官方角色卡**（#89）：战斗风格（2014 职业特性 / 2024 专长）、背景特性/专长、工具、语言、背景装备与金币、职业起始装备（2014 装备组或掷金币，2024 方案 A/B/C）、专长、性格特点/理想/羁绊/缺点、阵营。`chargen set fighting-style | class-equipment | background-equipment | languages | tools | feats | traits | ideals | bonds | flaws | alignment`；装备和金币按数据自动发放并记账。
- **战斗风格效果进入 combat-sim**：巨武器战斗（2014 重骰 1–2 一次；2024 把 1–2 当 3；双手武器和可双手的多用武器）、防御（着甲 +1 AC）、对决（单手近战 +2 伤害）、箭术（远程攻击 +2 命中）。新增攻击字段 `reroll_damage_below`、`damage_die_min`。
- **结构化角色数据与 `talkdnd char` 命令**：`Saves/<存档>/sheets/<id>.yaml` 是唯一数据源，实时数值在 `combat/party-state.yaml`（与 combat-sim 共用），Markdown 角色卡由程序渲染。命令：伤害/治疗/临时 HP、资源与法术位使用/恢复、短休/长休与生命骰、状态、力竭、激励、死亡豁免、多币种金币、物品增删/装备/同调（AC 与攻击自动重算）、弹药、笔记、DM 备注、`set`、原子化 `batch`；每条一行输出，自动写日志并保持完整性清单干净。
- **完整规则书优先**：本地导入同时提取背景；`talkdnd start` 在本地数据缺失或过旧时自动导入，并把完整规则书列为首要规则来源（SRD 只兜底）；`data status` 显示规则来源。
- 新文档 `docs/character-data.md`；AGENTS.md 开新局流程 1–14 步、「角色卡只能用 `char` 命令改」。

### 更新说明 / 迁移
- 旧角色卡第一次用 `char` 命令时自动迁移为结构化数据，正文原样保留，数值不变。用 `char <角色> set …` 补缺的栏目（战斗风格、背景等）。

### 已知限制
- 背景导入是启发式的，2024 版部分背景会漏掉（OCR 质量差）。
- 保护、双武器等风格只记为备注，由 DM 处理；对决 +2 不检查副手。
- 占位装备项需要手动命名；怪物数据仍来自 SRD 导入。

## v0.3.0 — 2026-10-22

### 新功能
- **桌面诚信与防作弊**（#87）：AGENTS.md「桌面诚信」一节（场外指令、作弊、意图与结果、开局前约定的房规存进存档）；`docs/table-integrity.md`。
- **存档完整性清单**：`integrity.yaml` 记录 `progress.yaml`、角色卡、`combat/*.yaml`、`reveals.yaml`、`house-rules.md` 在每次程序写入后的指纹；`start`/`check` 提示被手改的文件；`talkdnd integrity status|accept --reason`。
- **`talkdnd check`（无参数）对账**：HP、金币、物品、XP 的变化与会话日志、`xp_log` 对账。
- **防剧透**：`docs/anti-spoiler.md`（信息纪律、按需阅读、回复前自检、说漏了怎么办）和已揭示账本 `talkdnd reveal add|list|check`；摘要显示最近揭示。

### 更新说明 / 迁移
- 旧存档第一次运行时自动建立完整性基线。

### 已知限制
- 完整性清单只能发现改动，不能阻止；对账依赖日志行格式。

## v0.2.0 — 2026-10-21

### 新功能
- **pdf2md 0.4.0 阅读版与分页版**（#75）：`<书>.md` 阅读版（无页锚点）和 `<书>.pages.md` 查页版；索引链接到分页版；阅读版漂移时校验失败；真正重转前先备份 `fixes/`。
- **pdf2md 0.4.1 数据块检查**（#78）：怪物数据块可疑处加 ⚠ 标记。
- **pdf2md 0.5.0 图片阶段**（#80）：从扫描页切出插图、整页图，`contact-sheet` 生成缩略图总览。

### 变更
- **移除可打印角色卡**（#81）：删除 `talkdnd sheet export`（PDF/HTML）和 `sheet blank`（#76 曾加入 v2 版式），依赖 krilla/lopdf/ttf-parser 一并去掉；DM 不再提供打印卡，`chargen sheet`（Markdown）保留。
- 文档：pdf2md 阅读版/分页版、数据块检查、图片阶段（#83）。

### 已知限制
- 图片阶段的插图切割是启发式的；扫描质量差的书效果有限。

## v0.1.7 — 2026-10-21

### 新功能
- **混合制成长**（#73）：事件给 XP、里程碑升级。`xp add [N] --category --reason [--difficulty] [--again]`，`xp_log` 记录、重复拒绝；2014 DMG / 2024 DMG 门槛与预算；XP 最多领先角色卡一级，超出部分记为暂扣；`level-up <角色|all> --milestone --reason`；`xp show` 显示金库劫案进度。

### 修复
- 只加载与战役规则一致的 `2014/`、`2024/` 子文件夹（#71），修复 2024 存档读到 2014 劫案数据导致的 95 个错误。

### 更新说明 / 迁移
- 旧 `progress.yaml` 原样可读（新字段默认为空）。

## v0.1.6 — 2026-10-21

### 新功能
- `talkdnd sheet export`：可填写的 A4 PDF/HTML 角色卡（#68）。（v0.2.0 已移除）

## v0.1.5 — 2026-10-21

### 修复
- combat-sim 加载器扫描（#67）：冒险目录有 `combat/` 时只加载它；跳过隐藏目录（`.md/`、`.git`）；目录里的非内容文件改为警告；带 `common/` 的嵌套库只通过 `library:` 加载。
- `start` 摘要每本书只列 `<书>.md` 和 `index.md`。

## v0.1.4 — 2026-10-21

### 新功能
- **XP、升级与战利品**（#63）：`xp add/show`、`level-up`（HP、熟练、生命骰、豁免、技能、命中自动更新，新特性与子职提示）、`loot add|spend|give|split|show`（多币种，个人钱袋与队伍公共池）。
- **SRD 5.1 批量导入与快速遭遇**（#61）：`combat-sim content import-srd`，生成 331 个怪物、302 个法术。
- **2014 PHB 子职导入**（#55、#59）：本地书中识别 28 个非 SRD 子职。
- **pdf2md 0.3.0**（#53）：校对规则、图片原位提取、地图与房间索引；冒险书缺口修复（#57）：OCR 补房间标题、朗读框转引用。
- **持久队伍状态**（#46）：`combat/party-state.yaml`、`combat-sim party show|rest|set-hp|sync`。
- **`talkdnd check` 检定**（#48）、建卡校验（等级、子职、护甲、法术数量、种族特性，#49）。

### 修复
- 规则修正（#44）：非本回合施法/使用只允许反应；短休花生命骰；长休结束专注、恢复一半生命骰；新增 `npc` 类型（同伴会做死亡豁免）。
- 生物死亡时结束自己的专注并移除他人专注造成的状态（#51）。

## v0.1.1 — 2026-10-21

### 新功能
- **talkdnd 游玩命令行**（#37）：`start` 接档摘要、`new`、可续接的 `chargen`（掷骰 6×4d6 去最低、记日志）、`npc random/sheet`、`checkpoint`、`log`、`options`。
- **精简 AGENTS.md 与玩家主导建卡**（#39）：每回合只做一个决定，玩家自己选。
- **建卡生成攻击、职业特性与资源；本地书籍数据导入**（#41）：`data status|import`。
- **pdf2md**（#18 起）：后台 PDF→Markdown，OCR、增量分块、审阅（#29）、标题修正（#22–#27）、审阅软门槛（#35）等。
- **2014 战斗数据**（#33）：SRD 守卫、活化盔甲、拟形怪，五个法术，`support` AI。
- **统一掷骰**（#15）：`combat-sim roll`，DM 掷骰规则；即兴叙事指引（#16）。

### 修复
- 测试偶发失败（#14）、Windows 路径（#30）、审阅召回率对行尾连字符（#31）。

## v0.1.0 — 2026-10-20

### 新功能
- 首个发布（#2、#4、#7、#8、#10）：`LetsPlay/` 游玩文件夹（DM 手册、战斗数据、规则裁定）和预编译 combat-sim；Linux x86_64 / Windows x86_64 / macOS arm64 三个平台包与 sha256；CI（fmt、clippy、三平台测试、cargo-deny、泄露检查、yamllint、链接检查）；项目章程。
- 发布包只含 git 跟踪的 `LetsPlay/` 文件；打包时拒绝 PDF、`dm-secrets.md`、存档和书籍内容。
