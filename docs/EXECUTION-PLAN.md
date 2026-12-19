# TalkDND Phase L 设计与实施规划（`v1.24.0`–`v1.26.0`）

> **最高优先级定位声明**：本文档承接已随 `v1.23.0`（PR `#587`、`#588`、`#589`，合并提交 `dcedec4`，tag `v1.23.0`）全部交付结项并归档至 [archive/V1.22-V1.23-EXECUTION-PLAN.md](archive/V1.22-V1.23-EXECUTION-PLAN.md) 的 Phase J0–K2，立足 **D&D 5e（2014 PHB/DMG/MM）与 5.5e（2024 PHB/DMG/MM）完整规则体系 + 最佳跑团体验 + AI DM 独特优势**，确立下一阶段 **Phase L（`L0 → L1 → L2 → L3`）** 的演进蓝图、数据契约、技术边界与门禁准则。所有工作严格服从 [AGENTS.md](../AGENTS.md) 与 [PROJECT-CHARTER.md](PROJECT-CHARTER.md)。
>
> - **当前基线**：`2026-12-19`，`v1.23.0`（`main` `dcedec4`，Release [v1.23.0](https://github.com/ctrlshiftaltdel/TalkDND/releases/tag/v1.23.0)）。
> - **阶段序列**：**J0–J2（✅ `v1.22.0`）→ K0–K2（✅ `v1.23.0`）→ L0（✅ 仓库清理与立项）→ L1（🎯 P0 · `v1.24.0` 实战战斗闭环）→ L2（⏳ P1 · `v1.25.0` 职业/专长/怪物生态/动态调平）→ L3（⏳ P2 · `v1.26.0` DMG 战役支柱/变形召唤/AI DM 导演系统）→ J3（⏸ 保持冻结，须所有者显式拍板）**。

---

## 一、实测现状基线（`v1.23.0`）

| 检查项 | 状态 | 实测详情 |
| --- | --- | --- |
| 工作区编译与静态检查 | PASS | `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo deny` 全过 |
| `cargo test --workspace --no-fail-fast` | PASS | **2,061 passed / 0 failed / 11 ignored**（129 suites，含 `no_prod_unwrap` 与双版 CLI 联动回归） |
| 隔离 Clean-Root 53-EU 验收 | PASS | **total=53, fails=0, not_run=0, S=95.4738**（已解锁 FULL 包验证 `A9-04`，见 [2026-12-19-v1-23-0-53eu-acceptance.md](decisions/2026-12-19-v1-23-0-53eu-acceptance.md)） |
| `combat-sim content check` | PASS | 双版 **0 error(s)**（2014: **4 warning**；2024: **6 warning**）；结构化法术 **2014: 145 / 2024: 150**（已封板） |
| 默认战斗 AI 与 `--release` 基准 | PASS | 默认 AI 为有界 `Search`（保留 `--ai utility|legacy` 与 `Search → Utility → LegacyHeuristic` 自动回退）；`phase_d1` `search_vs_legacy 62/96 (64.6%)`，`phase_k1` `search_vs_search 40/80 (50.0%)`；`--runs 2000` 耗时 `0.093s (21,542 runs/s)` |
| `pdf2md` pytest 与仓库卫生 | PASS | **101 passed**；`check-leaks`、`check-letsplay`、离线相对链接检查 `broken=0`；[LetsPlay/AGENTS.md](../LetsPlay/AGENTS.md) **150 行**；`tools/combat-sim/src` **0** 可写源码文件；最大生产 `.rs` 文件 [loader.rs](../tools/combat-sim/src/content/loader.rs) **1,752 行** |

---

## 二、架构红线、四件套门禁与刻意克制边界

### 2.1 核心红线

1. **Play Root 自包含与版权隔离**：`LetsPlay/` 独立可用，不引用外部路径；`LetsPlay/AGENTS.md` 严守 ≤ **150 行**；严禁将完整规则书 PDF/正文、冒险书、个人存档、`.local/`、`**/dm-secrets.md`、`**/dm-plan.md` 或 `full-*.pack.json` 提交到 Git、CI 日志或公开发布包。仓库内仅保留 SRD 5.1 / 5.2.1（CC-BY-4.0）或自创数据；本地解锁 FULL 包走既有 `full-*.pack.json` / `local/` 分层机制。
2. **双版严格隔离与数据驱动**：`2014`（`5e-*`）与 `2024`（`5.5e-*`）数据与规则严格隔离。引擎 Rust 源码禁止硬编码具体法术、怪物、专长、职业或战役名称；差异全部经 `rules.yaml`、`features.yaml`、`feats` / `masteries.yaml` 与能力原语（`triggers` / `modifiers` / `effects` / `PassiveAura`）表达。
3. **兼容性与轻量扩展原则**：`STATE_SCHEMA_VERSION` 保持 `1`（所有新增遭遇状态字段使用 `#[serde(default)]` 向后兼容）；优先采用独立版本化 YAML sidecar（如 `bastion.yaml`、`supplies.yaml` 扩展）并自动纳入 `integrity.yaml` 与 `checkpoint snapshot/restore`，避免无必要地抬升主存档 schema。
4. **AI DM 与玩家决定权铁律**：`step-ai` 等自动化执行入口**仅限非玩家控制单位**（敌方或 `controller: dm` 同伴）；对 PC 调用必须立即 fail-closed 拒绝（退出码 1）。战斗中遇到任何合法玩家反应窗口（`Shield` / `Counterspell` / `Uncanny Dodge` / `Deflect` / `OA` / `Ready`）必须立即暂停并保留待确认状态，绝不替玩家自动跳过或代选。
5. **工程健康度**：`tools/combat-sim/src` 编辑前 `chmod u+w`、验证后恢复 `chmod a-w`；未经所有者明确批准不新增第三方 crate（保持 `deny.toml` 与零额外依赖）；单生产文件保持 ≤ **2,500 行**（接近 2,000 行即主动拆子模块）；零生产 `.unwrap()`；绝不通过弱化、跳过或删除断言使检查通过。

### 2.2 功能 PR「四件套 + 文档零幻觉」完成门禁（强制）

1. **扣费前 fail-closed 断言**：所有新增动作、消耗品、特性或系统变更，必须在扣除动作/附赠/反应/法术位/物品/金币前完成合法性校验并拒绝非法请求，集成测试须显式断言失败前后状态字节/数值零改动。
2. **静态内容校验闭环**：任何新增 YAML/Pack Schema 字段或原语，必须同步补齐 `tools/combat-sim/src/content/check/` 静态校验规则及正负向单测。
3. **游玩文档与零幻觉核对**：任何改变 CLI 参数或 DM/玩家交互边界的 PR，必须同 PR 更新 `LetsPlay/docs/*.md`；引用到的每一个文件、符号、字段、测试计数与 PR 编号须逐字核实，严禁凭记忆编写。
4. **活章程同步**：同 PR 更新 [PROJECT-CHARTER.md](PROJECT-CHARTER.md) Decision Log（重要决策变化同步正文）。

### 2.3 刻意克制（Anti-Goals）与冻结边界

- **严禁重开批量法术波次**：结构化法术批量波次（`2014: 145 / 2024: 150`）已于 `v1.22.0` 正式封板；高阶幻术、复杂预言、大型传送与开放式法术继续由 `spell_catalog` + DM `M3` 裁定（仅在实战 Bug 暴露单个必需核心法术缺口时按需个案补修）。
- **不做默认强约束微观背包**：重量负重、容器体积、逐枚硬币重量保持为**可选规则**（默认关闭），避免将聊天跑团变成表格填报。
- **不引入图形界面或在线服务**：保持纯 CLI + 本地文本/Markdown 渲染，不与独立 `WebDND` 项目耦合。
- **Phase J3 继续严格冻结**：未经所有者显式批准，不得在 Phase L 中解锁或修改 **SQLite Phase F3**（YAML 仍为唯一写入真相）、**兼职 Schema-12 D 协议派生**、**Windows/macOS 模拟 POSIX ext4 元数据提交**、**`#264`** 或 **`#343`**。

---

## 三、Phase L0：仓库历史梳理与垃圾清理（✅ 已完成 · `2026-12-19`）

在进入功能开发前，已完成对仓库本地缓存、冗余追踪文件与过时过程文档的系统性清查与归档：

1. **本地无追踪垃圾清理（不影响任何游玩存档、本地规则书、`FULL pack` 与 `.venv`）**：
   - 清理过时 15 MB 代码图谱缓存目录 `tools/combat-sim/.codegraph/`。
   - 清理仓库顶层与子目录残留的 macOS `.DS_Store` 文件及 `LetsPlay/tools/pdf2md/{.pytest_cache,*/__pycache__}`。
2. **零入链与重复追踪文件清理（`git rm`）**：
   - 移除与根目录 `.gitignore`（L63–66）100% 重复的 `tools/combat-sim/.gitignore`。
   - 移除 10 份已被后续报告吸收、零入链的 `v1.9.0` 前期过程微记录与 `v1.12.1` 中间验收快照（累计约 197 KB，全部核心验收口径已由 [2026-12-01-cli-final-playability-audit.md](decisions/2026-12-01-cli-final-playability-audit.md) 与 [2026-12-02-cli-final-release-acceptance.md](decisions/2026-12-02-cli-final-release-acceptance.md) 保留）：
     `2026-12-01-cli-automation-precedence.md`、`2026-12-01-cli-travel-pace-first-slice.md`、`2026-12-02-cli-2014-long-cast.md`、`2026-12-02-cli-2014-shove-budget.md`、`2026-12-02-cli-2024-automation-live-combat.md`、`2026-12-02-cli-2024-grapple-shove.md`、`2026-12-02-cli-2024-party-continuity.md`、`2026-12-02-cli-linux-srd-edition-isolation.md`、`2026-12-02-cli-srd-healing-rest.md`、`2026-12-09-v1-12-1-53eu-acceptance.md`。
3. **过时说明修正与计划归档**：
   - 将原 `docs/EXECUTION-PLAN.md`（`v1.22.0`–`v1.23.0`）归档至 [archive/V1.22-V1.23-EXECUTION-PLAN.md](archive/V1.22-V1.23-EXECUTION-PLAN.md) 并更新 [archive/README.md](archive/README.md)。
   - 修正 [LetsPlay/Rules/combat/README.md](../LetsPlay/Rules/combat/README.md) 中失效的 `LetsPlay/Rules/packs/srd-5.1-spells.pack.json` 路径及过时的“2024 SRD 规则文本暂缺”描述。
4. **明确暂留项（排入 `L2.2` 收口退役）**：
   - [LetsPlay/Rules/combat/2014/srd/srd-monsters.yaml](../LetsPlay/Rules/combat/2014/srd/srd-monsters.yaml)（939 KB，331 条怪物）与 `srd-5.1-monsters.pack.json`（334 条）存在双份并行，且当前 `pack.json` 中 `speed.hover`/`burrow` 为 `0` 条，`spatial_flight.rs` 仍直接依赖 `srd-monsters.yaml` 测试 2014 `hover`/`burrow`。**严禁盲删**，将在 **`L2.2`** 补全 2014 pack/overlay 空间字段并迁移测试后再正式退役。

---

## 四、Phase L1（P0 · 目标版本 `v1.24.0`）：实战战斗体验闭环、战争迷雾地图与标准动作完整化

> **核心目标**：解决当前跑团中最直接影响“每轮速度、空间感与常用动作手感”的痛点，使一场 3–5 轮标准战斗的 CLI 交互步数与模型上下文 Token 消耗大幅下降，同时让 5e/5.5e 基础动作不再靠手动贴 condition 凑数。

### `L1.1` 文本战棋小地图与真实“战争迷雾”（`combat-sim map`）

- **命令行设计**：
  - `combat-sim --state <NAME> [--player] map [--radius <N>] [--center <角色|X,Y>] [--json]`
- **架构与渲染规范**：
  - **零新依赖纯文本渲染**（只读命令，不写 state）：Grid 场景输出 ASCII/Unicode 战术网格（单字/双字符图例，兼容等宽终端与 Markdown 代码块）+ 紧凑图例表：
    - 地形与障碍：墙体/不可通行格（`#`）、半掩体/四分之三掩体物（`+` / `*`）、可交互物件（`O`）、困难地形/持续法术区域（`~` 标注区域短号 `Z1..Zn` 与效果说明）。
    - 空间位置与高度：各战斗者占格（支持 Large/Huge 多格体型包围盒）、空中高度标记（如 `@20ft`）、昏暗/重遮蔽标注。
  - **真实战争迷雾（`--player`）**：复用 [engine/senses.rs](../tools/combat-sim/src/engine/senses.rs) `can_see(state, observer, target)`，对所有 **存活 PC** 计算可见性并集：
    - 目标对所有 PC 均处于 `Blocked` / `HeavilyObscured` / `Invisible` / `Hidden`（且不在 BlindSight/Truesight/Tremorsense 定位范围内）时**不在地图绘制**。
    - 已看到但未 `identify` 的敌人显示匿名代号（`M1`、`M2`）与外貌描述（复用 `identified.yaml` / `appearance`），不泄漏真实怪物 ID/名称与精确 HP。
  - **ToTM 场景兼容**：在 `--mode totm` 遭遇下自动渲染 `engaged` ↔ `near` ↔ `far` 三带列表与区域附着分布。
- **验收**：网格+墙+区域+高度、`--player` 黑暗视觉/重遮蔽/隐形遮蔽隔离、ToTM 模式、`--json` 输出契约全部通过集成测试。

### `L1.2` AI 敌人回合一步执行（`step-ai`）、战斗批处理（`batch`）与回合防漏提示（`turn-brief`）

1. **`combat-sim --state <NAME> step-ai [<生物>...] [--until-pc] [--ai search|utility|legacy]`**：
   - **权限边界（强制 fail-closed）**：仅允许控制 `side == enemy` 或 `controller == dm` 的实体；若选中或（在 `--until-pc` 下即将轮到）玩家控制角色（PC），命令停止在玩家回合前，绝不代操作 PC；显式指定 PC 名字时在改动任何状态前报错退出（退出码 1）。
   - **执行机制**：调用默认 `Search` AI 为当前回合的非玩家单位逐动作推进并持久化 `state`、`party-state.yaml` 与 `rolls.log`；一旦触发任何合法**玩家反应窗口**或战斗结束，立即暂停并保留 `pending_reactions`，输出结构化动作摘要（移动路线、使用攻击/法术、命中与伤害算式、触发状态/浓度变化、等待玩家确认的反应 ID），供 AI DM 直接进行叙事描写。
2. **`combat-sim --state <NAME> batch "<cmd1>; <cmd2>; ..."`**：
   - 支持单回合常见子命令串接（如 `move hero 4,3; attack hero goblin longsword; disengage hero`），按序原子执行每条指令；遇校验错误或挂起的玩家反应窗口时停在断点、报告已成功前缀与停顿原因，不吞错。
3. **`combat-sim --state <NAME> turn-brief [<生物>] [--json]`**：
   - 为行动方生成 3–5 行的紧致战术简报：剩余 `Action / Bonus / Reaction / Move(ft)`、Extra Attack 余量、**正在维持的专注法术告警**（防止误施新专注顶掉旧法术）、已激活光环与 2024 **武器精通提示**（`Cleave`/`Nick`/`Topple` 等），以及可用 **Inspiration / Heroic Inspiration** 提示。

### `L1.3` 标准战斗动作一等 CLI 闭环（含 2014 / 2024 差异）

将此前仅存在于 `rules.yaml` 的基础动作与日常战场微操作全部提升为一等命令，统一接入动作经济（先检查资格与动作/附赠，再扣费）：

| 命令 | 动作消耗与机制（数据驱动区分 2014 / 2024） | 联动与验收重点 |
| --- | --- | --- |
| `combat-sim dodge <who>` | 1 动作（Cunning Action / Patient Defense 等特性允许 1 附赠）；施加 `dodging` 至己方下回合开始，赋予攻击者劣势与 DEX 豁免优势，速度归零/失能自动解除 | 扣费前校验动作与失能；AI/玩家攻击自动吃劣势 |
| `combat-sim disengage <who>` | 1 动作（或特性附赠）；施加 `disengaged`（复用既有 `is_disengaged` 逻辑，不再需要手加条件） | `move` 免触发 OA；`--force` 越回合告警 |
| `combat-sim dash <who>` | 复用并升级 `engine::dash_at`，使本回合剩余移动力增加等于当前有效速度 | 支持 2024 困难地形/降速重算；无速度或无动作 fail-closed |
| `combat-sim hide <who> [--stealth]` | **2014**：隐匿检定（支持 `--stealth` 覆写或自动掷骰）对抗视野清晰度与敌方被动察觉，授予 `hidden`；**2024**：须具备重遮蔽/掩体等隐蔽条件，作 **DC 15** `Stealth` 检定，成功直接赋予隐藏/隐形规则态（记录成立条件，发动攻击、施放 V 成分法术、被主动搜索发现或失去隐蔽时破除） | 2014/2024 双分支集成测试；无遮蔽时 2024 fail-closed |
| `combat-sim help <helper> <target> [--kind attack\|check] [--skill <id>]` | **2014**：1 动作给予下一位友军对目标 5 尺内首次攻击优势或指定属性检定优势；**2024**：协助检定需校验协助者具备对应技能/工具熟练项，协助攻击须位于目标 5 尺内 | 2024 无熟练协助检定 fail-closed；优势消耗后自动清除 |
| `combat-sim search <who> [--skill perception\|investigation]` / `study <who> <target>` | `search` 消耗 1 动作做 `Perception`（侦查隐藏生物）或 `Investigation`；**2024 新增 `study`**：1 动作做对应智力技能（`Arcana`/`History`/`Investigation`/`Nature`/`Religion`）识破怪物机制（与 `talkdnd identify` 联动提示） | 返回明确可见结果与发现日志；`search` 命中时解除隐藏目标 |
| `combat-sim stand <who>` / `prone <who>` | 主动伏地（零消耗）与起身（消耗等于当前最大速度 **一半** 的移动力，向上取整到 5 ft；被 `grappled` 速度 0 时禁止起身；`prone` 状态下移动每 1 ft 耗 2 ft 速度） | 速度不足半速/被擒抱时 `stand` fail-closed；爬行预算正确扣减 |
| `combat-sim stabilize <healer> <target>` | 5 尺内消耗 1 动作做 `Medicine DC 10`（或持治疗包免检定/消耗使用次数），成功将 0 HP `dying` 目标改为 `stable` | 与 `deathsave`、`party-state.yaml` 同步 |
| `combat-sim potion <who> [<target>] [--item healing-potion\|greater\|superior\|supreme]` | **2014 需 1 动作 / 2024 可选 1 附赠动作**（喂给 5 尺内倒地友军皆消耗对应动作/附赠），直接扣减角色背包/`supplies` 消耗品数量并调用引擎掷治疗骰（2d4+2 / 4d4+4 / 8d4+8 / 10d4+20）与日志记录 | 物品不足或动作已用 fail-closed；不写死中文名 |

---

## 五、Phase L2（P1 · 目标版本 `v1.25.0`）：核心职业与专长真实机械化、怪物生态全面盘活、动态遭遇调平

> **核心目标**：消除“1–5 级核心职业能力全靠 `{note}` 占位”“334/341 只 SRD 怪物只有平 A 不会施法/吐息”以及“静态 XP 预算脱离队伍残血现实”的三大断层。

### `L2.1` 核心职业特性去 `note` 化与 2024 武职/激励深度适配

1. **通用引擎原语扩充（保持 100% 数据驱动，禁止硬编码职业名）**：
   - `Effect::GrantAction { resource: "action", count: 1, exclude_tags: Vec<String> }`：支持 **Action Surge**（2014 全允许；2024 排除 `magic`/`spell` 标签，含跨回合/本回合验证）。
   - `Trigger::OnDamageTaken { reaction: true, modifier }`：接入统一玩家反应窗口（`reaction <ID> take|pass`），支持伤害减半或按骰值/固定公式减伤（覆盖 **Uncanny Dodge**、**Deflect Missiles / 2024 Deflect Attacks**、元素吸收等）。
   - `PassiveAura { radius_ft: i32, include_self: bool, side: Side, condition_or_modifiers, active_while_conscious: bool }`：支持 **Aura of Protection（L6 友军全豁免 +CHA，2014/2024 均需施法者非失能且同阵营）**、**Aura of Courage** 等友军光环自动聚合与动态空间判定。
   - **可变资源池施放与辅助骰池（`--amount N` / `bonus_die`）**：支持 `Lay on Hands` 自由指定治疗量（`1..=pool`）或消耗 5 点解毒/祛病（2024 改为附赠动作）；支持 `Bardic Inspiration` 给目标授予可跨回合保存的辅助骰池（`--use-bi` 在攻击/豁免/检定失败或掷前消耗，2014 10 分钟内掷后宣判前 / 2024 1 小时内豁免或检定失败后反应补救）。
   - **法术位/动作修饰符与超魔（Metamagic）**：`use` / `cast` 支持 `--metamagic quickened|subtle|empowered`（读取角色拥有的超魔特性并耗用 `sorcery-points`）：`Quickened` 改为主动作→附赠（2024 同步校验同回合不得再施 1+ 环槽法术）；`Subtle` 豁免 `V/S` 成分从而**免疫 `Silence` 阻断与 2024 `Counterspell` 触发**；`Empowered` 重骰至多 CHA 个伤害骰。
2. **2024 武职新核心与两版 Inspiration 机制**：
   - `Flurry of Blows`：真正授予额外徒手攻击次数（2014 L2 2 次须先 Take Attack Action；**2024 L2 免前置 Attack Action、L10 增至 3 次**）。
   - `Stunning Strike`：接入 1–3 次近战武器/徒手命中后消费 `ki`/`focus-points` 触发目标 CON 豁免（2014 每击可触发、失败震慑；**2024 每回合限 1 次，且目标豁免成功仍降速半并给予下一次攻击优势**）。
   - `Divine Smite` / `Paladin's Smite`：支持 `--slot N` 升环加骰（2d8..5d8）、自动判定目标 `creature_type` 为 `undead`/`fiend` 追加 `+1d8`，且 **2024 强制消耗附赠动作并计入同回合单槽限制**。
   - 2024 **Cunning Strike（L5 牺牲 1d6 偷袭骰换取 Poison/Trip/Withdraw）**、**Brutal Strike（L9 放弃 Reckless 优势换 +1d10 兼推撞/减半速）**、**Tactical Shift（L5 第二阵风联动半速无 OA 移动）**、**Indomitable（2024 失败豁免重骰并加战士等级）**。
   - **Inspiration 双版统一接入掷骰管线**：2014 `--use-inspiration`（掷前赋予优势）；2024 `--use-heroic-inspiration`（任意 d20 或伤害/治疗骰**掷后重骰单颗骰**，自动消耗 `heroic-inspiration` 并记录原骰与重骰值）。

### `L2.2` SRD/FULL 怪物施法、充能与核心特质提取管线 + 退役 `2014/srd/srd-monsters.yaml`

1. **怪物确定性结构化提取（复用 145/150 已建模法术层）**：
   - 扩充 `combat-sim content import-srd-pack` 与 `full_pack` 构建管线，确定性提取以下高频怪物特质与动作，输出完整结构化 `pack.json`（及可选 `srd-spatial` overlay）：
     - **怪物施法**：2014 按法术位表 + 施法属性/DC；**2024 按 At Will / N/Day** 生成 `resources` + `actions` 引用，直接链接已有的 145/150 结构化法术（剩余纯探索法术保留 `spell_catalog` note）。
     - **可充能武器/吐息（`Recharge 5-6` / `Recharge 6`）**：在回合开始自动掷 d6 判定回充（写日志），可用状态下接入 `Search` AI 规划器（含锥形/线形 AoE 估算）。
     - **通用高频特质原语**：`Pack Tactics`（5 尺内有非失能友军攻击优势）、`Magic Resistance`（对抗法术与魔法效应豁免优势）、`Regeneration`（回合开始回血及特定伤害类型抑活标记）、`Undead Fortitude`（非致命非光耀击倒至 0 HP 时自动触发 `CON DC 5+dmg` 留 1 HP）、`Avoidance`、`Legendary Actions / Resistances` 文本精确解析、以及 **2024 怪物命中直附条件（免豁免自动触发 `on_hit` apply_condition）**。
2. **数据去重收口**：
   - 将 `2014/srd/srd-monsters.yaml` 中独有的 7 个 `hover`/`burrow` 字段完整写入 `2014/srd/srd-5.1-monsters.pack.json`（或生成精简 `2014/monsters/srd-spatial.yaml` overlay，与 `2024/monsters/srd-spatial.yaml` 完全对称），迁移 `tools/combat-sim/tests/spatial_flight.rs` 测试断言至新源并保留 334 只怪物的全部空间断言，随后正式 `git rm` 退役 939 KB 的历史冗余文件 `LetsPlay/Rules/combat/2014/srd/srd-monsters.yaml`。

### `L2.3` Top 15 高频专长（含 2024 1 级起源专长）数据驱动机械化

不再停留于 `chargen` 文本名录，在 `feats` 数据契约与 `char features sync` 中接入 Top 15 高频专长的引擎效果（严格区分 2014 vs 2024 差异）：

- **2024 起源专长优先**：`alert`（2014 +5 先攻 vs 2024 +PB 先攻 + 交换先攻）、`tough`（+2×等级 max HP）、`lucky`（2014 3 点重骰 vs 2024 PB 点赋优势/强迫劣势）、`musician`（短/长休后给 PB 名队友授予 Heroic Inspiration）、`savage-attacker`（每回合一次武器伤害掷两次取高）、`tavern-brawler`（2024 1d4+STR、重骰 1、命中推撞 5 ft）。
- **核心战斗与施法专长**：`war-caster`（专注豁免优势 + 法术借机反应）、`great-weapon-master`（2014 `-5/+10` 可选开关 vs 2024 重型武器攻击每次加 `+PB` 与暴击/击杀附赠追击）、`sharpshooter`（2014 `-5/+10` 与忽略掩体 vs 2024 忽略远距劣势与近身射程免劣势）、`sentinel`（OA 命中速度归 0）、`polearm-master`（柄击附赠 + 进入触及触发 OA）、`resilient`（指定属性豁免熟练）、`mobile` / 2024 `speedy`、`heavy-armor-master`（2014 `-3` vs 2024 `-PB` 非魔法/物理减伤）、`spell-sniper`（忽略掩体与射程增强）。

### `L2.4` 残血状态感知的动态遭遇调平器（`combat-sim balance`）

- **只读命令**：`combat-sim balance --foe <id[:N],...> [--from-party-state] [--runs 200] [--target-tier hard|deadly|moderate|high] [--json]`
- **工作流**：
  1. 读取 `party-state.yaml` 获取全队**真实剩余 HP、临时 HP、剩余法术位与职业资源**（缺省时退回满状态角色卡）。
  2. 输出 2014/2024 静态 `budget` 难度定级 + 使用当前默认 `Search` AI 运行 `N` 场（默认 200 场，macOS aarch64 仅耗时 ~10 ms）蒙特卡洛模拟。
  3. 报告：**队伍胜率、预期消耗 HP 百分比、成员倒地概率、平均回合数、团灭风险预警（TPK Alert）与增减怪物数量的微调建议**。

---

## 六、Phase L3（P2 · 目标版本 `v1.26.0`）：DMG 战役支柱、变形与召唤、危机子系统及 AI DM 导演工具

> **核心目标**：补齐中高层（5–15 级）长战役的 DMG 玩法支柱，将 LLM 长上下文易遗忘、易扁平化的短板用确定性台账和“导演简报”彻底兜底。

### `L3.1` 2024 DMG 堡垒系统（`talkdnd bastion`）

- **独立 Sidecar 契约**：`Saves/<slot>/bastion.yaml`（version 1，自动纳入 `integrity.yaml` 与 `checkpoint snapshot/restore`；未初始化或未达 5 级且无据点时只读零写入；**`5e-*` 2014 存档默认拒绝，除非通过 `house-rules` 显式授权启用**）。
- **核心指令**：
  - `talkdnd bastion init --name "<据点>" --owner <角色>`：创建堡垒并校验角色等级（5/9/13/17 级自动计算基础与特殊设施上限，Basic Facilities 扩容不占特殊槽）。
  - `talkdnd bastion facility add|upgrade|list`：登记特殊设施（如 Armory / Sanctuary / Arcane Study / Pub / Garden 等）、设施前置等级与防御者（Hirelings/Defenders）驻守名额。
  - `talkdnd bastion turn [--order Craft|Empower|Harvest|Maintain|Recruit|Research|Trade] [--event-roll]`：联动 `world-time.yaml` 每 **7 天**触发一次 Bastion Turn；**Maintain 指令自动调用 `combat-sim` d100 堡垒事件表**并记录收益/突发事件/防御者损耗与 `xp`/金币/制作账本关联，AI DM 基于事件结果演绎据点日常与新支线。

### `L3.2` DMG 宝藏生成器、充能魔法物品与法术卷轴

1. **宝藏堆生成（`talkdnd treasure roll`）**：
   - `talkdnd treasure roll --cr <范围|数字> --kind individual|hoard [--edition auto] [--into-loot] [--seed N]`
   - 按存档规则集选 **2014 DMG Ch.7（表 A–I）** 或 **2024 DMG Ch.7（Arcana / Armaments / Implements / Relics 主题随机表）**；全部随机表与金币掷骰走 `combat-sim` 统一 RNG 并写 `rolls.log`；**严格遵守 SRD/已解锁 FULL 内容边界**，未解锁 FULL 时魔法物品池仅抽 SRD 5.1/5.2.1 pack，绝不硬编码版权物品正文；可选 `--into-loot` 一键注入 `party` 未分配战利品池。
2. **充能道具与法术卷轴机械化**：
   - `sheets/<id>.yaml` 物品项与 `combat-sim` 道具动作支持可选 `charges: {current, max, recharge_dice, break_on_zero}`：`char <who> item charge|recharge` 与 `rest long` / `dawn` 提醒自动回充，归零自动触发 **d20=1 损毁/失去魔力** 检定。
   - `combat-sim cast <who> <spell> --scroll`：校验卷轴消耗品（不占法术位）、校验职业表资格与超环施法属性检定（`DC = 10 + 法术环级`），失败耗毁卷轴且不生效（写明确审计日志）。

### `L3.3` 变形、模板召唤、骑乘与环境细节

1. **形态叠加层（`FormOverlay` / `combat-sim form`）**：
   - 统一覆盖 **Wild Shape（德鲁伊荒野变形）** 与 **Polymorph（变形术）**：
     - **2014**：替换物理属性与整套 HP 池，野兽形态归零时精确计算**溢出伤害回到本体 HP**。
     - **2024**：保留本体 HP 与专注/职业物种特性，按规则授予对应野兽 **Temp HP** 与攻击形态，结束或归零自动剥离 `FormOverlay` 恢复原形态。
2. **专注绑定模板召唤物与魔宠（`combat-sim summon`）**：
   - 支持按施法环级派生模板召唤物（AC/HP/Attack/Multiattack）并写入遭遇 `combatants`（标记 `summoner_id` 与 `linked_concentration`）；**施法者专注中断、死亡或法术到期时自动批量退场清理**，彻底消除召唤流手动 `add`/`remove` 的繁琐与错漏。
3. **骑乘、水下、动态光源与攻击换械**：
   - **骑乘（`combat-sim mount / dismount`）**：受控/独立坐骑分模式（受控同先攻、共享格位、仅 Dodge/Disengage/Dash；迫使移位触发 DEX DC 10 落马豁免）。
   - **水下环境（Scene `terrain: underwater`）**：无游泳速度移速减半；无泳速/水生特性的非特定近战（dagger/javelin/shortsword/spear/trident 等）与远程攻击（crossbow/net 等之外）自动施加劣势；全场生物自动获得火焰抗性；窒息闭气计时辅助。
   - **随身动态光源（`LightSource` 附着实体）**：火把、`Light`、`Daylight` 等光源锚定携带者坐标，移动时实时改写周边格照明等级并驱动 `can_see()`。
   - **2024 攻击动作免费拔/收武器**（每发攻击可切换携带武器一次，严格记录 `weapon_swapped`）及可选 **`OptionalRule::Encumbrance`**（按 `STR × 15` 磅提示超载降速，默认关闭）。

### `L3.4` 非战斗危机引擎：荒野探索循环、追逐战与技能挑战

1. **荒野探索循环（扩展 `talkdnd travel`）**：在既有 `travel plan|commit` 基础上新增可选 `--forage --navigate --weather --encounter-check` 流水线：按地形查觅食/导航 DC 掷骰（2014 迷路偏移时间 vs 2024 迷路后果）、掷天气与随机遭遇触发骰，并支持长途强制行军（>8 小时）一键批量结算全队 CON 豁免与力竭变化。
2. **追逐战（`talkdnd chase`）**：依据 DMG Chase 规则建立独立短态文件：追踪领跑与追击相对距离、自动维护每名角色的免费冲刺池（`3 + CON` 调整值，超支自动触发 CON DC 10 否则力竭+1）、按城市/荒野掷并发症表、判定脱离视线自动结束逃脱。
3. **技能挑战与复杂陷阱（`talkdnd challenge`）**：复用现有 `clocks.yaml` 进度语义与先攻 20 节点，支持定义“目标成功数 N（含团队不可重复技能约束选项）vs 失败阈值 M”、阶梯成功/部分成功后果与回合级环境陷阱周期触发。

### `L3.5` AI DM 专属体验跃升工具与跨版纠偏

1. **角色专属“不对称感官简报”（`talkdnd perception-brief [--light ...] [--scene ...]`）**：
   - 只读聚合当前场景光照/遮蔽、队伍每个成员的 `senses`（Darkvision / Blindsight / Tremorsense / Truesight）、`check passive`（察觉/洞察/调查）与已知语言，直接告诉 DM：“**谁能免检定看到隐蔽物、谁在黑暗里目盲、谁的母语能看懂墙上铭文**”。
2. **长战役“导演简报”与 NPC 声线卡（`talkdnd director brief` & `entity voice`）**：
   - 在 `entities.yaml` 增加可选 `voice`（语调/口癖/微动作）与 `agenda`（私下诉求，DM-only）字段。
   - `talkdnd director brief`（只读、纯 DM 视图、不进入 `known`）每次开场或切幕汇总：① 沉睡超过 N 次会话的未解 `quest`/线索；② 即将满格触发的势力时钟（`clocks.yaml`）；③ 当前地点相关 NPC 的态度、过往关系与声线要点；④ 队伍残血与长休资源压力；⑤ 最近对话/行动占比失衡的队友与聚光灯提醒。
3. **5e → 5.5e 跨版高频差异实时提醒**：
   - 在 `5.5e-*` 存档下，由 `talkdnd start` 摘要与关键命令提示中轻量标出最易习惯性记错的 2024 差异（受惊为先攻劣势而不失回合、喝药为附赠、神圣惩戒为附赠法术位、反制耗 CON 豁免且失败退槽、躲藏固定 DC 15 获隐形）。

### `L3.6` 跨平台成长提交轻量方案调研 RFC（仅产出只读设计与选型文档，不解冻 Phase J3）

- 产出 `docs/decisions/2026-12-XX-cross-platform-advancement-rfc.md`，在不触动或弱化 Linux ext4 Phase 1 D 协议的前提下，客观评估是否值得为 Windows/macOS 提供一套“仅依赖标准文件锁 + 整档快照备份 + 原子临时文件写入 + 失败显式回滚”的轻量单机成长提交通道，交由项目所有者审阅拍板。

---

## 七、里程碑拆解、依赖与发版节奏

| 阶段 | 建议目标版本 | 核心交付清单（按 PR 粒度拆分） | 关键依赖与验证重点 |
| --- | --- | --- | --- |
| **Phase L0** | —（本分支） | 仓库垃圾清理、10 份零入链决策文档与重复 `.gitignore` 移除、归档 `V1.22-V1.23` 计划、修正损坏/过时文档描述、Phase L 规划落地 | `check-leaks`、`check-letsplay`、离线链接 `broken=0`、`pdf2md 101 passed` |
| **Phase L1.1** | `v1.24.0`（PR 1） | `combat-sim map [--player]` 文本战棋小地图与 `can_see` 真实战争迷雾 | Grid 地形/墙体/区域 + `--player` 匿名与盲区断言 + ToTM 适配 |
| **Phase L1.2** | `v1.24.0`（PR 2） | `combat-sim step-ai`（严格仅限 DM 单位）+ `batch` + `turn-brief` | PC 拒绝断言、玩家反应窗口挂起续航、双版 E2E 走查验证 |
| **Phase L1.3** | `v1.24.0`（PR 3） | 标准动作 CLI（`dodge/disengage/dash/hide/help/search/study/stand/prone/stabilize/potion`）+ 发版 `v1.24.0` | 2014 vs 2024 Hide/Help/Potion 差异全过、全套 53-EU 复跑达标 |
| **Phase L2.1** | `v1.25.0`（PR 1） | 核心职业特性去 `note` 化 + 通用原语（`PassiveAura`/`OnDamageTaken` 减伤/`GrantAction`）+ 2024 武职/Heroic Inspiration | 扣费前 fail-closed、`Action Surge` 2024 禁 Magic、`Uncanny Dodge` 反应集成 |
| **Phase L2.2** | `v1.25.0`（PR 2） | 怪物施法/`Recharge`/特质提取管线 + `hover`/`burrow` 并入 pack/overlay + 退役 `2014/srd/srd-monsters.yaml` | `spatial_flight.rs` 全过、`Search` AI 与施法怪物真实对抗基准通过 |
| **Phase L2.3–L2.4** | `v1.25.0`（PR 3） | Top 15 高频专长机械化 + `combat-sim balance` 残血感知遭遇调平 + 发版 `v1.25.0` | 双版 `content check` 0 error、`--release` 调平准确度与 53-EU 复跑 |
| **Phase L3.1–L3.2** | `v1.26.0`（PR 1） | 2024 `bastion` 堡垒系统 + DMG `treasure roll` + 魔法物品充能与卷轴施法 | Sidecar 完整性与检查点恢复兼容、SRD/FULL 版权隔离校验 |
| **Phase L3.3–L3.6** | `v1.26.0`（PR 2） | `FormOverlay` 变形 + `summon` 召唤 + 骑乘/水下/动态光源 + 探索/追逐/技能挑战 + `perception-brief`/`director brief` + 跨平台轻量成长 RFC + 发版 `v1.26.0` | 全功能跨版回归、防剧透 `guard` 严密性验证、53-EU 最终复跑 |

---

## 八、全量验证命令（每次提交 PR 与发版前必跑）

```bash
find tools/combat-sim/src -type f -perm +0222 | wc -l   # 必须为 0
wc -l LetsPlay/AGENTS.md                               # 必须 <= 150
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
cargo run --package talkdnd-dev -- check-leaks
cargo run --package talkdnd-dev -- check-letsplay
cargo run --package combat-sim -- --campaign tools/combat-sim/tests/fixtures/rulesets/real-2014.yaml content check
cargo run --package combat-sim -- --campaign tools/combat-sim/tests/fixtures/rulesets/real-2024.yaml content check
uv run --locked --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests
```
