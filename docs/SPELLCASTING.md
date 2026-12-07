# 施法核心设计（v1.6）

> **状态：设计稿，未实现。** 本文只定义目标、边界、数据模型、命令面与实现拆分，不代表任何能力已经交付。
> 任务：TASK-0120 / Issue #236（第 4 轮修订：2024 仪式资格修正为 edition 级规则——已准备 + Ritual 标签即可，不依赖职业特性，数据放 `rules.spellcasting.ritual`；第 3 轮：仪式资格来源改为 class pack 优先、Warlock 魔祈仪式列为非目标 D-12、Magical Secrets 数量与 id 修正、Mystic Arcanum 等级由 pack 核实、2014 同回合限制表述修正）。
> 本文的改动范围只有 `docs/SPELLCASTING.md` 与 `docs/PLAN.md` 的设计目标；不修改代码、测试、规则数据、存档 schema、Cargo/CI 或发布文件。
> 产品决定由项目所有者拍板，本设计只给选项与推荐。**2026-10-28 更新：D-1..D-12 已由项目所有者全部决定并写入章程（见 §7）；下文仍描述 v1.6 目标行为，均未实现。**
> **2026-12-06 更新（Phase B / v1.10.0，任务 B0）：** 新增 §10 `Dispel Magic`、§11 持续区域与场域法术、§12 Batch 2 候选清单。三节都是**设计，未实现**，只定义契约与边界；本任务不改代码、数据、玩家文档、CHANGELOG 或版本号。

## 0. 摘要

- **现状**：法术已经是 `Ability`，但只有“名称 + 标签 + 动作经济 + 法术位成本 + 少量结构化效果 + 大段 `manual` 文本”。没有结构化等级/学派/成分/仪式/职业表，也没有已知/准备/法术书模型；`chargen` 只按自由文本计数，角色卡只把法术写在 Markdown 里。
- **元数据模型推荐**：不新增独立 `SpellDef`；在 `Ability` 上加一个可选的嵌套块 `spell: SpellMeta`。执行路径、内容包、角色卡 `AbilityRef`、`use`/`cast` 全部保持一套。
- **列表模型**：在 `sheets/<id>.yaml` 增加 `spells` 块，区分 `known` / `prepared` / `book` / `cantrips` / `always_prepared` / `arcanum` / `legacy`；职业模式与数量来自 `tools/talkdnd/data/classes-<edition>.yaml` 与现有 `classdata::generate`，不按职业名写死在引擎里。法术来源与授予语义（基础职业表 / 子职始终准备 / 子职扩展列表 / 特性授予 / DM 授权）见 §3.9，不是所有子职条目都是 always_prepared。
- **契约施法者与 Mystic Arcanum**：Warlock 只有一个 `spell-slot-<L>` 资源（L = 契约槽等级，上限 5）。设计规定 `spells sync` 为契约施法者把法术 ref 的 `AbilityRef.cost` 覆盖为 `spell-slot-<L>`（现有 `resolve_ability` 支持 ref 成本覆盖），法术一律按 L 环施放，`--slot` 拒绝；Mystic Arcanum 6–9 环建模为独立 `arcanum-<N>` 资源（长休恢复、不占槽、每级 1 次），见 §3.10 与 §5.5。
- **仪式（两版分开）**：2024 是 edition 级规则——已准备 + Ritual 标签即可仪式施放，不依赖任何职业特性（`rule-2024-rules-glossary-ritual` 原文已核实）；Ritual Adept（wizard）另允许书内未准备。2014 是职业特性（class pack 已核实）：Bard=known、Cleric/Druid=prepared、Wizard=book——wizard 不要求已准备；PDF 只用于 pack 未覆盖的逐字差异。数据按 edition 分层：`rules.spellcasting.ritual`（2024 覆盖为 `prepared`；2014 为 `per-class`，查 `classes-2014.yaml` 的 `classes.<id>.ritual: none|known|prepared|book`）+ 2024 wizard 的 `ritual_adept`，不用单一布尔；Warlock 经魔祈（Book of Ancient Secrets 等）获得的仪式施法不在 v1.6 数据模型内（非目标 D-12）。仪式施法时间 = 正常施法时间 + 10 分钟；仪式不占槽、不升环；`talkdnd` 只校验与记录，`combat-sim` 不结算仪式。见 §5.3。
- **同回合限制与长施法**：2014 附赠动作法术的同回合限制、2024 每回合一个法术位法术的限制、以及超过一个动作的长施法（逐回合动作 + 专注、中断失败且不扣槽）不在 v1.6 引擎强制范围内——D-11 已决定 A（2026-10-28，见 §7 与章程）；分钟/小时施法时间在战斗内由 `cast` 失败关闭拒绝，理由是战斗轮内无法完成施法，不是 D-5（战斗外结算）。
- **存档 schema**：D-1 已决定 B（2026-10-28，见 §7 与章程）：`save-meta` 9 → 10 + 整档备份迁移 + dirty-sheet 保护，`CharFile.version` 保持 1。迁移必须新增 dirty-sheet 保护（现有 `migrate.rs::ensure` 的 dirty 跳过只覆盖台账文件，不含 `sheets/*.yaml`）。见 D-1 与 §3.6。
- **唯一执行器**：机械效果只由 `combat-sim` 的 `cast`/`use` 解析；`talkdnd` 只管理列表、成分声明、仪式校验与法术位记录，绝不复制一套施法结算；仪式永远不经 `combat-sim` 结算。
- **多职业施法是明确非目标**：2024 的多职业合并槽位/多模式无法用单一 `mode/ability/prepared` 表达，v1.6 不做（见 §3.1 与 §7）。
- **任务拆分**：5 个任务，每个都带 Issue 模板要求的五个结构化场景字段（`invariants` / `negative_cases` / `migration_cases` / `integration_paths` / `unverified_assumptions`）。T1 元数据与导入；T2 列表模型与迁移；T3 列表命令与角色卡 refs；T4 施法结算（成分/升环/契约）；T5 常见法术数据、DM 文档与章程。T1 后可并行 T2 与 T4 的代码工作；T3 依赖 T2；T5 最后合并。
- **Phase B 设计边界（2026-12-06，未实现）**：§10 `Dispel Magic` 两版结算契约、§11 持续区域内核与五个场域法术、§12 Batch 2 候选与分批。三节只定义目标行为、数据形状、合成场景与实现分包，不改变当前运行时的 manual 边界；实现按 B1 → B2a → B2b → B3 分包推进。

## 1. 现状：数据流与能力边界

### 1.1 端到端数据流

```text
上游 5e-database JSON
  └─ tools/combat-sim/src/srd_pack.rs::import_spells
       └─ tools/combat-sim/src/srd.rs::spell
            └─ Ability { id, name, tags, activation, cost, slot_level, range,
                         target, area, concentration, effects, manual, ... }
                 ├─ LetsPlay/Rules/combat/<edition>/srd/srd-*.pack.json
                 └─ LetsPlay/Rules/combat/<edition>/spells.yaml（手写，覆盖同 id 的 pack 条目）
                      └─ content/loader.rs（pack 先加载，普通文件按 id 覆盖）
                           └─ ContentRegistry.abilities
                                └─ Creature.actions / Creature.features 的 AbilityEntry
                                     └─ combat-sim cast / use
                                          └─ engine::use_ability
                                               └─ engine::use_resolved_ability
                                                    ├─ spend_action（activation）
                                                    ├─ spend_cost（AbilityCost）
                                                    ├─ begin_concentration
                                                    └─ apply_effects（Effect 列表）
```

`talkdnd` 一侧是另一条链，目前与上面的 `Ability` 只在 `spellcasting` 数值上相接：

```text
Saves/<slot>/chargen.json 的 Creation.spells（自由文本）
  └─ chargen::validate
       ├─ data::is_cantrip（静态 CANTRIPS 列表）
       └─ classdata::generate 的 cantrips / spells 数量
            └─ chargen::sheet_with / gen_md
                 ├─ Markdown 的 "## 法术" 列表（纯文本）
                 ├─ combat yaml 的 spellcasting: {ability, attack, dc}
                 └─ combat yaml 的 resources: spell-slot-N
                      └─ charsheet::from_chargen
                           └─ Saves/<slot>/sheets/<id>.yaml（CharFile，无法术列表字段）
                                └─ charsheet::Op::Use（只扣资源，不结算法术）
```

关键引用：

- 转换：`tools/combat-sim/src/srd.rs::spell`、`tools/combat-sim/src/srd_pack.rs::import_spells`。
- 数据：`LetsPlay/Rules/combat/2014/spells.yaml`、`LetsPlay/Rules/combat/2024/spells.yaml`、`LetsPlay/Rules/combat/<edition>/srd/srd-*.pack.json`。
- 加载顺序：`tools/combat-sim/src/content/loader.rs::load_source`；pack 先加载，普通文件后加载并按 id 覆盖。测试 `tools/combat-sim/tests/full_pack.rs::legacy_yaml_and_srd_packs_still_load_and_override_a_full_pack` 覆盖了“手写 YAML 覆盖 pack”的行为。
- 执行：`tools/combat-sim/src/engine.rs::use_ability`、`use_resolved_ability`、`spend_cost`、`begin_concentration`、`break_concentration`、`concentration_damage_check`。
- 施法数值：`tools/combat-sim/src/content/schema.rs::Spellcasting` 与 `engine.rs::score_context` 的 `{spell_attack}` / `{spell_dc}` / `{spell_mod}`。
- 角色创建：`tools/talkdnd/src/chargen.rs`（`Creation.spells`、`validate`、`sheet_with`、`gen_md`、`gen_yaml`）与 `tools/talkdnd/src/classdata.rs`（`ClassDef`、`generate`）。
- 角色卡：`tools/talkdnd/src/charsheet.rs`（`CharFile`、`from_chargen`、`Op::Use`、`Op::Rest`）与 `tools/talkdnd/src/progress.rs::rebuild_class_derived`。
- 存档版本：`tools/talkdnd/src/migrate.rs::CURRENT_SCHEMA`（当前 9）与 `charsheet.rs::store` / `parse_char_file`（`CharFile.version` 当前 1）。

### 1.2 已支持的能力

| 能力 | 实际位置 | 现状 |
|------|----------|------|
| 法术作为 `Ability` 存在 | `srd.rs::spell`、`srd_pack.rs::import_spells`、`content/schema.rs::Ability` | 支持；pack 的 `abilities` 列表与手写 `spells.yaml` 同 id 覆盖 |
| 动作/附赠/反应 | `Ability.activation`、`Activation` | 支持；`srd.rs::spell` 只看 `casting_time` 是否包含 `bonus` / `reaction`，其余一律 `action` |
| 法术位成本 | `AbilityCost { resource, amount }`、`spell-slot-N` | 支持；`spend_cost` 扣资源，`can_afford` 预检 |
| 法术位资源 | `ResourceDef`、`Recharge`、`chargen::gen_yaml`、`charsheet::Op::Use` | 支持；长休恢复 `Recharge::Long`，短休恢复 `Recharge::Short`，契约法术位写成 `spell-slot-L` + `notes: "pact magic"` |
| 施法攻击/DC | `Spellcasting { ability, attack, dc }`、`score_context` | 支持；`{spell_attack}` / `{spell_dc}` / `{spell_mod}` 可由数据使用 |
| 专注 | `Ability.concentration`、`begin_concentration`、`break_concentration`、`concentration_damage_check` | 支持；受伤时 DC = `max(10, damage / 2)` 的体质豁免，死亡/失能/替换会中断 |
| 结构化效果 | `Effect::{Attack, Save, Damage, Heal, ApplyCondition, RemoveCondition, ForcedMove, Use, Activate, Check, BasicAction, Choice, Note, ToggleTrigger}` | 支持这 14 种；但当前 SRD 法术 pack 的结构化覆盖很低（见 1.4） |
| 范围与区域 | `Ability.range`、`AreaSpec`、`engine::area_targets` | 支持；但导入的 SRD pack 目前没有 `area`，只有手写 2024 overlay 补了若干形状 |
| 持续时间 | `Ability.duration`（`rounds` / `until` / `minutes` / `permanent`） | 类型存在，但 `srd.rs::spell` 不写它；持续时间目前主要靠 `manual` 文本 |
| 仪式/学派 | `Ability.tags` 的 `ritual` / 学派 tag | 只是标签；没有仪式流程，也没有 `school` 字段 |
| 角色卡法术位 | `chargen::gen_yaml`、`charsheet.rs` 的资源显示、`progress.rs::rebuild_class_derived` | 支持生成、显示、升级重算、长休/短休恢复 |
| 角色卡施法数值 | `chargen.rs` 的 `spellcasting` 行、`progress.rs::rebuild_class_derived` | 支持按职业施法属性生成/重算 |
| 自由文本法术列表 | `Creation.spells`、`chargen::validate`、`gen_md` 的 `## 法术` | 只做数量校验与展示；不映射到内容 id，不进入 combat 块 |
| 战斗内施法 | `combat-sim cast` / `use` | 支持，但只解析角色 `actions` / `features` 里已有的 `AbilityRef`（`state.rs::find_owned_ability`） |

### 1.3 缺失的能力

| 缺失 | 影响 | 证据 |
|------|------|------|
| 结构化法术元数据 | 无法可靠区分等级、学派、成分、仪式、范围/持续时间文本、升环 | `Ability` 没有 `spell`/`school`/`components`/`ritual` 字段；只有 `tags` 与 `manual` |
| 基础职业法术表 | 无法校验“这个法术是否属于该职业的基础列表”；当前只校验数量 | class pack 基础职业的 `data.spells` 是 URL 字符串（如 `/api/2014/classes/bard/spells`），不是 id 列表；`srd_pack::import_classes` 原样保留该字符串；导入后的 `Ability` 也没有 `classes`。**但子职列表并非不存在**：2014 子职 pack 的 `data.spells` 已是结构化数组（Life 9 条、Land 56 条、Devotion 10 条、Fiend 10 条，含等级前置），见 §3.9 |
| 施法属性的权威来源 | `spell_ability` 目前由 `classes-*.yaml`（`classdata`）优先、静态 `data.rs` 表回退提供（`progress.rs::spell_ability`）；两处可能漂移 | v1.6 以 `classes-*.yaml` 为唯一权威（新增 `spells`/`ritual`/授予字段时一并核对），`data.rs` 静态表只作缺失回退并给 warning，见 §3.2 |
| 已知/准备/法术书列表 | 无法表达“准备了哪些”“法术书里有哪些”“戏法有哪些” | `CharFile` 没有 `spells` 字段；`Creation.spells` 是单一自由文本 `Vec<String>` |
| 准备约束 | 施法时不会检查该法术是否已准备 | `find_owned_ability` 只看角色卡 `actions`/`features` 的 refs；`chargen` 不生成法术 refs |
| 成分与材料 | 不能校验 V/S/M、昂贵材料、消耗材料 | `srd.rs::spell` 把 `components` 数组拼进 `manual` 文本；没有材料成本/消耗字段 |
| 仪式流程 | 仪式只是 tag，不减少法术位、不增加 10 分钟 | `srd.rs::spell` 只加 `ritual` tag；引擎没有 ritual 分支 |
| 升环与戏法成长 | `--slot N` 只影响 `{slot_level}` 上下文，不改变扣费，也不替换骰子 | `use_resolved_ability` 的 `spend_cost` 仍用 `ability.cost`；`srd.rs::first_dice` 只取最低等级骰；`todo` 明说未建模 |
| 戏法识别的版本差异 | 2024 新戏法可能被当成有环法术计数 | `data.rs::CANTRIPS` 是静态列表；2024 pack 的 `elementalism` / `sorcerous-burst` 不在其中，2014 的 `thaumaturgy` 也不在其中 |
| 法术书/抄书 | 没有法术书列表、抄书成本/时间、书内法术与准备列表的关系 | `classdata::ClassDef` 只有 `known` / `prepared` 数量，没有 `book` 或 `scribe` |
| 自动法术 `AbilityRef` | 新建角色默认不能 `cast` 选中的法术 | `classdata::generate` 的 `g.refs` 只来自职业特性；`chargen::gen_yaml` 只写这些 refs；选中的 `Creation.spells` 只写 Markdown |
| 战斗外施法 | 没有独立的战斗外施法入口 | `combat-sim cast` 需要 `--state`；`talkdnd char` 只有 `use slotN`（只扣资源）与 `heal`/`condition` 等手动命令 |

> **当前行为的准确表述**：`combat-sim cast` 只解析角色 `actions` / `features` 里已有的 `AbilityRef`（`state.rs::find_owned_ability`）。`chargen` 生成的 combat 块只写职业特性 refs（`classdata::generate` 的 `g.refs`），选中的法术只写 Markdown 的 `## 法术`（`chargen::gen_md`）。因此新建角色默认没有法术 ref；`LetsPlay/docs/combat.md` 里的 `cast` 示例只在角色卡已有对应 ref 的存档中成立。旧存档是否手工补过 ref、或是否有其他写入路径，需用真实存档复核（见 U-2）。

### 1.4 数据现状（只读统计）

本次设计对已跟踪的 SRD 法术 pack 做了只读统计（口径：读取 `content.abilities`，按 `effects` 的 key 分类；不含手写 `spells.yaml` 的覆盖）：

| 指标 | 2014 SRD pack | 2024 SRD pack |
|------|---------------|---------------|
| `abilities` 总数 | 319 | 339 |
| 只有 `note` 效果（manual） | 309 | 324 |
| `attack` 效果 | 0 | 15 |
| `heal` 效果 | 10 | 0 |
| `ritual` tag | 29 | 29 |
| `cantrip` tag | 24 | 27 |
| `concentration: true` | 126 | 132 |
| 有 `slot_level` | 295 | 312 |
| 有 `area` | 0 | 0 |
| 有 `duration` | 0 | 0 |

手写覆盖层增加了结构化条目：

- `LetsPlay/Rules/combat/2014/spells.yaml`：**47 个法术**（Batch 1 后的真实数量，含 L0–L3 高频道法术；`dispel-magic` 仍只有 `2014/srd/srd-spells.yaml` 的旧占位条目，见 §10）。
- `LetsPlay/Rules/combat/2024/spells.yaml`：**50 个法术**（Batch 1 后的真实数量；比 2014 多出 `burning-hands`、`fireball`、`lightning-bolt`、`thunderwave`、`ray-of-sickness` 等，少 `guidance`、`mending` 等；`moonbeam`、`spirit-guardians` 仍是 `Note` + `manual`）。
- 2024 文件还包含 SRD 5.2.1 的 AoE 形状 overlay（注释在文件内），但多数仍是 `note` + `manual`，没有 `save`/`damage` 结构。
- 加载顺序保证手写 `spells.yaml` 覆盖同 id 的 pack 条目（`content/loader.rs::load_source` 先 pack 后普通文件；测试见上）。

**#484（2026-12-06 合入）之后的目标模型现状**：上表的 319/339、`area = 0`、`duration = 0` 只描述**随包 SRD pack 本身**，仍然成立；pack 里每条法术依旧是 `target: {type: self}` 且没有 `area`。变化只在手写层与引擎：

- **自源范围**（`target: self` + `area`）不再把效果套在施法者身上：引擎按区域模板取“区域内其他生物”逐个结算，施法者排除；方向性形状由命令行给出的瞄准生物定朝向。落点 `engine/abilities.rs::use_resolved_ability`（`TargetType::SelfTarget if self_area` 分支，`:726`）与 `self_source_area_members`（`:538`）。
- **点中心范围**改为 `target: {type: zone}`，命令行用生物名或 `x,y` 作中心；落点 `TargetType::Zone` 分支（`engine/abilities.rs:673`）与 `resolve_area_center`（`engine/ready.rs:823`）。手写层现有 2014 4 个（`fireball`、`faerie-fire`、`shatter`、`web`）、2024 6 个（上述 4 个加 `sleep`、`acid-splash`）使用该目标类型。
- 仅含 `Note` 效果的 self+area（`moonbeam`、`spirit-guardians`）仍走原来的手动路径；持续区域本身还没有状态，见 §11。

**结论**：当前“法术可执行”的覆盖面远小于“法术存在”的覆盖面；绝大多数 SRD 法术只是 `manual` 备注。v1.6 的重点不是把所有法术变成自动结算，而是先把**元数据、列表与唯一执行路径**补齐，再按类别逐步提高结构化覆盖率。#484 只解决“瞬时区域打谁”，不解决“区域如何持续存在”。

### 1.5 现状结论

1. `Ability` 已经是唯一执行单位，且执行器只有 `combat-sim` 一套；这是最值得保留的资产。
2. 法术的“身份”不完整：等级/学派只在 tag 与 `slot_level` 里，成分/仪式/升环在 `manual` 文本里，职业表根本不在已跟踪数据里。
3. `talkdnd` 的法术是“建卡时数数量 + 角色卡上写一行字”，没有可查询、可准备、可抄书的结构。
4. 因此 v1.6 必须是“元数据 + 列表 + 执行器增强”三层一起设计，但实现要分层交付，避免一次性重写所有法术数据。

## 2. 法术元数据模型

### 2.1 两个方案

| 维度 | 方案 A：扩展 `Ability` 的可选字段 | 方案 B：新增独立 `SpellDef` |
|------|-----------------------------------|------------------------------|
| 执行路径 | 直接复用 `use_ability` / `use_resolved_ability` | 需要把 `SpellDef` 转成 `Ability`，或在引擎里加第二套解析 |
| 内容包 | 仍是 `content.abilities`，旧 pack 原样加载 | 新增 item kind / pack 字段；旧 loader 不认识，需版本升级 |
| 角色卡 | 仍是 `AbilityRef`，`find_owned_ability` 不变 | 需要 `SpellRef` 或在加载时转换；准备列表与 refs 关系更复杂 |
| 数据来源 | 一个 id、一个定义、一个覆盖顺序 | 两套 id 空间，容易出现 `Ability` 与 `SpellDef` 双重来源 |
| 校验 | 只能在 `spell` 块存在时校验法术字段 | 可以强制所有法术字段必填，但非法术 `Ability` 仍要另一套 |
| 改动量 | 小到中；加字段 + check + 导入 | 大；新类型、loader、registry、CLI、pack、测试 |
| 风险 | `Ability` 变大；法术专用字段出现在通用类型上 | 双模型漂移；旧内容/旧角色卡迁移；两套执行器风险 |

### 2.2 推荐：`Ability` + 可选的 `spell: SpellMeta`

推荐 **方案 A 的收敛版**：不把 20 个字段平铺到 `Ability`，而是加一个可选的嵌套块：

```rust
pub struct Ability {
    // 现有字段保持不变
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spell: Option<SpellMeta>,
}

pub struct SpellMeta {
    pub level: u8,                        // 0 = cantrip
    pub school: SpellSchool,
    pub casting_time: CastingTime,
    pub components: SpellComponents,
    pub ritual: bool,
    #[serde(default)]
    pub range_text: Option<String>,       // "Touch", "Self (60-foot cone)", "Sight"
    #[serde(default)]
    pub duration_text: Option<String>,    // "Instantaneous", "Up to 1 minute"
    #[serde(default)]
    pub upcast: Option<UpcastSpec>,
    #[serde(default)]
    pub cantrip_scaling: Option<CantripScaling>,
    #[serde(default)]
    pub classes: Vec<String>,             // 职业 id；空 = 未收录/未知
}
```

理由：

1. **一套执行路径**：`use_resolved_ability` 不需要知道 `SpellDef`；`spell` 只是附加数据。`spell` 里的 `upcast` 等字段由 `use_resolved_ability` 读取，仍然只有一条结算路径。
2. **一套内容来源**：`ContentRegistry.abilities`、`AbilityEntry::Ref`、`ResolvedAbility`、`find_owned_ability`、`content show` 全部不变；不会出现“`Ability` 与 `SpellDef` 同 id 但内容不同”的双重来源。
3. **旧内容零迁移**：`spell` 是 `Option` 且 `skip_serializing_if`；旧 `spells.yaml`、旧 SRD pack、旧角色卡、旧 full pack 都不带该字段，按 `None` 加载。旧 `cast`/`use` 行为不变。
4. **失败关闭可局部化**：只有带 `spell` 的条目才启用新校验（等级/成本一致、成分完整、升环表完整）；没有 `spell` 的旧数据继续按旧行为工作，`content check` 给 warning 而不是 error。
5. **不推荐独立 `SpellDef`**：如果 `SpellDef` 包住 `Ability`，它实际上等于 `Ability + SpellMeta`，只是多了一层转换和一个新的 item kind；如果 `SpellDef` 复制字段，就会产生两套模型与两套执行器风险，直接违反“唯一施法执行器”的目标。

**边界**：`spell` 只用于“法术”。职业特性、陷阱、物品动作继续用没有 `spell` 的 `Ability`；`content check` 不要求它们有 `spell`。如果未来需要“法术书物品”或“法术卷轴”，它们是物品/能力引用，不是新的执行器。

### 2.3 字段定义

| 字段 | 类型 | 必填 | 含义 | 2014 / 2024 差异 |
|------|------|------|------|------------------|
| `spell.level` | `u8` | 是（有 `spell` 时） | 0 = 戏法，1–9 = 有环 | 同；数据逐版 |
| `spell.school` | `SpellSchool` 枚举 | 是 | abjuration / conjuration / divination / enchantment / evocation / illusion / necromancy / transmutation | 同枚举；个别法术的学派逐版以数据为准 |
| `spell.casting_time` | `CastingTime { amount, unit }` | 是 | `action` / `bonus_action` / `reaction` / `minute` / `hour` / `special` | 2024 文本称 Magic action；引擎仍映射到 `Activation::Action` |
| `spell.components.verbal` | `bool` | 是 | 是否需要言语 | 同 |
| `spell.components.somatic` | `bool` | 是 | 是否需要姿势 | 同 |
| `spell.components.material` | `Option<MaterialComponent>` | 否 | 材料文本、价格门槛、是否消耗 | 逐法术数据；2024 的器材/材料表述以数据为准 |
| `spell.ritual` | `bool` | 是 | 是否可仪式施法 | 同机制；仪式资格由版本规则决定（§5.3：2024 为 edition 级规则，2014 为职业数据） |
| `spell.range_text` | `Option<String>` | 否 | 展示用范围文本（Touch / Self / Sight / Unlimited / Self (cone)） | 逐版文本 |
| `spell.duration_text` | `Option<String>` | 否 | 展示用持续时间文本（Instantaneous / Up to 1 minute / Until dispelled） | 逐版文本 |
| `spell.upcast` | `Option<UpcastSpec>` | 否 | 升环骰表 + 展示文本 | 逐版骰表；2014 “At Higher Levels”，2024 “Using a Higher-Level Spell Slot” |
| `spell.cantrip_scaling` | `Option<CantripScaling>` | 否 | 戏法按角色等级的骰表 | 逐版骰表；触发等级通常 5/11/17 |
| `spell.classes` | `Vec<String>` | 否 | 职业 id 列表；空表示未收录；推荐仅作派生/展示缓存，唯一来源见 2.4 与 D-2 | 2014/2024 职业表不同，逐版数据 |

复用的现有字段（不要重复造）：

| 现有字段 | 用途 | 与 `spell` 的关系 |
|----------|------|-------------------|
| `activation` | 引擎动作经济 | 必须与 `spell.casting_time.unit` 一致（action/bonus/reaction）；分钟/小时法术用 `activation: action` 仅作目录值，`content check` 给 warning |
| `cost` / `slot_level` | 默认法术位成本与基础环级 | `spell.level` 必须等于 `slot_level`（有环时）；`cost.resource` 默认 `spell-slot-{level}`，允许 `AbilityRef.cost` 覆盖（契约法术位/特殊资源） |
| `range` | 引擎距离（尺） | `range_text` 是展示文本；`range` 仍是引擎判定的数值，Touch=5、Self=0 |
| `target` / `area` | 目标与区域 | 不变；`spell` 不复制 |
| `concentration` | 专注 | 不变；`spell` 不复制 |
| `duration` | 结构化持续时间（用于条件/效果） | `duration_text` 是展示文本；两者可同时存在；纯即时法术可以只有 `duration_text` |
| `effects` | 结构化效果 | 不变；`upcast`/`cantrip_scaling` 只替换“主伤害/治疗骰”，不新增 Effect 类型 |
| `manual` | DM 可读文本 | 保留 SRD 原文/裁定；新字段是结构化补充，不是替代 |
| `tags` | 搜索与旧兼容 | 保留 `spell` / `cantrip` / `ritual` / 学派 tag；`content check` 在 `spell` 存在时校验 tag 与字段一致（warning） |
| `source` / `todo` / `notes` | 来源与未建模说明 | 不变 |

`MaterialComponent` 建议形状：

```rust
pub struct MaterialComponent {
    pub text: String,              // "a bit of fleece" / "a diamond worth 300 gp"
    #[serde(default)]
    pub cost_gp: Option<u32>,      // 有价格门槛的材料
    #[serde(default)]
    pub consumed: bool,            // 施法后消耗
}
```

`UpcastSpec` / `CantripScaling` 建议形状：

```rust
pub struct UpcastSpec {
    pub text: String,                       // 展示用 "At higher levels: ..."
    #[serde(default)]
    pub dice_by_level: BTreeMap<u8, String>, // 槽位等级 -> 主伤害/治疗骰表达式
}

pub struct CantripScaling {
    pub text: String,
    #[serde(default)]
    pub dice_by_character_level: BTreeMap<u8, String>,
}
```

这样升环不是“引擎猜每级加多少”，而是直接使用数据里的逐级骰表；2014/2024 的差异、非线性成长（每两级加一次）都能表达。引擎只负责按 `slot_level` 或角色等级选表，并把选中的骰子用于**主伤害/治疗效果**。

### 2.4 数据放置

| 数据 | 位置 | 维护方式 | 理由 |
|------|------|----------|------|
| 法术 mechanics | `LetsPlay/Rules/combat/<edition>/spells.yaml` | 手写/审校 | 法术逐版不同；已有覆盖层与加载顺序 |
| SRD 导入结果 | `LetsPlay/Rules/combat/<edition>/srd/srd-*.pack.json` | `combat-sim content import-srd` 生成，不手改 | 与现有 pack 流程一致；`spell` 字段由 `srd.rs::spell` / `srd_pack` 写入 |
| 职业进度（caster/known/prepared/cantrips/slots） | `tools/talkdnd/data/classes-2014.yaml`、`classes-2024.yaml` | 手写/审校 | `talkdnd` 已嵌入并用于建卡/升级；不需要引擎 |
| 职业法术表 | 推荐新增 `classes.<id>.spells: [spell-id, ...]`（同两个 YAML） | 手写/审校，后续可由 SRD 导入生成 | 当前 class pack 的 `data.spells` 是 URL，不是列表；`talkdnd` 需要离线可用；见 D-2 |
| 子职法术列表与授予 | `classes.<id>.subclasses.<sub>.spells: [{id, grant: always_prepared \| class_list \| any_class, level}]` | 手写/审校（2014 可由子职 pack `data.spells` 辅助转换） | grant 类型区分“自动准备 / 扩展职业列表 / 跨职业特性来源”，见 §3.9；不能把所有子职条目压成 always_prepared |
| 仪式资格（逐版） | edition 级 `rules.spellcasting.ritual`：2024 覆盖 `prepared`、2014 为 `per-class`（查 `classes-2014.yaml` 的 `classes.<id>.ritual: none \| known \| prepared \| book`）；2024 wizard 另有 `ritual_adept: true` | 2024 已由 `rule-2024-rules-glossary-ritual` 原文核实（edition 级规则）；2014 从 class pack 特性文本提取/审校（已核实）；PDF 只用于 pack 未覆盖的逐字差异 | 2014：Bard=known、Cleric/Druid=prepared、Wizard=book（pack 已核实）；2024：已准备 + Ritual 标签即可，不依赖职业特性（glossary 已核实）；wizard 的 Ritual Adept 允许书内未准备（pack 已核实）；不用单一布尔，见 §5.3 |
| Mystic Arcanum 资源 | `classes.<id>.arcanum: true`（warlock；`classdata` 生成 `arcanum-6..9`） | 手写/审校 | 独立资源、长休恢复、不占法术位；解锁等级两版均已由 pack 原文核实（U-9），见 §3.10 |
| 抄书/仪式数值 | 推荐 `rules.spellcasting`（`common/rules.yaml` 形状 + 各版覆盖） | 数据 | 时间/金币逐版不同；引擎只读值，不硬编码 |
| 法术书数量 | `classes.<id>.book_per_level` 或 `book: {start, per_level}` | 手写/审校 | 只有 wizard 使用；见 D-2 |

**不放在 `common/`**：法术、职业表逐版不同；仪式资格的取值也逐版不同——2024 是 edition 级规则值（进 2024 的 `rules.spellcasting.ritual` 覆盖），2014 是职业特性（进 `classes-2014.yaml`）；`common/` 只放共享的规则形状（例如 `rules.spellcasting` 的字段名与默认语义）。这与现有 `rules.combat_actions` / `rules.exhaustion` 的分层一致。

### 2.5 与现有 `Ability` 执行路径和内容包的兼容

- **旧内容**：没有 `spell` 的 `Ability` 完全按旧路径执行；`spell` 是 `Option`，不改变 `activation`、`cost`、`effects`、`manual`。
- **旧角色卡**：`AbilityRef` 不变；`find_owned_ability` / `resolve_ability` 不变。角色卡不需要因为 `spell` 字段改格式。
- **旧 pack**：新二进制读旧 pack，`spell: None`；`content check` 对“有 `spell` tag 但没有 `spell` 元数据”只给 warning，不阻止旧内容运行。
- **旧二进制读新 pack**：`Ability` 有 `deny_unknown_fields`，旧二进制会拒绝含 `spell` 的新 pack。这是**失败关闭**，不是静默降级；pack 与二进制同版本发布，FULL pack 由玩家本机构建，版本不匹配时应报错并提示更新二进制。设计上不承诺旧二进制读新 pack。
- **content hash**：带 `spell` 的 pack 重新生成后 hash 改变；旧 pack 的 hash 不变。不要为了让 hash 不变而省略字段。
- **`content check` 新增检查**（建议，均不改变旧内容；错误等级显式定义）：
  - `spell.level` 与 `slot_level` 不一致 → **error**（成本与升环语义都依赖它，容忍会造出错误数据）。
  - 有环法术的 `cost.resource` 与 `spell-slot-{level}` 不一致 → **error**（契约/奥术情形由运行时 `AbilityRef.cost` 覆盖表达，数据定义侧不豁免）。
  - `spell.components.material.cost_gp` / `consumed` 一致（有价格或消耗时必须有 `text`）→ 缺 `text` 为 **error**，仅有文本无价格/消耗为正常。
  - `spell.upcast.dice_by_level` 的 key 必须 ≥ `level`；`cantrip_scaling` 的 key 必须 ≥ 1 且覆盖 5/11/17（若使用）→ key 非法为 **error**，缺覆盖为 **warning**。
  - `spell.school` 与学派 tag、`spell.ritual` 与 `ritual` tag 不一致 → **warning**（tag 是旧兼容层，不承担语义）。
  - 只有在该数据源承诺携带 `spell.classes` 时，`classes` 为空才 warning；若职业表以 `classes-*.yaml` 为唯一来源（推荐 A），不强制 `spell.classes`。
- **`content list` / `content show`**：展示 `spell` 字段；`content show` 不执行法术，只读。

### 2.6 2014 / 2024 差异

| 主题 | 2014 | 2024 | 数据位置 |
|------|------|------|----------|
| 职业施法模式 | Bard/Ranger/Sorcerer/Warlock 为已知；Cleric/Druid/Paladin/Wizard 为准备/法术书 | 所有 SRD 施法职业都改为准备/法术书（Warlock 仍契约位） | `classes-*.yaml` |
| 准备数量 | Cleric/Druid `施法属性+等级`；Paladin `施法属性+半等级`；Wizard `智力+等级` | 使用职业表的 `prepared_spells` | `classes-*.yaml` + class pack level rows |
| 戏法替换 | 多数在升级时按职业文本替换 | 多数在长休时替换 | `classes-*.yaml` 的 `cantrip_replace` |
| 代表法术数值 | Cure Wounds `1d8+mod`；Sleep 是 HP 池、无豁免 | Cure Wounds `2d8+mod`；Sleep 是 5 尺球、WIS 豁免/失能 | `2014/spells.yaml` 与 `2024/spells.yaml` |
| 成分/材料 | V/S/M；器材/材料包可替代无价格材料 | 同结构；具体法术文本与材料以 2024 数据为准 | `spells.yaml` 的 `spell.components` |
| 仪式 | 资格按职业特性：Bard=known、Cleric/Druid=prepared、Wizard=book（书内未准备也可仪式施放，pack 已核实）；时长 = 正常施法时间 + 10 分钟 | 资格 = 已准备 + Ritual 标签（edition 级 glossary 规则，`rule-2024-rules-glossary-ritual` 原文已核实，不依赖职业特性）；Wizard 的 Ritual Adept 另允许从法术书施放未准备法术（pack 已核实）；仪式不能升环 | `rules.spellcasting.ritual`（2024 = `prepared`）+ `classes-2014.yaml` 的 `ritual` / 2024 wizard 的 `ritual_adept`（见 §5.3） |
| 升环 | “At Higher Levels” 文本 | “Using a Higher-Level Spell Slot” 文本 | `spell.upcast` |
| 戏法成长 | 角色等级 5/11/17 | 同 | `spell.cantrip_scaling` |

**不要**在引擎里写 `if edition == ...`；所有差异走数据。这与 `rules.combat_actions` / `rules.exhaustion` / `rules.ready` 的既有做法一致。

### 2.7 待探测

- 上游 `5e-SRD-Spells.json` 是否包含 `classes` 数组；即使有，`srd.rs::spell` 目前不读取。见 U-1。
- FULL 包是否包含职业法术表；取决于 `full_pack` 构建器读取的书籍数据。见 U-5。
- `spell.casting_time` 的分钟/小时法术在 `combat-sim cast` 中应拒绝还是仅 warning；推荐拒绝（不是战斗动作），属 D-11 的范围，与 D-5（战斗外结算）无关。

**知识 API 边界**：`talkdnd knowledge` 的 SRD 索引（`knowledge.rs::add_srd`）只读 `LetsPlay/Rules/combat/<edition>/srd/*.pack.json`，`SRD_KINDS` 含 `abilities`——pack 里的法术条目今天就能被 `knowledge search`/`get` 检索。手写 `spells.yaml` 覆盖层**不进入**知识索引（现状如此）。v1.6 明确把覆盖层排除在知识 API 之外：本版不加索引、不改 `knowledge` 命令；是否纳入留给后续任务（新增覆盖层索引需要定义条目 id 与 pack id 的去重规则，属独立改动）。

## 3. 已知 / 准备 / 法术书 / 戏法模型

### 3.1 四种模式的准确含义

“四种模式”不是四个互斥职业类型；**戏法是正交列表**，每个施法职业都可能有或没有：

| 模式 | 含义 | 谁使用 | 变更时机 |
|------|------|--------|----------|
| `known` | 角色知道一组有环法术；这些就是可施法列表 | 2014 Bard/Ranger/Sorcerer/Warlock；2024 的 SRD 职业不再使用 | 升级时按职业表学习/替换；长休不改变 |
| `prepared` | 角色从职业法术表（或法术书）中每天准备一个子集 | 2014 Cleric/Druid/Paladin/Wizard；2024 所有 SRD 施法职业 | 长休时替换；数量按职业表/公式 |
| `spellbook` | 角色有一本法术书，书记录可准备的法术；准备列表是书的子集 | 2014/2024 Wizard | 升级 +2 到书；抄书增加；长休准备子集 |
| `cantrips` | 戏法列表；不占准备数量，不消耗法术位 | 除 Paladin/Ranger 外的 SRD 施法职业 | 2014 多数升级替换；2024 多数长休替换；按职业数据 |
| `pact`（槽位） | 契约法术位：数量少、等级固定、短休恢复 | Warlock | 与 `known`/`prepared` 正交；`classes-*.yaml` 的 `caster: pact` |

一个角色同时有：`mode`（known/prepared/spellbook）+ `cantrips` 列表 + 可选 `always_prepared`；Warlock 额外有 `pact` 槽位与 `arcanum` 列表（§3.10）。**不要**把 `pact` 当成第四种列表模式。

**多职业施法是明确非目标**：单一 `mode/ability/prepared` 无法表达 2024 多职业施法（合并槽位池、多个施法属性、每职业独立准备列表）。`chargen` 现在就是单职业（`Creation.class` 只有一个），v1.6 不扩展。若未来支持，`spells` 块需要拆成每职业子块（`spells.classes: [{class, ability, mode, lists...}]`）并引入合并槽位计算——这是 schema 10 之上的又一结构变化，将走独立的决策与迁移，不在本设计承诺内。

### 3.2 职业映射

| 职业 | 施法属性 | 2014 模式 | 2024 模式 | 2014 数量来源 | 2024 数量来源 |
|------|----------|-----------|-----------|---------------|---------------|
| Bard | CHA | known | prepared | `classes-2014.yaml` 的 `known` 表 + `cantrips` 表 | `classes-2024.yaml` 的 `prepared` 表 + `cantrips` |
| Cleric | WIS | prepared | prepared | `prepared: wis+level` + `cantrips` | `prepared` 表 + `cantrips` |
| Druid | WIS | prepared | prepared | `prepared: wis+level` + `cantrips` | `prepared` 表 + `cantrips` |
| Paladin | CHA | prepared | prepared | `prepared: cha+half`；无戏法 | `prepared` 表；无戏法 |
| Ranger | WIS | known | prepared | `known` 表；无戏法 | `prepared` 表；无戏法 |
| Sorcerer | CHA | known | prepared | `known` 表 + `cantrips` | `prepared` 表 + `cantrips` |
| Warlock | CHA | known（pact 槽） | prepared（pact 槽） | `known` 表 + `cantrips`；`pact(lvl)` | `prepared` 表 + `cantrips`；`pact(lvl)` |
| Wizard | INT | spellbook + prepared | spellbook + prepared | 书 `6 + 2×(level−1)`；准备 `int+level`；`cantrips` | 书 `6 + 2×(level−1)`；`prepared` 表；`cantrips` |

说明：

- 这张表是**当前已跟踪数据**的映射：`tools/talkdnd/data/classes-2014.yaml` 与 `classes-2024.yaml` 已有 `caster` / `cantrips` / `known` / `prepared`；`classdata::ClassDef` 与 `classdata::generate` 已经在用它们。v1.6 不需要重新发明数量表，只需要把“模式”和“法术列表”补上。
- 2014/2024 的“已知 vs 准备”差异不是猜测：2014 的 Bard/Ranger/Sorcerer/Warlock 在 `classes-2014.yaml` 里是 `known`，2024 对应职业在 `classes-2024.yaml` 里是 `prepared`；class pack 的 level rows 也分别有 `spells_known` 与 `prepared_spells`。
- 子职法术的授予语义（始终准备 vs 扩展列表 vs 特性来源）按 §3.9 的 `grant` 字段表达，落在 `classes.<id>.subclasses.<sub>.spells`；`grant = always_prepared` 的条目自动进始终准备列表——不占准备数量，也不能被 `unprepare` 移除。2014 的 Life/Devotion/Land 属 always_prepared，Fiend 属 class_list（可学选项，不自动已知）。
- **基础职业法术表目前不存在，但子职列表存在**：class pack 基础职业的 `data.spells` 是 URL（如 `/api/2014/classes/bard/spells`），不是 id 列表；`tools/talkdnd/data/classes-*.yaml` 也没有 `spells` 字段。v1.6 必须新增基础职业法术表来源（推荐 `classes.<id>.spells`），否则“准备”只能校验数量。同时 2014 子职 pack 已有结构化 `data.spells` 数组（Life 9、Land 56、Devotion 10、Fiend 10，含等级前置），可辅助生成 §3.9 的子职授予数据；2024 子职 pack 没有 spells 数组（已核实），2024 子职列表必须手写并对照 SRD 文本。见 D-2。
- **`spell_ability` 的权威来源**：当前 `progress.rs::spell_ability` 先读 `classes-*.yaml`（`classdata` 的 `spell_ability`），缺失时回退静态 `data.rs` 表。v1.6 确立 `classes-*.yaml` 为唯一权威（新增 `spells`/`ritual`/授予字段时一并对齐），静态 `data.rs` 只作缺失回退；`chargen`/`progress` 在回退发生时打一条 warning，两处不一致时以 `classes-*.yaml` 为准并作为数据修正任务记录。

### 3.3 数量与校验

- `classdata::generate` 已经返回 `g.cantrips`、`g.spells`（`("已准备/可准备", n)` 或 `("已知法术", n)`）、`g.slots`、`g.pact`；`chargen::validate` 已用它们做“太多是 error、太少是 warning”的检查。
- v1.6 复用这些数量，但把“自由文本分类”改为结构化列表：
  - `cantrips.len()` 对比 `g.cantrips`；
  - `known.len()`（known 模式）或 `prepared.len()`（prepared/spellbook 模式）对比 `g.spells.1`；
  - `always_prepared` 不计入；
  - 法术书 `book.len()` 至少为 `6 + 2×(level−1)`（wizard），抄书只能增加。
- 校验时机：`chargen validate`、`chargen sheet`、`talkdnd level-up`、`talkdnd char <name> spells sync`、`talkdnd char <name> prepare/unprepare/scribe`。
- 失败关闭：未知法术 id、法术等级高于当前可施法环级、来源校验失败（不属于基础职业表或任何 §3.9 的已授权来源）、不在法术书、超过准备数量、重复添加、`unprepare` 一个 `always_prepared` 法术，都必须给出明确错误并**不写任何文件**。来源校验按 §3.9 的授予语义执行，不是“只看基础职业表”。
- 旧 `data::is_cantrip` 只作为 legacy 回退；新逻辑以 `spell.level == 0`（或 `tags` 含 `cantrip`）为准，避免 2024 `elementalism` / `sorcerous-burst` 被当成有环法术。

### 3.4 长休 / 升级 / 抄书 / 仪式

| 事件 | known | prepared | spellbook | cantrips | 备注 |
|------|-------|----------|-----------|----------|------|
| 长休 | 不改变已知列表 | 可以替换准备列表；数量按表/公式 | 从书中准备子集；可以替换 | 2024 多数职业可替换一个戏法（按职业数据） | 工具只改列表并写日志；不自动长休、不自动回血/回法术位 |
| 升级 | 按职业表学习新法术；可替换一个（按职业文本） | 准备上限可能增加；选择新准备法术 | 书 +2 个法术；准备上限可能增加 | 数量可能增加；选择新戏法 | `talkdnd level-up` 重算槽位/施法数值；列表变化由玩家选择 |
| 抄书 | 不适用 | 不适用 | 只有 wizard：把法术加入书；花费 `rules.spellcasting.scribe` 的时间/金币；不自动准备 | 不适用 | 需要 DM 确认来源（卷轴/书）；`talkdnd char <name> scribe` |
| 仪式 | 2014 Bard（`ritual: known`）可仪式施放已知法术 | `ritual: prepared` 的职业（2014 Cleric/Druid）可仪式施放已准备法术；2024 所有施法职业按 edition 级规则仪式施放已准备法术（见 §5.3） | 2014 Wizard（`ritual: book`）书内未准备也可施放；2024 Wizard 由 Ritual Adept 覆盖（`ritual_adept: true`） | 不适用（戏法无仪式） | 时长 = 正常施法时间 + 10 分钟；不消耗法术位、不升环；战斗外；`talkdnd char <name> ritual` 只校验与记录 |

**准备时机**：RAW 是长休时替换准备列表。工具不强制“必须刚长休”，但会在 `prepare`/`unprepare` 时写一条日志并提示“这是长休时的选择”；如果存档有世界时间，可建议 `talkdnd time` 记录。D-8 已决定 A（2026-10-28，见 §7）：不强制刚长休，靠提示与日志。

**升级**：`progress.rs::rebuild_class_derived` 已经在新等级重算资源上限、法术位、`spellcasting` 攻击/DC，并保留当前值（按新上限截断）。v1.6 需要在同一路径增加“列表数量/新增选择”的检查；`level-up` 不应静默删除玩家已有的法术。

**抄书**：成本/时间不硬编码。推荐在 `rules.spellcasting` 放 `scribe_hours_per_level`、`scribe_cost_gp_per_level`（common 形状，2014/2024 覆盖）；具体数值由实现任务从 SRD 文本核对后写入。`talkdnd char <name> scribe` 只加书、扣金币（`progress` 的钱袋）、写日志；不自动准备。

**仪式**：资格与来源按 §5.3 的两版模型（edition 级 `rules.spellcasting.ritual`：2024 = `prepared`，2014 = `per-class` 查 `classes.<id>.ritual: none|known|prepared|book`；2024 wizard 另有 `ritual_adept`）；`talkdnd char <name> ritual` 校验“法术有 `ritual: true` + 该版资格满足（2014：职业的 `ritual` 值与列表匹配——known → known 列表、prepared → prepared 列表、book → book；2024：法术在准备列表，Ritual Adept 另允许书内未准备）”，不消耗法术位，写一条“正常施法时间 + 10 分钟”的日志；不自动推进世界时间。2024 仪式不能升环，2014 仪式同样不占槽、不升环。见 D-7。

### 3.5 存档位置

推荐在 `Saves/<slot>/sheets/<id>.yaml` 的 `CharFile` 增加一个可选块：

```yaml
spells:
  version: 1
  mode: prepared          # known | prepared | spellbook
  ability: wis            # 施法属性，冗余存储用于审计；与 classdata 不一致时 fail closed
  cantrips: [guidance, sacred-flame, resistance]
  prepared: [bless, cure-wounds, shield-of-faith]
  known: []               # known 模式使用；prepared 模式为空
  book: []                # wizard 使用；其他职业为空
  always_prepared: []     # 子职自动准备（§3.9 grant=always_prepared）；不计入数量
  arcanum: []             # Mystic Arcanum 6–9 环（warlock，§3.10）；每环至多一个
  legacy: []              # 无法映射的旧自由文本名字
```

- **唯一数据源**：`sheets/<id>.yaml` 的 `spells` 块是列表的唯一来源；Markdown 的 `## 法术` 是生成物/展示，不是数据源。
- **当前值仍在 `party-state.yaml`**：`spell-slot-N` 的 `current`/`max` 继续由 `combat/party-state.yaml` 管；`spells` 块只存“列表与选择”，不存当前法术位。这个分工与 `LetsPlay/docs/character-data.md` 的现有约定一致。
- **`CharFile.version`**：如果 `save-meta` 升 10，`CharFile.version` 可以保持 1（旧二进制在 `save-meta` 就被拒绝）；如果 `save-meta` 保持 9，则必须升 `CharFile.version` 到 2，否则旧版 `charsheet::store` 会重写 YAML 并丢掉 `spells` 块。D-1 已决定 B（2026-10-28，见 §7）：`save-meta` 升 10，`CharFile.version` 保持 1。
- **`chargen.json`**：继续是“建卡中”的状态；确认后 `sheets` 是来源。`Creation.spells` 保留为旧输入兼容，新增 `Creation.spell_lists` 由 `set spells` 自动填充/由 `spells adopt` 填充。

### 3.6 存档 schema：升 10（D-1 已决定 B，2026-10-28）

| 选项 | 做法 | 优点 | 缺点 | 结论 |
|------|------|------|------|------|
| A：保持 9，additive | `spells` 块可选；不迁移 | 无迁移、无备份；旧存档直接加载 | 旧版 `talkdnd` 会忽略未知字段，并在 `charsheet::store` 重写时**静默丢失** `spells`；没有全档门禁；需要把 `CharFile.version` 升 2 才能失败关闭 | 未选择（2026-10-28 决定为 B） |
| B：升 10，带迁移 | `CURRENT_SCHEMA = 10`；整档备份；给每个 sheet 加空 `spells` 块或从 `chargen.json`/正文精确 adopt；写迁移记录 | 旧二进制在 `save-meta` 直接拒绝；整档备份可回退；与 `docs/versioning.md` 的“结构变化 → 次版本 + 迁移”一致 | 迁移代码与测试；需要更新 `docs/PROJECT-CHARTER.md`、`LetsPlay/docs/layout.md`、`CHANGELOG`；`migrate.rs` 的测试期望从 9 改 10 | **已决定（2026-10-28，D-1=B）** |

已决定 B（2026-10-28）的迁移步骤（实现任务 T2，未实现）：

1. `talkdnd migrate --dry-run` 报告 schema 9 → 10、备份位置、将处理的 sheet。
2. 整档备份到 `Saves/_backups/<slot>-<时间>-schema9`（沿用 `migrate.rs::backup_save` 的命名/去重规则）。
3. 对每个 `sheets/*.yaml`：
   - 已有 `spells` 块：只补 `version`/缺省字段，不覆盖玩家列表；
   - 没有 `spells` 块：若 `chargen.json.spells` 存在且 id 匹配，按精确 id/name 映射到 `known`/`prepared`/`book`/`cantrips`；无法映射的写入 `legacy`；
   - 否则从 Markdown body 的 `## 法术` 段解析 `- <名字>` 行，精确映射；无法映射写 `legacy`；
   - 不自动改 `combat` 块的法术 refs（避免改变旧行为）；由 `talkdnd char <name> spells sync` 后续显式生成。
4. `save-meta.schema = 10`，追加迁移记录与会话日志；幂等：已是 10 的存档不再写。
5. 回退：恢复整档备份；`talkdnd migrate --dry-run` 不写文件。

**注意（dirty 保护是新增逻辑）**：现有 `migrate.rs::ensure` 的 dirty 跳过**不覆盖 `sheets/*.yaml`**——它只用 dirty 集合保护台账文件（`add_versions`：`progress.yaml`、reveal、original、party-state）与同伴移动标记（`carry_dirty_flags`）。也就是说，v9→10 若直接对每个 sheet 做 serde 往返重写，会把玩家手改过（integrity manifest 标 dirty）的 sheet 一起重写并丢掉注释/未知字段/手排格式。因此 schema 10 迁移必须**新增** dirty-sheet 保护：迁移前用 `combat_sim::integrity::load`/`changes_against` 取 dirty 集合，对 dirty sheet 只在「能以纯增量方式（例如仅当确认无 `spells` 块且文件解析干净时追加块）安全写入」与「跳过并按 legacy 处理」之间二选一，并在报告中逐条列出；无论哪种选择都要有测试覆盖 dirty sheet 的两种形态（有/无 `spells` 块）。这是 T2 的必交项，不是现有行为。

### 3.7 旧自由文本 `spells` 兼容

| 来源 | 迁移策略 | 失败关闭 |
|------|----------|----------|
| `chargen.json` 的 `Creation.spells` | `set spells` 仍接受自由文本；`spells adopt`/`chargen sheet` 按 id/name 精确映射；映射成功写入对应列表 | 未知/歧义名字写入 `legacy` 并 warning；不猜测 |
| 已确认角色卡的 Markdown `## 法术` | `talkdnd char <name> spells adopt` 解析 `- 名字` 行；只做精确 id/slug/name 匹配 | 未匹配/歧义 → `legacy`，列出原名字；不删除正文 |
| 旧 `spell-slot-*` | 不改名、不改当前值；继续由 `party-state.yaml` 管 | 迁移不重算当前值 |
| 旧 `cast`/`use` | 没有 `spells` 块时不改变行为；有 ref 就能 `cast` | `talkdnd prepare` 在未 adopt 时拒绝，提示先 `spells adopt` |
| 旧 `data::is_cantrip` | 保留为 legacy 回退；新数据优先 `spell.level == 0` | 2024 新戏法不再被误计为有环法术 |

**不自动 adopt**：自由文本可能包含书外法术、中文名、错别字或玩家自创名；自动模糊匹配会制造错误数据。只做精确匹配，其余明确列入 `legacy`，由 DM/玩家用 `talkdnd char <name> spells adopt --map "<原名>=<id>"` 逐条确认。见 D-9。

### 3.8 待探测

- 旧存档是否真的存在“手工补过法术 ref”的角色卡；仓库没有 `Saves/` 内容。见 U-2。
- `chargen.json` 在确认后是否仍保留、以及它是否总能与 `sheets` 对齐。见 U-6。
- 2024 各职业的戏法替换时机是否都能从 class pack 文本稳定解析；不能解析时用 `classes-*.yaml` 显式字段。见 U-3。

### 3.9 法术来源与授予

“不在基础职业法术表 → 一律拒绝”会把合法 SRD 内容挡在门外。校验必须按**来源与授予语义**执行，而不是只看一张基础表。

**来源类型**（每条来源都是数据里显式声明的一条规则，不是引擎里按职业名硬编码）：

| grant 类型 | 含义 | 校验语义 | 数据位置 |
|------------|------|----------|----------|
| `class` | 基础职业法术表 | 可 learn/prepare/记入书；计入数量 | `classes.<id>.spells` |
| `always_prepared` | 子职自动准备（2014 Life/Land/Devotion 等） | 自动进 `always_prepared` 列表，不占数量、不可 `unprepare` | `classes.<id>.subclasses.<sub>.spells[].grant = always_prepared` |
| `class_list` | 子职扩展职业列表（2014 Fiend：加入 warlock 法术列表的选项） | 成为该职业的可选列表成员——可以 learn/prepare，但**不自动已知/准备** | 同上，`grant = class_list` |
| `any_class` | 特性授予的跨职业来源（2014 pack 已核实：Bard class 级 `magical-secrets-1/2/3` 为 10/14/18 级各 2 个、计入 known；Lore 子职 `additional-magical-secrets` 为 6 级 2 个、不计入 known） | 作为该职业列表的扩充选项参与 learn/prepare 校验；计入/不计入数量按特性文本（同上已核实） | class 级 `classes.<id>.features_grants`、子职级 `classes.<id>.subclasses.<sub>.features_grants`：`[{name, from: any_class, level, count}]` |
| `multi_list` | 2024 Magical Secrets（`bard-magical-secrets`）：从 Bard/Cleric/Druid/Wizard 表准备——来源范围已由 pack 原文核实 | 同上，来源限定为指定的几个职业表 | 同上，`from: [bard, cleric, druid, wizard]` |
| `dm_grant` | DM 显式授权（书外法术、奖励法术） | 直接写入列表并记录来源说明；工具不校验职业表 | `spells` 块内条目级 `source: dm` 注记（实现形式 T2 定） |

**已核实的数据事实**：

- 2014 子职 pack 的 `data.spells` 是结构化数组（含 `prerequisites` 等级前置）：Life 9 条、Land 56 条（按地形分环）、Devotion 10 条、Fiend 10 条。这些是 §3.9 数据的候选来源，但 **grant 类型必须按各子职特性文本逐个核对**（Life/Devotion/Land 是 always prepared；Fiend 是 expanded spell list → `class_list`），不能全部压成 `always_prepared`。
- 2024 子职 pack **没有** `spells` 数组（已核实 `content.subclasses` 的 12 个子职均无该字段）；2024 子职法术只能手写并对照 SRD 文本（U-8）。
- Magical Secrets 两个版本都在 class pack 里有特性文本与 id（2014 class 级 `magical-secrets-1/2/3` 与 Lore 子职 `additional-magical-secrets`、2024 `bard-magical-secrets`）；来源范围在特性原文中有 prose 表述（any class / Bard-Cleric-Druid-Wizard，均已核实），但 pack 无结构化字段——来源范围与计入/不计入语义由 `classes-*.yaml` 的授予声明按原文表达。

**失败关闭**：`prepare`/`learn`/`scribe` 校验“该法术 id 属于基础职业表 **或** 该角色职业数据里任一 grant 规则覆盖的法术集合”；没有任何来源数据（`classes.<id>.spells` 缺失且无 grant 声明）时拒绝并提示来源数据缺失——D-2 已决定 A（2026-10-28，见 §7）：v1.6 收录 8 个基础职业表 + 子职授予 + Magical Secrets，完整书职业表不承诺。来源数据与授予类型错误（例如把 Fiend 写成 always_prepared）按数据 bug 处理，`content check`/`talkdnd` 不猜。

### 3.10 契约施法者（Warlock）与 Mystic Arcanum

**契约法术位（Pact Magic）**：

- 现状（代码事实）：Warlock 的 sheet 只有一个资源 `spell-slot-<L>`，L = 契约槽等级（`classdata::pact`：等级 1→1 槽 1 环；2–10→2 槽，环数 `min((lvl+1)/2, 5)`；11–16→3 槽；17+→4 槽，环数封顶 5），由 `chargen.rs` 写入、`progress.rs::rebuild_class_derived` 在升级时重算，recharge 为短休。
- 问题：`srd.rs::spell` 给每个法术写的成本是 `spell-slot-<法术环级>`。若 `spells sync` 原样复制成本，10 级 Warlock（L=5）施放 1 环法术会去扣不存在的 `spell-slot-1`（`spend_cost` 按 resource id 精确查找，直接报错）。
- **设计**：
  1. `spells sync` 在为契约施法者写法术 ref 时，**总是把 `AbilityRef.cost` 覆盖为 `{resource: "spell-slot-L", amount: 1}`**（L 取该角色当前契约槽等级）。现有 `ContentRegistry::resolve_ability` 已支持 ref 成本覆盖（ref.cost 存在时替换 ability.cost），不需要新机制。非契约施法者不写覆盖，沿用 `spell-slot-<环级>`。
  2. 契约施法者施放任何 `spell.level ≤ L` 的法术都消耗 1 个 `spell-slot-L`，且**施法环级视为 L**（契约槽只能按其环级施法；1 环法术也按 L 环生效）。`slot_level` 上下文设为 L。
  3. `cast --slot N` 对契约施法者**拒绝**（错误信息说明契约法术位只能按 L 环施放）；不存在“升环到 L 以上”的路径，因为不存在更高环的契约槽。
  4. `spells` 校验：契约施法者不能准备/学习 `spell.level > L` 的法术；升级使 L 增大时，原已超环的法术保留在列表但标记 `cast 不可用（槽等级不足）`，不自动删除。
- **升级后旧资源 ID 的清理**（已核实的代码事实，无需新增迁移代码，但需要测试固化）：
  - sheet 内：`progress.rs::rebuild_class_derived` 在升级时**删除全部旧 `spell-slot-*` 键**再按新等级重新生成（旧 `current` 只在键名匹配时保留），所以 sheet 侧 L 从 3 升 4 后，`spell-slot-3` 自动消失、`spell-slot-4` 出现。
  - `party-state.yaml` 内：`party.rs::apply` 只对**键名匹配**的资源回填 current（旧 `spell-slot-3` 被忽略，不会误写新战斗者）；下一次 `party::record` 会用当前战斗者资源整体替换该成员记录。因此陈旧条目是无害的、自愈的。T3/T4 各加一条测试：升级 L 3→4 后用真实旧 party-state 施放 4 环法术成功，且旧键被下一次 record 清除。
  - 不写 schema 迁移去清 party-state：它由上述读写路径自愈，强行迁移反而引入回退复杂度。

**Mystic Arcanum（两版 pack 均已核实：2014 有 `mystic-arcanum-6th-level`…`-9th-level` 四条；2024 `warlock-mystic-arcanum` 原文给出 11 级 6 环、13 级 7 环、15 级 8 环、17 级 9 环，长休恢复、升级可替换同环法术，见 U-9）——建模为范围之内**：

- 每个已解锁环级一个独立资源：`arcanum-6`、`arcanum-7`、`arcanum-8`、`arcanum-9`（max 1，recharge long），由 `classdata::generate` 按 `classes.<id>.arcanum: true` 与职业等级生成（2014 与 2024 相同：11/13/15/17 级解锁 6/7/8/9 环，已由 pack 原文核实，U-9）。这是独立资源 + 特性 ref，不是法术位，不占任何 `spell-slot-*`。
- `spells` 块新增 `arcanum: [id, ...]`：每环至多一个法术，必须是该职业法术列表（含 §3.9 授权来源）内 `spell.level = N` 的法术；选择命令复用 `learn`（T3 实现时按列表区分）。
- `spells sync` 为 arcanum 法术写 ref 时覆盖 `AbilityRef.cost = {resource: "arcanum-N", amount: 1}`；`cast` 消耗该资源、**不扣任何法术位**、`slot_level` 上下文设为 N、`--slot` 拒绝。
- 幂等与恢复沿用现有资源/长休机制，不需要新引擎分支。

## 4. CLI / DM 流程

### 4.1 命令面

| 命令 | 新增/现有 | 作用 | 是否结算效果 |
|------|-----------|------|--------------|
| `talkdnd char <名字> spells [--json]` | 新增 | 列出 mode、戏法、已知/准备/法术书、始终准备、arcanum、法术位（含契约槽 L）、legacy；显示数量 `n/max` | 否 |
| `talkdnd char <名字> spells --class-list [--level N]` | 新增 | 列出该职业当前可选的职业法术（数据缺失时明确说“职业表未收录”） | 否 |
| `talkdnd char <名字> prepare <法术>` | 新增 | 把法术加入 `prepared`；校验职业表/书/等级/数量 | 否 |
| `talkdnd char <名字> unprepare <法术>` | 新增 | 从 `prepared` 移除；`always_prepared` 拒绝 | 否 |
| `talkdnd char <名字> learn <法术>` | 新增 | known 模式加入 `known`；按升级/职业表校验 | 否 |
| `talkdnd char <名字> scribe <法术> [--hours N] [--cost-gp N]` | 新增 | wizard 抄书：加入 `book`，扣金币/记时间；不准备 | 否 |
| `talkdnd char <名字> ritual <法术>` | 新增 | 校验仪式资格（§5.3 两版语义）/列表；不消耗法术位；写“正常施法时间 + 10 分钟”日志 | 否（效果由 DM 叙述） |
| `talkdnd char <名字> spells adopt [--map 原名=id]` | 新增 | 把旧自由文本/正文名字精确迁入列表；未匹配进 `legacy` | 否 |
| `talkdnd char <名字> spells sync [--dry-run]` | 新增 | 按列表重建角色卡 combat 块的 `actions`/`features` 法术 refs（识别条件与误删保护见 §4.2；契约施法者覆盖 ref 成本为 `spell-slot-L`，arcanum 覆盖为 `arcanum-N`） | 否 |
| `talkdnd char <名字> use slotN` | 现有 | 只扣法术位/资源；用于手动/叙述型法术 | 否 |
| `combat-sim cast <谁> <法术> [目标...] [--slot N] [--material ...] [--ignore-components]` | 现有，扩展 | 唯一机械结算入口；动作/附赠/反应、法术位、专注、效果 | **是** |
| `combat-sim use <谁> <法术/攻击> ...` | 现有 | 攻击或能力的统一入口；法术仍走 `use_ability` | **是** |
| `combat-sim content show <法术>` | 现有 | 查看 `spell` 元数据、components、ritual、upcast、manual | 否 |
| `combat-sim content list --kind ability --tag spell` | 现有 | 列出所有法术条目 | 否 |
| `combat-sim status --json` | 现有 | 资源、专注、状态；用于查看法术位/专注 | 否 |

**不做**：`talkdnd char <名字> cast`。如果将来需要战斗外施法，应让 `combat-sim` 在临时 state 上执行同一个 `use_ability`，而不是在 `talkdnd` 里复制效果结算。见 D-5。

### 4.2 如何复用现有 `use` / `cast`

1. **准备列表决定 refs**：`talkdnd char <名字> spells sync` 根据 `spells` 块生成角色卡 combat 块的 `actions`/`features` 法术 refs：
   - known：`known` + `cantrips` + `always_prepared` + `arcanum`；
   - prepared：`prepared` + `cantrips` + `always_prepared` + `arcanum`；
   - spellbook：`prepared` + `cantrips` + `always_prepared` + `arcanum`（书本身不是可施法列表，除非已准备）。
   - 契约施法者的所有法术 ref 覆盖成本为 `spell-slot-L`，arcanum ref 覆盖为 `arcanum-N`（§3.10）。
2. **“spell refs”的稳定识别条件与误删保护**（`sync` 的删改只作用于受管集合）：
   - **受管集合** = 目标能力 id ∈ 该 sheet `spells` 块各列表的并集（`cantrips ∪ known ∪ prepared ∪ always_prepared ∪ arcanum`）的 refs。这个集合由列表本身定义，与内容数据是否带 `spell` 元数据无关——旧 pack 没有 `spell` 字段也不会误判。
   - **只增删改受管集合**：目标 id 在 registry 中存在、可识别为法术能力（`spell` 元数据或 `spell` tag），但**不在**列表并集里的 refs（例如玩家手工补的旧 ref）**保留不动**，并在日志中逐条列出为“未受管 ref，未修改”。
   - `sync --dry-run` 打印将要新增/移除/更新（含成本覆盖）的 ref 清单，不写文件；正常执行也逐条记录增删结果。
   - 旧内容缺 `spell` 元数据时，列表成员资格仍足以识别（列表来自 §3.9 的来源校验）；不依赖 `AbilityRef` 上的猜测性标记。
3. **引擎仍然只认 refs**：`find_owned_ability` 继续只查 `actions`/`features`；因此“未准备”在引擎侧表现为“没有该 ref”，`cast` 报 `has no ability matching`。不需要在引擎里新增“准备列表”字段，也不需要第二套执行器。
4. **`cast` 扩展**：默认扣除 `Ability.cost`（或 `AbilityRef.cost`）指定的资源；`--slot N` 显式改为扣除 `spell-slot-N`（契约施法者与 arcanum 拒绝 `--slot`，见 §3.10/§5.5）；`--material "<文本>"` 只是**声明**：要求非空并原样写入日志（“已声明材料：<文本>”），不与 `MaterialComponent.text` 做文本匹配、不查库存——文本/库存匹配不在 v1.6（D-3）；`--ignore-components` 是 DM 显式越权并写日志。
5. **`use` 不变**：`use` 仍先找攻击再找能力；法术走 `use_ability`。`heal --slot` 仍是资源助手，不是法术执行器。
6. **`talkdnd` 不结算**：`prepare`/`unprepare`/`scribe`/`ritual` 只改列表、资源或日志；不调用 `apply_effects`，不写 HP/条件。仪式不经 `combat-sim` 结算（`combat-sim cast` 不提供 `--ritual`），两处口径一致。

### 4.3 稳定输出与错误语义

| 场景 | 输出 | 退出码 | 写入 |
|------|------|--------|------|
| `spells` 文本 | 头行 + 每个列表一行，按法术等级、id 排序；数量 `n/max` | 0 | 无 |
| `spells --json` | 固定键：`mode`、`ability`、`cantrips`、`known`、`prepared`、`book`、`always_prepared`、`arcanum`、`legacy`、`slots`、`counts` | 0 | 无 |
| `prepare` 成功 | `准备 <id>（prepared n/max）` | 0 | 原子写 sheet；一行会话日志 |
| `prepare` 已准备 | `已准备 <id>（prepared n/max）` | 0 | 无（幂等） |
| `unprepare` 未准备 | `未准备 <id>（prepared n/max）` | 0 | 无（幂等） |
| `prepare` 未知/来源校验失败（§3.9）/超数量/不在书 | `error: ...`，说明原因与补救命令 | 1 | 无 |
| `scribe` 成功 | `抄录 <id> → 法术书（n）；花费 X gp、Y 小时；未准备` | 0 | 原子写 sheet + 金币 + 日志 |
| `scribe` 非 wizard/已在书/金币不足 | `error: ...` | 1 | 无 |
| `ritual` 成功 | `仪式 <id>（正常施法时间 + 10 分钟，不消耗法术位）` | 0 | 日志；不改槽位 |
| `ritual` 非仪式/无资格/不满足该版来源要求（2024 未准备且非 Ritual Adept；仅魔祈授予仪式资格的角色按 D-12 拒绝，DM 手动） | `error: ...` | 1 | 无 |
| `combat-sim cast` 成功 | 现有日志（`X casts Y`、扣费、豁免/伤害/治疗）+ 新元数据行（如有） | 0 | 战斗 state 正常保存 |
| `combat-sim cast` 未拥有/未命中/无槽/材料缺失/不能升到该环/契约施法者带 `--slot`/arcanum 带 `--slot` | `Error: ...`，含法术、槽位、材料与补救 | 1 | 不保存半成品 |

约定：

- 0 = 成功（包括幂等 no-op）；1 = 运行时/数据错误；2 = clap 用法错误（现有 CLI 行为）。不要为新命令引入第三套退出码。
- 文本输出保持一行一条状态；`--json` 不混入中文提示，键名/顺序稳定。
- 所有 `talkdnd char` 写操作走现有 `atomic_write`/`commit` 路径；任何校验失败都不写文件（与 `charsheet` 的 batch 原子性一致）。
- `cast` 的现有成功日志不要改写；新信息只**追加**，避免破坏 DM 习惯与现有测试。

### 4.4 战斗外施法 / 仪式

- 战斗外机械结算（治疗、伤害、条件）当前没有 `--state` 就无法走 `combat-sim cast`。v1.6 推荐：
  - 叙述/效用法术：`talkdnd char <名字> use slotN` 扣法术位 + DM 叙述；需要治疗/条件时用现有 `talkdnd char heal`/`condition` 手动记录；
  - 仪式：`talkdnd char <名字> ritual <法术>` 只校验与记日志，不自动推进时间；
  - D-5 已决定 A（2026-10-28，见 §7）：v1.6 战斗外施法手动记录，不自动结算；若将来要求战斗外自动结算，另开任务让 `combat-sim` 用临时 state 跑 `use_ability`，不在 `talkdnd` 里写第二套效果。
- 这条边界是**有意的**：v1.6 的目标是“施法核心”，不是“所有场景都能自动结算”。

### 4.5 无第二执行器检查清单

- [ ] `talkdnd` 不调用 `apply_effects` / `use_resolved_ability` / `use_ability`。
- [ ] `talkdnd` 不写 HP、临时 HP、条件、死亡豁免；这些仍走 `charsheet`/`party-state` 的既有命令。
- [ ] `talkdnd char use slotN` 只扣资源；不根据法术 id 推断效果。
- [ ] 仪式只由 `talkdnd` 校验与记录；`combat-sim cast` 不提供 `--ritual`，不结算仪式效果（与 §4.1/§5.3/`docs/PLAN.md` 同一口径）。
- [ ] `combat-sim cast` 与 `use` 共用 `use_ability` → `use_resolved_ability`；没有第二条效果解析路径。
- [ ] `heal --slot` 仍是资源助手；不要把它扩成“治疗法术执行器”。
- [ ] `content show` 只读；不执行。

## 5. 成分、仪式与常见效果

### 5.1 V / S / M 校验

| 成分 | 规则要点（两版共同） | v1.6 的硬校验 | 说明 |
|------|----------------------|----------------|------|
| V 言语 | 必须能说话；沉默/失能不能施法 | 数据完整性 + 展示；引擎没有 `silenced` 条件，暂不硬判 | `content show`/`spells` 显示 V；DM 裁定沉默 |
| S 姿势 | 至少一只手自由；器材/盾牌可占用 | 数据完整性 + 展示；引擎没有手部/装备栏，暂不硬判 | 不假装引擎知道手是否空 |
| M 材料 | 材料包/器材可替代无价格材料；有价格或消耗的材料必须具体准备 | **有价格门槛或 `consumed: true` 时，`cast` 必须收到 `--material "<文本>"`**（要求非空），否则失败 | `--material` 是**声明**：要求非空并原样写日志，不与 `MaterialComponent.text` 做文本匹配、不查库存；文本/库存匹配不在 v1.6（D-3） |
| 器材/材料包 | 可替代无价格的材料成分 | `spell.components.material.cost_gp == None && !consumed` 时默认有器材/材料包；不要求 flag | 2024 器材规则以数据/文本为准 |
| 材料消耗 | `consumed: true` 施法后消耗 | `cast` 记录“材料已消耗”；`talkdnd` 可后续扣物品；v1.6 不自动从物品栏删除 | 见 D-3 |

**为什么不做完整手部/库存模型**：引擎没有装备栏（v1.5 已知限制），角色卡物品是自由文本；强行做会引入大量误判。v1.6 只对“有价格/会消耗”的材料做硬性声明检查，其余由 DM 按桌规处理。`--ignore-components` 是 DM 显式越权，必须写日志。

### 5.2 材料字段与数据

- `MaterialComponent.text`：SRD 文本（例如“a diamond worth 300 gp”），用于展示与 `--material` 匹配。
- `MaterialComponent.cost_gp`：有价格门槛时填写；没有就 `None`。
- `MaterialComponent.consumed`：施法后消耗。
- `spell.components.material: None`：不需要材料。
- `content check`：`cost_gp`/`consumed` 为真但 `text` 为空 → error；`material` 存在但 `components.verbal/somatic` 都 false 且没有文本 → warning。
- `talkdnd char <名字> spells` 显示材料文本与“昂贵/消耗”标记；`combat-sim content show` 显示同样字段。
- 库存自动扣减不在 v1.6；如果所有者要求，需另开任务并定义物品 id/匹配规则。

### 5.3 仪式（两版分开建模）

**资格模型**：单一 `ritual_casting` 布尔无法表达两版差异。按 edition 分层：

- `rules.spellcasting.ritual`（edition 级）：2024 覆盖为 `prepared`——已准备 + Ritual 标签即可仪式施放，这是 edition 规则，不依赖任何职业特性（glossary 原文已核实，见下表）；2014 为 `per-class`——由职业特性决定，查 `classes-2014.yaml` 的 `classes.<id>.ritual: none | known | prepared | book`（仪式施放时法术必须在哪个列表）。
- 2024 wizard 另有 `classes.<id>.ritual_adept: true`——书内未准备的法术也可仪式施放（Ritual Adept）。它是 edition 规则的例外，不是仪式资格的来源。

**两版语义**（2014 首要来源 class pack 特性文本；2024 已由 prose pack 的 glossary 原文核实；PDF 只用于 pack 未覆盖的逐字差异）：

| 版本 | 规则 | 对应数据 |
|------|------|----------|
| 2014 | 职业特性授予（pack 已核实）：Bard=known、Cleric/Druid=prepared、Wizard=book（wizard 不要求已准备）；pack 的 class 数据中只有这四个职业有 Ritual Casting 特性 | `bard: known`、`cleric: prepared`、`druid: prepared`、`wizard: book`，其余 `none`（Warlock 经魔祈的仪式见 D-12，v1.6 数据为 `none`） |
| 2024 | 已准备 + Ritual 标签即可仪式施放——edition 级规则，不依赖职业特性（glossary `rule-2024-rules-glossary-ritual` 原文已核实：“If you have a spell prepared that has the Ritual tag, you can cast that spell as a Ritual…”）；Ritual Adept（wizard 特性，`wizard-ritual-adept` pack 已核实）例外：书内未准备也可 | 2024 覆盖 `rules.spellcasting.ritual: prepared`；`classes-2024.yaml` 不写职业级 `ritual` 字段；wizard 另有 `ritual_adept: true` |

**特性/魔祈授予的仪式（D-12，v1.6 非目标）**：2014 pack 的魔祈文本也授予仪式施法——`eldritch-invocation-book-of-ancient-secrets`（依赖 Pact of the Tome 的 Book of Shadows：把选定的两个 1 环仪式法术写入书并可作为 ritual 施放，另可把已知的带 ritual tag 的 warlock 法术作为 ritual 施放；抄录新仪式 2 小时/环 + 50 gp）、`pact-of-the-chain`（find familiar 可作为 ritual 施放）。v1.6 不建模魔祈选择，因此数据模型没有位置表达这些角色级仪式资格；Warlock 的 `ritual: none` 只表示“无职业级仪式特性”，不是断言 SRD 中 Warlock 无法仪式施法。是否引入角色级 `ritual_grants`（来源限定为 invocation 文本）由 D-12 决定；在此之前 `talkdnd ritual` 对此类角色失败关闭拒绝，DM 手动裁定并记日志。

**时长与升环**：

- 仪式施法时间 = **该法术的正常施法时间 + 10 分钟**（两版相同）。 Detect Magic（1 动作）的仪式约 10 分钟；施法时间本身为分钟/小时的法术仪式施放按“正常 + 10 分钟”计。所有“固定 10 分钟”的表述都以本条为准（§3.4、§4.1、§4.3 已同步）。
- **仪式不占法术位、也不能升环**：没有槽位参与，两版仪式都以法术基础环级施放；`talkdnd ritual` 不扣任何资源，`cast --slot` 与仪式无关。
- 仪式可以专注（如 Detect Magic 的 10 分钟版本按两版文本确定持续时间，数据逐版）。

**执行边界（与 §4.1/§4.5/`docs/PLAN.md` 一致）**：

- `talkdnd char <名字> ritual <法术>` 是唯一仪式入口：校验 `spell.ritual == true` + 该版资格满足（2014：职业 `ritual` 值与法术所在列表匹配；2024：法术在准备列表，Ritual Adept 另允许书内未准备）+ 写“正常施法时间 + 10 分钟”日志；**不结算效果、不推进世界时间**。
- `combat-sim cast` **不提供 `--ritual`、不结算仪式**；仪式效果由 DM 叙述或手动命令记录。
- 如果仪式法术需要材料，仍按 5.1 的“有价格/消耗”声明规则；仪式不因为“不耗槽”而免材料声明。

### 5.4 专注与打断

现有实现已经覆盖，v1.6 不重写：

- `Ability.concentration` → `begin_concentration`；新专注替换旧专注，并清掉由旧专注维持的条件。
- 受伤 → `concentration_damage_check`：DC = `max(10, damage / 2)` 的 CON 豁免；失败 `break_concentration`。
- **当前代码实际自动结束专注的情形**：死亡/0 HP（`on_death` 清理来源为该施法者的专注条件）、受伤豁免失败、被新专注替换、以及长休清理。**引擎不会因为“失能/昏迷”本身自动断专注**（`is_incapacitated` 只拦截动作，不做专注清理）——上一版把“失能、休眠”列成自动结束项超出当前代码支持，已修正；失能时的专注由 DM 按 SRD 裁定，引擎不假装处理。
- Ready：v1.5c 的准备法术在设置时支付并开始专注，触发不再重复支付；专注被打断后准备法术不能释放且不退槽（已知限制）。
- v1.6 新增的 `upcast`/成分/仪式不改变上述语义；`cast --slot` 仍走同一个 `begin_concentration`。若所有者要求引擎按失能自动断专注，属于引擎行为变更，另立任务并在章程记录，不夹带在 v1.6。

### 5.4.1 自源范围解析（已交付）

`target: self` 且带 `area` 的锥/立方/直线/扩散不再把效果套在施法者身上：引擎取区域内的其他生物逐个结算，施法者被排除。方向性形状按「施法者格 → 命令行给出的瞄准生物格」的主轴定朝向；没有锚点、也没有已存朝向时失败关闭并给出用法。纯区域图场景无法表达形状，按半径近似并写一行日志；点中心范围（`target: zone`）用生物名或 `x,y` 作中心。仅含 `Note` 效果的 self+area 仍走原来的手动路径。

### 5.5 升环与戏法成长

- `spell.upcast.dice_by_level`：槽位等级 → 主伤害/治疗骰表达式；`cast --slot N` 选择 N 后：
  1. 校验 N ≥ `spell.level`（戏法不能升环）；
  2. 扣 `spell-slot-N`（`--slot` 显式覆盖 `Ability.cost`/`AbilityRef.cost` 的资源名；只影响扣费资源，环级上下文仍为 N）；
  3. 若表中有 N，用该骰子替换**主伤害/治疗效果**的骰子；若表中没有 N 且 N > `level`，失败关闭（数据不完整，不猜）；
  4. 若法术没有 `upcast`，N > level 时允许施法但只产生基础效果，并记录“该法术未建模升环”；
  5. `slot_level` 上下文设为 N，供 `{slot_level}` 与 `Predicate::SlotLevelMin` 使用。
- **契约施法者（Warlock）**：`--slot` 拒绝（§3.10）；无 `--slot` 时按 ref 覆盖成本扣 1 个 `spell-slot-L`，`slot_level` 上下文 = L，骰表按 L 选（若表中有 L）。契约槽不存在 L 以上的环，所以永远不会走到“表中无 N”的升环失败路径。
- **Mystic Arcanum**：消耗 `arcanum-N`（ref 成本覆盖），不扣法术位；`--slot` 拒绝；`slot_level` 上下文 = N = `spell.level`，不加骰（arcanum 法术不升环）。
- `spell.cantrip_scaling.dice_by_character_level`：角色等级 → 主伤害骰；`cast` 无槽，按角色等级选最高不超过当前等级的 key；没有表则用基础骰。
- **只替换主效果**：`AttackEffect.damage` 的第一项、`SaveEffect.on_fail` 中的第一个 `Damage`、或 `HealEffect`。多段/多目标/特殊成长仍 `manual`；`content check` 对“有 `upcast` 但找不到主伤害/治疗”给 warning。
- 2014/2024 的数值差异全部在 `dice_by_level` / `dice_by_character_level` 数据里；引擎不写“每级 +1d8”之类的规则。

### 5.6 常见效果覆盖矩阵

| 法术类别 | 现有 `Effect` | 需要新 effect？ | v1.6 处理 | 例子 |
|----------|---------------|-----------------|-----------|------|
| 攻击骰 + 伤害 | `Attack` | 否 | 结构化数据 | Fire Bolt、Guiding Bolt |
| 豁免 + 伤害/半伤 | `Save { half, on_fail }` | 否 | 结构化数据 + `AreaSpec` | Fireball、Burning Hands |
| 自动命中伤害 | `Damage { repeat }` | 否 | 结构化数据 | Magic Missile |
| 治疗 | `Heal` | 否 | 结构化数据 | Cure Wounds、Healing Word |
| 条件/增益/减益 | `ApplyCondition` + `Modifier` | 否 | 结构化数据；复杂buff仍 manual | Bless、Bane、Sanctuary |
| 强制移动 | `ForcedMove { distance, direction }` | 否 | 结构化数据；放在 `Save.on_fail` 下 | Thunderwave、Gust of Wind |
| 召唤 | 无 | 暂不新增 | `Note` + `manual` | Conjure Animals |
| 变形 | 无 | 暂不新增 | `Note` + `manual` | Polymorph |
| 传送 | 无 | 暂不新增 | `Note` + `manual` | Misty Step |
| 持续区域/墙 | 无（`AreaSpec` 只用于瞬时区域） | 暂不新增 | `Note` + `manual`；设计见 §11 | Wall of Fire、Spirit Guardians |
| 幻术/侦查/社交 | `Note` / `manual` | 否 | manual | Minor Illusion、Detect Magic |
| 反制/解除 | 无（没有 `on_spell_cast` trigger） | 暂不新增 | manual；`dispel-magic` 设计见 §10 | Counterspell、Dispel Magic |
| 复活 | 无 | 暂不新增 | manual | Revivify |
| 睡眠 HP 池 | 无 | 暂不新增 | 2014 manual；2024 用 `Save` + `ApplyCondition`（已有数据） | Sleep |

**#484 之后补记（不展开）**：下表两行已由 `engine/abilities.rs` 交付，不是新效果类型，仍复用 `AreaSpec`、`Save`、`Damage`、`ApplyCondition`。它们只决定**瞬时**范围打谁；持续区域仍 manual，契约见 §11。

| 类别 | 现有 `Effect` / 目标 | 需要新 effect？ | 现状 | 例子 |
|------|----------------------|-----------------|------|------|
| 自源范围（锥/立方/直线/扩散） | `TargetType::SelfTarget` + `area` | 否 | 区域内其他生物逐个结算，施法者排除；方向由瞄准生物决定（`self_source_area_members`，`:538`） | Burning Hands、Thunderwave |
| 点中心范围 | `TargetType::Zone` + `area` | 否 | 生物名或 `x,y` 作中心（`resolve_area_center`，`ready.rs:823`） | Fireball、Web |

**结论**：v1.6 不新增 `Effect` 变体。能用现有 14 种表达的就结构化；不能表达的明确 `manual`，不假装自动结算。#484 没有改变这条结论，只把“区域成员选择”做对。

### 5.7 2014 / 2024 差异（执行层）

| 主题 | 2014 | 2024 | 引擎是否分支 |
|------|------|------|--------------|
| 施法动作名 | action | Magic action | 否，映射到 `Activation::Action` |
| Cure Wounds | `1d8+mod` | `2d8+mod` | 否，数据 |
| Sleep | HP 池 5d8，无豁免 | 5 尺球，WIS 豁免/失能 | 否，数据 |
| 职业模式 | 部分 known | 全部 prepared/spellbook | 否，`classes-*.yaml` |
| 准备数量 | 公式 | 表 | 否，`classes-*.yaml` |
| 仪式资格 | 职业特性：Bard=known、Cleric/Druid=prepared、Wizard=book（pack 已核实）；魔祈授予的仪式不在 v1.6（D-12） | edition 级规则：已准备 + Ritual 标签，不依赖职业特性（glossary 已核实）；wizard 的 Ritual Adept 另允许书内未准备（pack 已核实） | 否，`rules.spellcasting.ritual`（2024）/ `classes-2014.yaml` 的 `ritual`、2024 wizard 的 `ritual_adept` |
| 材料/成分 | 逐法术 | 逐法术 | 否，数据 |
| 升环骰表 | 逐法术 | 逐法术 | 否，数据 |

**#484 之后的执行层现状（一行）**：自源范围与点中心范围已由同一套 `AreaSpec` + `space::area_cells` 解析，2014/2024 的差异只体现在数据（`target` 类型、`shape`、`radius`、`width_ft`）；引擎仍没有 edition 分支。持续区域的 2014/2024 差异留到 §11 的逐法术矩阵。

### 5.8 什么时候需要新 effect

只有当“现有 14 种 + manual”无法表达且该类别在 v1.6 验收范围内时，才考虑新 effect。建议的后续候选（不在 v1.6）：

- 持久区域/墙（需要区域生命周期）；
- 召唤/变形（需要 creature template 与替换 statblock）；
- 传送（需要空间目标与合法性）；
- 反制/解除（需要 `on_spell_cast` 反应触发器）；
- HP 池睡眠（2014）。

这些都要单独任务、单独验收，不能塞进“施法核心”。

### 5.9 同回合限制与长施法（范围决策 D-11，已决定 A）

这两组规则真实存在且属于施法语义，v1.6 不实现引擎强制，但必须在范围上显式表态（这是对上一轮“只谈战斗外结算”的范围修正）：

**规则内容**（实现前按玩家自备 SRD 文本逐字核对，见 U-8）：

- **2014 同回合限制**：用附赠动作施法后，本回合不能再施法，唯一的例外是施法时间为 1 动作的戏法（逐字文本仍按 U-8 核对）。
- **2024 同回合限制**：每个回合只能用一个法术位施放一个法术（cantrip 不受此限）。
- **长施法（施法时间超过 1 动作，分钟/小时级）**：施法者必须在其后每个回合用一个动作继续施法并全程维持专注；若专注被打断或放弃，施法失败且**不消耗法术位**；重新尝试须从头开始。2014 与 2024 语义一致（细节措辞以文本核对为准）。

**v1.6 范围**（D-11 已决定 A，2026-10-28，见 §7 与章程）：

- 引擎不建立“本回合已施法术”记账，也不实现长施法的跨回合状态机。
- `combat-sim cast` 对 `spell.casting_time.unit` 为 `minute`/`hour` 的法术**失败关闭拒绝**——理由是“战斗轮内无法完成施法”，属于施法时间语义，与战斗外结算决策 D-5 无关。
- 同回合限制与跨回合长施法由 DM 手动结算；`LetsPlay/docs/spellcasting.md`（T5）写明这两条规则的 DM 指引与典型例子。
- D-11 已决定 A（2026-10-28）：引擎不强制同回合限制与长施法；若将来要求引擎强制（原选项 B/C 方向），另立任务：需要回合级施法记账（状态机 + 测试），并在章程记录行为变化。T4 的 AC 按 D-11 已选分支定稿（见 §6.2 T4）。

> **口径更新（2026-12-04，§9）**：同回合限制已由后续任务实现（`engine/abilities.rs::check_spell_turn`），长施法已由 #439 / #445 实现为跨探索与战斗的持久进度（`long_cast.rs`）；战斗内直接 `cast` 分钟/小时法术仍失败关闭。上一段保留为 2026-10-28 的决定记录。

## 6. 任务拆分

### 6.1 总览

| 任务 | 单一目标 | 依赖 | 可并行 | 主要路径 |
|------|----------|------|--------|----------|
| T1 | 法术元数据 `SpellMeta` + SRD 导入 + content check | 无 | 无（T2/T4 的前置） | `tools/combat-sim/src/content/schema.rs`、`srd.rs`、`srd_pack.rs`、`content/check.rs`、测试、`tools/combat-sim/docs/COMBAT-SPELLS.md` |
| T2 | `talkdnd` 列表模型、存档块、schema 迁移（按 D-1） | T1 | 与 T4 可并行实现，合并串行 | `tools/talkdnd/src/{classdata,chargen,charsheet,migrate,progress,data}.rs`、`tools/talkdnd/data/classes-*.yaml`、测试、`LetsPlay/docs/{chargen,character-data}.md`、`LetsPlay/docs/layout.md`、`docs/PROJECT-CHARTER.md`、`CHANGELOG.md`（后三项按 D-1/发布需要） |
| T3 | 列表 CLI、角色卡 refs、建卡/升级接入 | T2 | 与 T4 可并行实现，合并串行 | `tools/talkdnd/src/{lib,charsheet,chargen,progress,classdata}.rs`、测试、`docs/PROJECT-CHARTER.md` |
| T4 | `combat-sim` 施法结算：槽位/升环/成分/契约与奥术 | T1 | 与 T2/T3 代码并行 | `tools/combat-sim/src/{engine,cli}.rs`、`tests/combat_spells.rs`、`docs/PROJECT-CHARTER.md` |
| T5 | 常见法术数据、DM/玩家文档、章程 | T1、T3、T4 | 数据编写可在 T4 前开始，合并最后 | `LetsPlay/Rules/combat/{2014,2024}/spells.yaml`、`LetsPlay/docs/spellcasting.md`、`LetsPlay/AGENTS.md`、`tools/combat-sim/docs/COMBAT-SPELLS.md`、`tests/real_content.rs`、`docs/PROJECT-CHARTER.md` |

> **并行口径**：T2/T3 都改 `talkdnd`，必须串行；T4 只改 `combat-sim`，可与 T2/T3 的代码工作并行。T2/T3/T4/T5 都把 `docs/PROJECT-CHARTER.md` 列入允许路径（LIVING CHARTER：行为变更同 PR 更新章程）；同一文件不能并行合并（见 6.3）。T2 是否需要 `CHANGELOG.md`/`LetsPlay/docs/layout.md` 取决于 D-1：选 B（升 10）时 layout.md 的 schema 描述与发布说明必须同 PR 更新；选 A（保持 9 + `CharFile.version` 2）时至少更新 `docs/PROJECT-CHARTER.md` 与用户文档。

### 6.2 任务详情

#### T1 — 法术元数据与 SRD 导入

**目标**：给 `Ability` 增加可选 `spell: SpellMeta`，让 SRD 导入和 `content check` 能读写法术元数据；不改变任何执行结果。

**依赖**：无。**可并行**：无；T1 是 T2/T4 的前置。

**允许路径**：

- `tools/combat-sim/src/content/schema.rs`
- `tools/combat-sim/src/srd.rs`
- `tools/combat-sim/src/srd_pack.rs`
- `tools/combat-sim/src/content/check.rs`
- `tools/combat-sim/tests/srd.rs`
- `tools/combat-sim/tests/srd_pack.rs`
- `tools/combat-sim/tests/content.rs`
- `tools/combat-sim/docs/COMBAT-SPELLS.md`（新建）

**禁止**：引擎执行路径（`engine.rs`/`cli.rs`）、规则数据、`talkdnd`、存档 schema、Cargo/CI。

**验收标准**：

1. `Ability` 增加 `spell: Option<SpellMeta>`，所有字段 serde default + `skip_serializing_if`；没有 `spell` 的旧 YAML/pack 按原样加载，序列化不新增空字段。
2. `srd.rs::spell` 在输入含 `components`/`ritual`/`higher_level`/`school`/`level`/`casting_time`/`range`/`concentration` 时填充 `spell`；缺失字段保持 `None`/默认，不 panic。
3. `srd_pack::import_spells` 输出仍为 `abilities`；`Ability` 的旧字段与 `manual` 不变。
4. `content check` 对 `spell` 做 2.5 列出的检查；旧内容 0 error；新字段不一致时 error/warning 符合定义。
5. 不改变 `content_hash` 之外的行为；旧 pack 仍加载；`spell: None` 时 `content show` 不报错。
6. 测试覆盖：完整法术、缺字段法术、旧 pack、tag/字段不一致、升环表 key 校验。
7. `cargo test --manifest-path tools/combat-sim/Cargo.toml` 通过；两版 `content check` 0 error。

**证据**：`git diff`、`cargo test` 输出、`combat-sim content check` 两版退出码、测试名。

**风险/回退**：

- `deny_unknown_fields` 使旧二进制拒绝新 pack；这是失败关闭，需在发布说明写清“pack 与二进制同版本”。回退：revert schema/导入提交；旧 pack 不变。
- 上游字段缺失导致大量 `spell: None`；`content check` 只 warning，不阻塞。回退：数据可后续补，不需要回退代码。
- 重新生成 tracked SRD pack 会产生大 diff；如果本机没有上游 5e-database JSON，T1 只交 schema/导入/测试，pack 重新生成留给有数据的环境（在 PR 证据里注明）。

**结构化场景字段**：

- `invariants`：`spell` 是可选字段，`None` 时旧行为逐字节不变；`use`/`cast` 执行结果不因 T1 改变；旧 pack/旧 YAML/旧角色卡零迁移可加载。
- `negative_cases`：`spell.level` ≠ `slot_level` → error；`cost.resource` ≠ `spell-slot-{level}` → error；`upcast` key < `level` → error；旧二进制读新 pack → 拒绝（deny_unknown_fields，失败关闭）。
- `migration_cases`：N/A——T1 不迁移任何存档/内容；旧内容按 `spell: None` 加载即目标行为（在 PR 证据中说明）。
- `integration_paths`：`content/loader.rs` 的 pack→普通文件覆盖顺序不变；`content show`/`content list` 展示新字段；`srd.rs::spell`/`srd_pack.rs` 导入管线；`content_hash` 变化。
- `unverified_assumptions`：上游 JSON 是否含 `classes`/`school`/`components` 全字段（U-1）；带 `spell` 的 pack 在两版 `content check` 的容忍度（U-4）。T1 交付时逐条给出验证结果或维持警告级别。

#### T2 — `talkdnd` 列表模型、存档块与迁移

**目标**：在 `sheets/<id>.yaml` 增加 `spells` 块，定义 known/prepared/spellbook/cantrip/always_prepared/arcanum/legacy；按 D-1 实现 schema 迁移（B：9→10 带备份与 dirty-sheet 保护；A：保持 9 + `CharFile.version` 2 失败关闭）与旧自由文本兼容；不新增用户命令。

**依赖**：T1（`SpellMeta` 字段与 `content check` 语义）。**可并行**：与 T4 代码并行；与 T3 串行（同 crate/文件）。

**允许路径**：

- `tools/talkdnd/src/classdata.rs`
- `tools/talkdnd/src/chargen.rs`
- `tools/talkdnd/src/charsheet.rs`
- `tools/talkdnd/src/migrate.rs`
- `tools/talkdnd/src/progress.rs`
- `tools/talkdnd/src/data.rs`
- `tools/talkdnd/data/classes-2014.yaml`
- `tools/talkdnd/data/classes-2024.yaml`
- `tools/talkdnd/tests/cli.rs`（或新增 `tests/spells.rs`）
- `LetsPlay/docs/chargen.md`
- `LetsPlay/docs/character-data.md`
- `LetsPlay/docs/layout.md`（仅当 D-1 选 B：schema 布局描述随迁移同 PR 更新）
- `docs/PROJECT-CHARTER.md`（schema/施法列表决定记入 Decision Log）
- `CHANGELOG.md`（仅当 D-1 选 B：schema 升级属次版本变化，发布说明需要的条目随 PR 准备）

**禁止**：`lib.rs` 的 CLI 路由（T3）、`combat-sim` 源码、规则数据（`LetsPlay/Rules/combat/**`，T5）、Cargo/CI。

**验收标准**（含按 D 条件化的条目；标注“若 D-x 选 …”的 AC 只在该分支生效）：

1. `CharFile` 增加 `spells: Option<SpellLists>`；旧 YAML 无该字段按 `None` 加载；`store` 保留字段。
2. **版本策略按 D-1 条件化**：若 D-1 选 B → `CURRENT_SCHEMA = 10`、`CharFile.version` 保持 1；若 D-1 选 A → `CURRENT_SCHEMA` 保持 9、`CharFile.version` 升 2 且旧版 `store` 对 version 2 文件失败关闭。两条分支都要有测试。
3. `Creation` 增加结构化列表（或 `spell_lists`），`set spells` 仍可用；`validate` 优先结构化列表，旧自由文本回退；数量与 `classdata::generate` 一致。
4. 职业数据增加：`spells`（基础职业法术表）、`ritual: none|known|prepared|book`（2014 职业级字段：Bard=known、Cleric/Druid=prepared、Wizard=book，Warlock 为 `none` 并按 D-12 口径）、edition 级 `rules.spellcasting.ritual`（2024 = `prepared`，见 §5.3；2024 职业不写职业级 `ritual` 字段）、2024 wizard `ritual_adept: true`、子职 `spells[].grant`（§3.9）、`arcanum: true`（warlock）、`book`/`scribe`、`cantrip_replace` 所需字段；8 个 SRD 施法职业覆盖 3.2 表。grant 类型按 SRD 文本核对（U-3），不得把 Fiend 之类扩展列表写成 `always_prepared`。
5. **迁移按 D-1 条件化**：若选 B → 实现 9→10：dry-run、整档备份、逐 sheet 添加/补全 `spells`、从 `chargen.json`/正文精确 adopt、`legacy` 列表、幂等；**并新增 dirty-sheet 保护**（§3.6）：迁移前取 integrity dirty 集合，dirty sheet 不做 serde 往返重写（跳过并按 legacy 处理，或证明安全的纯增量写入），报告中逐条列出；若选 A → 不迁移 schema，实现 `CharFile.version` 2 的失败关闭与 additive 读取，旧版兼容说明写入 `LetsPlay/docs/character-data.md`。
6. 旧存档迁移（或 A 分支下旧存档直读）后 `talkdnd start`/`char` 可读；迁移失败不半写；回退备份可用。
7. 测试覆盖：旧 sheet、旧 chargen.json、无法映射的名字、重复迁移、**dirty sheet 有/无 `spells` 块两种形态**、2024 新戏法识别、契约施法者 `pact(lvl)` 资源生成、`arcanum-6..9` 按等级生成。
8. `cargo test --manifest-path tools/talkdnd/Cargo.toml` 通过；`validate_kit`/`check-leaks`/`check-letsplay` 不受影响。

**证据**：迁移测试名与输出、`talkdnd migrate --dry-run` 记录、`git diff`、`cargo test` 输出。

**风险/回退**：

- **最高风险是数据丢失**：迁移必须整档备份；dirty sheet 按第 5 条保护；迁移后旧二进制若被使用会拒绝 schema 10（预期）。回退：恢复 `Saves/_backups/...-schema9`，revert 代码。
- 职业法术表/子职 grant 数据错误会阻止合法准备或错误放行；测试用 SRD 样本覆盖，未知来源时拒绝并提示 D-2。
- `chargen.json` 与 sheet 不一致时，以 sheet 为准、chargen 只作 adopt 输入；不覆盖已有列表。

**结构化场景字段**：

- `invariants`：`spells` 块为 `None` 的角色卡行为与 v1.5 完全一致；迁移幂等（重复执行不二次改写）；dirty 文件不被重写；`chargen.json` 保留为旧输入兼容。
- `negative_cases`：未知法术 id、来源校验失败（§3.9）、超过准备数量、`unprepare always_prepared`、契约施法者列表含 `spell.level > L` → 全部拒绝且不写文件；旧二进制读 schema 10 档案 → 在 save-meta 拒绝。
- `migration_cases`：schema 9 档案（B 分支）→ 备份 + adopt + legacy + dirty-sheet 保护；`CharFile.version` 1 → 2（A 分支）→ 旧版失败关闭；旧 `spell-slot-*` 资源与自由文本 `spells` 的兼容路径按 §3.7/§3.10。
- `integration_paths`：`chargen.json` ↔ `sheets` adopt；`progress.rs::rebuild_class_derived` 升级重算；`classdata::generate` 新字段；`LetsPlay/docs/layout.md` 的 schema 描述（B 分支）。
- `unverified_assumptions`：真实存档是否存在手工法术 ref/chargen 残留（U-2/U-6）；子职 grant 语义与抄书数值的 SRD 文本（U-3）；`arcanum-N` 数据落地与逐字差异（U-9）。派发前由 Master 确认 D-1 已决。

#### T3 — 列表 CLI、角色卡 refs、建卡/升级接入

**目标**：给 DM 提供 `spells`/`prepare`/`unprepare`/`learn`/`scribe`/`ritual`/`adopt`/`sync` 命令；把列表同步为角色卡 `actions`/`features` 的法术 refs；建卡与升级时校验数量。

**依赖**：T2。**可并行**：与 T4 代码并行；与 T2 串行。

**允许路径**：

- `tools/talkdnd/src/lib.rs`
- `tools/talkdnd/src/charsheet.rs`
- `tools/talkdnd/src/chargen.rs`
- `tools/talkdnd/src/progress.rs`
- `tools/talkdnd/src/classdata.rs`
- `tools/talkdnd/tests/cli.rs`（或 `tests/spells.rs`）
- `LetsPlay/docs/chargen.md`
- `LetsPlay/docs/character-data.md`
- `docs/PROJECT-CHARTER.md`（新命令是用户可见行为变化，同 PR 记入 Decision Log）

**禁止**：`combat-sim` 源码、规则数据、存档 schema（T2 已做）、Cargo/CI。

**验收标准**：

1. `talkdnd char <名字> spells [--json]` 输出 4.3 的稳定字段/排序（含 `arcanum` 与契约槽 L）；未知角色/无法术职业给出明确错误。
2. `prepare`/`unprepare`/`learn`/`scribe`/`ritual` 按 §3.4/§3.9/§5.3 与 4.3 的规则校验：来源校验（§3.9）、仪式两版语义（§5.3）、幂等行为符合 4.3；失败不写文件。
3. `spells sync` 的受管集合按 §4.2 定义：只增删/刷新目标 id ∈ 列表并集的 refs（含契约施法者 `spell-slot-L` 成本覆盖与 `arcanum-N` 覆盖）；存在于 registry 但不在列表并集的 refs 保留并逐条记日志；`--dry-run` 可用；`combat-sim cast` 能对已准备法术工作，对未准备法术报 `has no ability matching`。
4. 建卡 `chargen sheet` 生成 `spells` 块与 refs；`chargen validate` 用结构化列表；`level-up` 重算数量、契约槽 L 与 arcanum 资源并提示新增选择，不静默删法术。
5. `spells adopt` 只做精确匹配；未匹配进 `legacy`；不删除正文。
6. 测试覆盖：8 职业的 prepare/unprepare、超数量、来源校验失败、不在书、重复执行、未准备 cast 失败、已准备 cast 成功、**非法术/未受管 refs 保留**、契约施法者 ref 成本覆盖、升级 L 3→4 后旧 `spell-slot-3` 资源被重算替换且旧 party-state 条目无害（配合 §3.10）。
7. `cargo test --manifest-path tools/talkdnd/Cargo.toml` 通过；`check-letsplay` 通过。

**证据**：CLI transcript、测试名、`git diff`、两版 `content check`（如果用到规则数据）。

**风险/回退**：

- `spells sync` 可能误删/误改玩家手写 refs；§4.2 的受管集合 + 日志 + `--dry-run` 是硬要求，不是建议。回退：`git`/存档备份。
- `prepare` 与 `cast` 跨进程：DM 忘记 sync 时 `cast` 失败；错误信息要指向 `spells sync`。回退：revert CLI，不影响 T2 数据。
- 命令太多；按 4.1 固定命名，不新增 `talkdnd cast`。

**结构化场景字段**：

- `invariants`：sync 不动列表并集之外的 refs；`talkdnd` 不结算效果（§4.5 清单）；写操作原子（校验失败不写文件）；仪式不扣资源。
- `negative_cases`：未准备法术 cast → `has no ability matching`；契约施法者带 `--slot` → 拒绝；`unprepare always_prepared` → 拒绝；重复 prepare/unprepare → 幂等 no-op；非法术 ref 被误删 → 测试失败。
- `migration_cases`：无 `spells` 块的旧角色卡 → 命令提示先 `spells adopt`，不改数据；旧手工法术 ref → 保留并记日志。
- `integration_paths`：`charsheet` refs ↔ `combat-sim find_owned_ability`；`party-state` 资源自愈路径（§3.10）；`chargen`/`progress` 数量与 refs 生成。
- `unverified_assumptions`：真实存档中手工 ref 的存在形态（U-2，用于校准“未受管 ref”日志文案）；`talkdnd` 非战斗命令加载 `ContentRegistry` 的可行性（U-7，若不可用则来源校验只用 `classes-*.yaml` 列表，注册表检查降级为 warning）。

#### T4 — `combat-sim` 施法结算：槽位/升环/成分/契约与奥术

**目标**：扩展 `cast`/`use_ability`，让 `--slot` 真正扣对应槽位并按 `spell.upcast` 替换主骰；对昂贵/消耗材料做声明校验；契约施法者与 Mystic Arcanum 按覆盖成本结算；分钟/小时法术与仪式不在战斗内结算；保持唯一执行路径。

**依赖**：T1。**可并行**：与 T2/T3 代码并行（不同 crate）。

**允许路径**：

- `tools/combat-sim/src/engine.rs`
- `tools/combat-sim/src/cli.rs`
- `tools/combat-sim/tests/combat_spells.rs`（新建）
- `tools/combat-sim/tests/engine.rs`
- `tools/combat-sim/tests/cli.rs`
- `docs/PROJECT-CHARTER.md`（`--slot` 扣费与材料拒绝是行为变化，同 PR 记入 Decision Log）

**禁止**：`content/schema.rs`（T1 已完成；如缺字段先回 T1）、规则数据、`talkdnd`、Cargo/CI。

**验收标准**（含按 D 条件化的条目；标注“若 D-x 选 …”的 AC 只在该分支生效）：

1. `cast --slot N`：校验 N ≥ 基础环；扣 `spell-slot-N`（`--slot` 显式覆盖 `Ability.cost`/`AbilityRef.cost` 的资源名）；`slot_level` 上下文为 N；不改变无 `--slot` 的旧行为。
2. `spell.upcast.dice_by_level`：N 在表中时替换主伤害/治疗骰；N 不在表中且 N > 基础环时失败关闭；没有 `upcast` 时允许但记录未建模。
3. `spell.cantrip_scaling.dice_by_character_level`：按角色等级选表；无表用基础骰。
4. **契约施法者**：ref 成本为 `spell-slot-L` 时按其扣费；`--slot` 拒绝；`slot_level` 上下文 = L、骰表按 L 选。**Mystic Arcanum**：ref 成本为 `arcanum-N` 时消耗该资源、不扣法术位、`--slot` 拒绝、`slot_level` 上下文 = N。
5. **材料按 D-3/D-4 条件化**：若 D-3 选 A（声明）且 D-4 选 A（硬失败）：`spell.components.material` 有 `cost_gp` 或 `consumed` 时，缺少非空 `--material` → 失败；`--ignore-components` → 成功但日志 `COMPONENTS IGNORED`。若 D-4 选 B（全 warning）：降级为日志提示，不失败。AC 与选定分支一致，不得两条都写死。
6. `spell.casting_time.unit` 为 minute/hour 时 `combat-sim cast` 拒绝，错误信息说明“战斗轮内无法完成施法”并指向手动/仪式流程（§5.9；若 D-11 选 B/C，长施法/同回合强制另立任务，不并入本 AC）；action/bonus/reaction 不变。
7. 专注/打断行为不变；新参数不影响 `begin_concentration`、`concentration_damage_check`、Ready 交互。
8. 旧 `cast`/`use`（无新参数）对无 `spell` 元数据的法术完全不变。
9. 测试覆盖：升环扣费/骰子、契约槽（含 `spell.level < L` 按 L 扣费与上下文）、arcanum、cantrip scaling、材料缺失/覆盖、分钟法术拒绝、旧行为回归。
10. `cargo test --manifest-path tools/combat-sim/Cargo.toml` 通过。

**证据**：测试名、CLI transcript、两版 `content check`、`git diff`。

**风险/回退**：

- 升环替换主效果可能改变既有战斗结果；只对带 `spell.upcast` 的数据生效，旧数据行为不变。回退：revert 代码；数据可单独回退。
- `--slot` 扣费改变旧行为（旧 `--slot` 只改上下文）；这是修复，但要在 changelog/文档中说明。回退：保留旧参数语义需要 feature flag，不建议。
- 材料校验可能挡住旧桌子的“口头材料”；`--ignore-components` 是逃生门。回退：数据去掉 `cost_gp`/`consumed` 或 revert。
- 分钟/小时法术拒绝可能影响现有 `cast`；目前 `srd.rs` 把它们映射为 action，旧行为会误放行。拒绝是失败关闭，需在文档说明；同回合/长施法的引擎强制不在 T4（D-11）。

**结构化场景字段**：

- `invariants`：无 `spell` 元数据的条目行为逐字节不变；专注/Ready 语义不变；效果解析仍只有 `use_resolved_ability` 一条路径；ref 成本覆盖逻辑复用现有 `resolve_ability`。
- `negative_cases`：`--slot N`（N < 基础环）→ 拒绝；契约施法者 `--slot` → 拒绝；arcanum `--slot` → 拒绝；缺 `--material`（按 D-4 分支）→ 失败或 warning；分钟/小时施法 → 拒绝；无槽可扣 → 失败且不保存 state。
- `migration_cases`：N/A——T4 不迁移数据；旧数据（无 `spell`/`upcast`）走旧路径即兼容行为（在 PR 证据中说明）。
- `integration_paths`：`spells sync` 写入的 ref 成本覆盖（T3 产物）在战斗中生效；`party-state.yaml` 资源回填/记录；`{slot_level}` 上下文与 `Predicate::SlotLevelMin`。
- `unverified_assumptions`：`upcast` 表完整率取决于 T1 导入与 T5 数据（缺表时按失败关闭，不猜）；契约槽/arcanum 资源 id 命名与 T2 的 `classdata` 生成一致（T4 交付前与 T2 合并结果对齐）。

#### T5 — 常见法术数据、DM/玩家文档、章程

**目标**：把常见类别的法术数据补到可执行/明确 manual；写玩家/DM 的施法文档；更新章程与 v1.6 发布说明所需决策；不新增引擎逻辑。

**依赖**：T1、T3、T4。**可并行**：数据编写可在 T4 前开始（按 T1 schema），但合并最后。

**允许路径**：

- `LetsPlay/Rules/combat/2014/spells.yaml`
- `LetsPlay/Rules/combat/2024/spells.yaml`
- `LetsPlay/docs/spellcasting.md`（新建）
- `LetsPlay/AGENTS.md`
- `tools/combat-sim/docs/COMBAT-SPELLS.md`（T1 创建后补完）
- `tools/combat-sim/tests/real_content.rs`
- `tools/combat-sim/tests/spell_data.rs`（新建）
- `docs/PROJECT-CHARTER.md`

**禁止**：引擎/CLI 源码、`talkdnd` 源码、存档 schema、Cargo/CI、书籍正文。

**验收标准**：

1. 17/18 个手写法术（2014 为 17、2024 为 18）都有 `spell` 元数据：level/school/casting_time/components/ritual/classes/range_text/duration_text；需要升环的填 `upcast.dice_by_level`；戏法填 `cantrip_scaling`。
2. 覆盖矩阵中的类别至少各有一个结构化样本：attack、save half、auto damage、heal、condition、forced move；其余明确 `note` + `manual`。
3. 2014/2024 差异用数据表达（Cure Wounds 骰、Sleep 机制、职业模式）；没有引擎 edition 分支。
4. `content check` 两版 0 error；`real_content`/`spell_data` 测试通过；`check-leaks`、`check-letsplay` 通过。
5. `LetsPlay/docs/spellcasting.md` 写清 DM 流程、命令、错误、限制（含 D-12 下魔祈授予仪式的 DM 手动裁定说明）；`LetsPlay/AGENTS.md` 增加一行指引（仍 ≤150 行）。
6. `docs/PROJECT-CHARTER.md` 的 Decision Log 与受影响章节记录 v1.6 的施法决定（schema、职业范围、材料、升环、仪式、旧数据兼容），并注明对应实现任务；不声称未实现部分已交付。
7. 不把未实现能力写成已交付；不写书籍正文/存档/秘密。

**证据**：`git diff`、两版 `content check`、测试输出、`check-leaks`/`check-letsplay`、章程 diff。

**风险/回退**：

- 数据错误会直接改变战斗结果；每个法术用 SRD 文本核对，测试用固定 seed 断言。回退：revert 数据文件；schema 不变。
- 18 个法术的 `classes` 可能不完整；`content check` warning，准备命令按 D-2 处理。
- 文档与数据不一致；T5 必须同时改文档与数据，PR 里逐条对应。

**结构化场景字段**：

- `invariants`：只改数据/文档/章程，不改引擎与 CLI；2014/2024 差异全部由数据表达，引擎无 edition 分支；文档不把未实现能力写成已交付。
- `negative_cases`：`content check` 两版必须 0 error——数据错误（level/slot_level、成本、材料缺 text）会在此被拦截；把 grant 类型写错（如 Fiend 写成 always_prepared）→ 来源校验测试失败。
- `migration_cases`：N/A——T5 不迁移存档；手写 `spells.yaml` 新增 `spell` 字段对旧二进制是失败关闭（与 T1 同一口径），发布说明写明 pack 与二进制同版本。
- `integration_paths`：`spells.yaml` ↔ `content check`/引擎加载；`LetsPlay/docs/spellcasting.md` ↔ 命令实际行为；`docs/PROJECT-CHARTER.md` Decision Log ↔ D-1..D-12 的最终决定。
- `unverified_assumptions`：SRD 文本核对结果（U-3/U-8/U-9）在数据写入时逐条落地；若 FULL 包含职业法术表（U-5），与手写表的优先级按 §2.5 覆盖顺序说明。

### 6.3 顺序与并行

推荐顺序：

```text
T1 ──┬─> T2 ──> T3 ──┐
     └─> T4 ──────────┴─> T5
```

- **T1 必须先做**：T2/T4 都依赖 `SpellMeta` 字段与校验语义。
- **T2 与 T4 的代码可并行**：T2 在 `talkdnd`，T4 在 `combat-sim`；文件不重叠。
- **T3 依赖 T2**：同 crate、同文件（`lib.rs`/`charsheet.rs`），不能并行。
- **T5 最后**：依赖 T1/T3/T4 的行为与数据；数据编写可提前，但 `content check` 需要 T1/T4。
- **合并串行**：T2/T3/T4/T5 若都更新 `docs/PROJECT-CHARTER.md`，同一路径锁冲突，不能并行合并。可以并行“实现 + 测试”，但合并顺序必须串行。D-10 已决定 A（2026-10-28，见 §7）：每个行为 PR 各自更新章程、串行合并，不集中到 T5。这不改变代码并行的事实，只是合并队列。

### 6.4 合并门与证据

每个任务按 `kit/orchestration.md` G1–G6 审查：

- **G1**：任务内 AC 逐条有证据；设计文档不是实现证据。
- **G2**：只改允许路径；T2/T3 的 `LetsPlay/docs` 改动必须与行为对应；T2/T3/T4/T5 的章程更新与行为变更同 PR（LIVING CHARTER）。
- **G3**：基于最新 `main`；T2 的 schema 迁移与 T3 的 CLI 不能跨任务“先合并后补”。
- **G4**：`cargo test` 对应 crate；T5 还要两版 `content check`。
- **G5**：测试/命令/退出码绑定当前 head SHA；迁移测试要证明备份、幂等与 dirty-sheet 保护。
- **G6（READY 门控统一口径）**：任务进入 `READY` 前，该任务 AC 引用的**所有** D 项必须已由所有者决定并写入章程 Decision Log；条件化 AC（“若 D-x 选 …”）按已选分支取值，不得保留未决分支。**D-1..D-12 已于 2026-10-28 全部决定并写入章程（见 §7）**；各任务门控集合：
  - T1：无 D 门控（设计已闭合）。
  - T2：D-1（schema/版本策略）、D-2（职业表与子职来源范围）、D-7（仪式资格）、D-9（adopt 策略）、D-12（魔祈仪式非目标）。
  - T3：D-2、D-7、D-8（准备时机）、D-12。
  - T4：D-3（材料深度）、D-4（硬失败 vs warning）、D-6（升环范围）、D-11（同回合/长施法范围）。
  - T5：D-2、D-3、D-6、D-7、D-11、D-12（数据与文档按最终决定写）。
  - 风险项：schema 迁移（数据丢失）、材料/成分行为变化、旧数据兼容、`--slot` 行为修复——按 G6 深度要求写最坏后果与额外复核。

## 7. 所有者决定（D-1..D-12，已决定 2026-10-28）

以下条目已由项目所有者于 **2026-10-28** 逐项决定，并原样记录到 [docs/PROJECT-CHARTER.md](PROJECT-CHARTER.md) 的 Decision Log（条目「2026-10-28 — v1.6 施法核心的所有者决定 D-1..D-12（TASK-0121）」，下称“章程 D-n”）。下表保留原问题、选项与影响作为设计依据；**「决定」列为最终结果**（决定日期 2026-10-28），行内的「推荐」列只是决定前的设计建议。这些决定描述 v1.6 目标行为，**均未实现**：实现随 T1–T5 与另立任务交付（“另立任务”尚未登记，不构成本文排期）。

| ID | 问题 | 选项 | 推荐 | 决定（2026-10-28） | 影响 |
|----|------|------|------|------|------|
| D-1 | `save-meta` 保持 9 还是升 10？ | A：9 + additive + `CharFile.version` 2；B：10 + 迁移 | **B**（10 + 整档备份迁移） | 已决定：B（章程 D-1） | T2；旧二进制兼容；发布说明 |
| D-2 | 法术来源范围：基础职业表之外，v1.6 收录哪些授予来源？ | A：8 个基础职业表 + 子职授予（§3.9 的 always_prepared/class_list，2014 数据可由子职 pack 辅助生成）+ Magical Secrets；B：只做基础职业表，子职/特性授予另立任务；C：再加完整书职业表 | **A**（§3.9 的 grant 语义；Fiend 等 class_list 不压成 always_prepared；完整书 v1.6 不承诺） | 已决定：A（章程 D-2） | T2/T3/T5；准备校验的覆盖面 |
| D-3 | 材料跟踪深度：只声明、库存自动检查、还是手部/器材模型？ | A：声明 + DM 裁定；B：读 `sheets` 物品栏自动检查；C：完整手部/器材 | **A**（v1.6 只声明；B/C 另开任务） | 已决定：A（章程 D-3） | T4/T5；误判与桌规 |
| D-4 | 成分不满足时硬失败还是 warning？谁可越权？ | A：昂贵/消耗硬失败，V/S warning；B：全部 warning；C：全部硬失败 | **A**；`--ignore-components` 仅 DM 且写日志 | 已决定：A（章程 D-4） | T4 |
| D-5 | 战斗外施法：手动 `talkdnd char`，还是给 `combat-sim` 临时 state？ | A：手动（v1.6）；B：临时 state 走 `use_ability`；C：`talkdnd` 内结算 | **A**；B 另开任务；**绝不 C** | 已决定：A（章程 D-5） | T3/T5 |
| D-6 | 升环范围：只扣槽/上下文，还是逐级骰表？戏法成长是否同版？ | A：槽位 + `upcast` 骰表 + 戏法表；B：只扣槽；C：全部 manual | **A**（主伤害/治疗；其他 manual） | 已决定：A（章程 D-6） | T4/T5 |
| D-7 | 仪式：两版资格语义（§5.3 的 edition 级 `rules.spellcasting.ritual`——2024 = `prepared`、2014 = `per-class` 查 `classes.<id>.ritual`——+ 2024 wizard `ritual_adept`）与战斗外边界是否确认？ | A：按 §5.3 建模，战斗外，`talkdnd` 只校验/记录，`combat-sim` 不结算；B：简化成单一布尔（无法表达两版差异，不推荐）；C：战斗内也允许仪式 | **A** | 已决定：A（章程 D-7） | T2/T3/T5 |
| D-8 | 准备/替换是否强制“刚长休”？ | A：工具提示 + 日志，不强制；B：强制最近长休；C：完全不管 | **A**（v1.6 不强制；靠日志与桌规） | 已决定：A（章程 D-8） | T2/T3 |
| D-9 | 旧自由文本 adopt：自动精确匹配，还是全手动？ | A：精确 id/slug/name + `legacy`；B：模糊匹配；C：全手动 | **A**；不做模糊匹配 | 已决定：A（章程 D-9） | T2 |
| D-10 | 章程更新：每个行为 PR 各自更新，还是集中到 T5？并行合并如何排队？ | A：各自更新、串行合并；B：所有者授权集中 T5 | **A**（符合 LIVING CHARTER）；若要并行合并选 B 并明确授权 | 已决定：A（章程 D-10） | 所有任务；路径锁/合并队列 |
| D-11 | 同回合限制与长施法的支持范围（§5.9）？ | A（推荐，v1.6）：引擎不强制；分钟/小时施法在战斗内失败关闭拒绝；同回合限制与跨回合长施法由 DM 手动（T5 写 DM 指引）；B：v1.6 引擎强制同回合限制（2014 附赠动作规则 + 2024 每回合一个法术位法术），长施法仍手动；C：同回合限制 + 长施法状态机（逐回合动作 + 专注、中断失败不扣槽）都强制 | **A**；选 B/C 时另立任务并更新章程 | 已决定：A（章程 D-11） | T4 AC 条件化；T5 DM 文档；规则支持范围 |
| D-12 | 特性/魔祈授予的仪式施法是否进入 v1.6 数据模型（§5.3）？2014 Warlock 可经魔祈获得仪式资格（Book of Ancient Secrets / Pact of the Chain，pack 原文已核实） | A（推荐，v1.6）：非目标——不建模魔祈选择，Warlock 数据 `ritual: none`，此类角色由 DM 手动裁定并记日志，另立任务引入角色级 `ritual_grants`（来源限定为 invocation 文本）；B：v1.6 增加 `ritual_grants` 模型与魔祈选择数据 | **A** | 已决定：A（章程 D-12） | T2/T3 的 ritual 拒绝路径；T5 DM 文档；规则支持范围 |

## 8. 待探测 / 未验证假设

| ID | 假设/未知 | 为什么重要 | 怎么验证 | 影响 |
|----|-----------|------------|----------|------|
| U-1 | 上游 `5e-SRD-Spells.json` 是否含 `classes` 数组 | 决定职业表能否从 SRD 导入，而不是手写 | 用 `5e-database` 源 JSON 检查 `spells[].classes`；当前 `srd.rs::spell` 不读取 | T1/T2 数据来源 |
| U-2 | 旧角色卡是否已有法术 refs，或 `chargen` 是否在别处写 refs | 决定“当前 cast 是否真的对新建 PC 可用” | 用真实存档 `sheets/*.yaml` 检查 `actions`/`features`；代码路径见 1.3 | 现状结论、T3 sync 策略 |
| U-3 | 抄书时间/金币（两版）；戏法替换时机；子职 grant 语义（Fiend=class_list 等的 SRD 原文） | 数据不能猜。已核实（uv 脚本只读扫描）：2024 仪式资格为 edition 级规则——`rule-2024-rules-glossary-ritual` 原文：“If you have a spell prepared that has the Ritual tag, you can cast that spell as a Ritual…”，不要求职业特性，2014 职业级模型不受影响；2014 Bard/Cleric/Druid/Wizard 的 class 特性含 Ritual Casting（desc 分别对应 known/prepared/prepared/book，wizard 不要求已准备），2014 魔祈 rule_sections（book-of-ancient-secrets、pact-of-the-chain 等）含仪式文本；2024 `wizard-ritual-adept` 有 Ritual Adept 原文（edition 规则的例外） | 其余逐条核对后写入 `classes-*.yaml`/`rules.spellcasting`；PDF 只用于 pack 未覆盖的逐字差异 | T2/T5 |
| U-4 | `content check` 对新增 `spell` 字段的 warning/error 容忍度 | 旧内容是否会被误报 | T1 后用两版 `content check` 与旧 pack 跑 | T1/T5 |
| U-5 | FULL 包是否包含职业法术表/法术 `classes` | 决定 FULL 存档能否严格校验准备 | 用本机 full pack 的 `classes`/`abilities` 检查；仓库没有 full pack | D-2/T2 |
| U-6 | `chargen.json` 在确认后是否保留、是否与 sheet 一致 | 决定 migrate 能否用它 adopt | 用真实存档检查；迁移测试用合成 fixture | T2 |
| U-7 | `talkdnd` 能否在非战斗命令中加载 `ContentRegistry`（只读、无 state） | 决定职业表/法术元数据是否复用引擎内容而不是复制 | 用 `ContentSources { libraries: [Rules/combat/<edition>] }.load()` 的库调用验证；不联网 | T2/T3 |
| U-8 | 2014 附赠动作同回合限制、2024 每回合一个法术位法术、长施法（中断不扣槽）的逐字文本 | D-11 选 B/C 或 T5 写 DM 指引时需要逐字依据；已核实 2024 prose pack 含 Ritual glossary 条目（`rule-2024-rules-glossary-ritual`），但不含上述限制对应的条目（“每回合一个法术位法术”“同回合限制”“长施法中断不扣槽”在 prose pack 中均无）；2024 Magical Secrets 的来源范围已由 `bard-magical-secrets` 原文核实，不再列入 | 用玩家自备 SRD PDF 核对；结论写入 `rules.spellcasting`/`LetsPlay/docs/spellcasting.md` | D-11/T5 |
| U-9 | Mystic Arcanum 的 `arcanum-N` 数据落地与逐字差异 | 解锁等级已由 pack 原文核实（不再待核对）：2014 有 `mystic-arcanum-6th-level` 等四条；2024 `warlock-mystic-arcanum` 原文给出 11 级 6 环、13 级 7 环、15 级 8 环、17 级 9 环，长休恢复、升级可替换同环法术 | 数据写入时以 pack 原文为准；pack 未覆盖的措辞对照 SRD PDF | T2（warlock 数据） |

## 9. 高级法术第一场景：Counterspell 两版结算契约（冻结，设计）

> 状态：**书面契约已冻结（2026-12-04，任务 #336 / TASK-0171），引擎未实现。** 本节只定义目标行为、数据形状、合成场景与实现分包；不修改代码、规则数据、存档 schema 或 CI。当前运行时仍是 §3.1 的 `spell_catalog` + manual：两版 `cast counterspell` 走既有人工确认，反制结果由 DM 裁定。
> 基线：`main` @ `ee9e67d4bccd735d03462bdd177507d448f55da7`。本文所有代码行号以该 SHA 为准。
> 计划挂靠：#183、[PLAN.md](PLAN.md)；上一场景数据：#335（两版 `spell_catalog` 样本）。本契约只覆盖 Counterspell；Dispel Magic 的持续效果来源、召唤与变形等仍按 §5.6 另立任务。
> 与既有决定的关系：D-1..D-12 与 `spell_catalog` 的只读边界（§3.1）不变。**D-11 中「同回合限制引擎不强制」这一部分已被后续实现覆盖**：章程 2026-11-25 条目与 `engine/abilities.rs::check_spell_turn`（`:19`）一致——2014 检查两种顺序，2024 限制当前生物回合内消耗的法术位（含以反应施放）；长施法已由 #439 / #445 实现为跨探索与战斗的持久进度（`long_cast.rs`），战斗内直接 `cast` 分钟/小时法术仍然失败关闭（`engine/abilities.rs:172`）。本节按**真实代码**取证，不改写 §5.9 的历史记录，只在此标注口径差异。

### 9.1 逐版规则矩阵（AC-1）

两版只在「触发时机」上字面相同，其余全部不同；差异**只允许由数据表达**，引擎不写 edition 分支（§2.5、D-6 的既有原则）。

| # | 维度 | 2014（SRD 5.1） | 2024（SRD 5.2.1） | 引擎落点 | 来源 |
|---|------|-----------------|-------------------|----------|------|
| 1 | 触发时机 | 1 reaction；看到一个生物**正在施法**时 | 1 reaction；看到一个生物正在施放**带言语、姿势或材料成分**的法术时 | 新事件 `TriggerWhen::OnSpellCast`，在 `use_resolved_ability` 的扣费之后、效果之前 | SRD 5.1 p.131；SRD 5.2.1 p.120；`LetsPlay/Rules/combat/2014/srd/srd-spells.yaml:1946`（manual）；`…/2024/srd/srd-5.2.1-spells.pack.json:5736`（manual） |
| 2 | 可见与距离 | 反制者能看到施法者；距离 60 尺 | 同左（60 尺） | `can_see`（`engine/senses.rs:174`）+ `attacker_within`（`content/schema.rs:2131`）+ 能力 `range: 60` | 同上；两版数据 `range: 60` |
| 3 | 成分资格 | **不要求**被反制法术有成分（只要「看到在施法」） | **要求**被反制法术至少有一个 V/S/M 成分 | 新谓词 `source_has_any_component`，只写进 2024 数据 | SRD 5.2.1 p.120；2014 文本无成分条件 |
| 4 | 自动成功上限 | 法术环级 ≤ 3，或 ≤ 反制所用槽位环级（升环条款）→ 无需判定 | **无**自动成功区间 | `interrupt_spell.auto_max_level` + `scale_with_slot` | SRD 5.1 p.131 升环条款；2024 无升环条款（`spell_catalog` 亦未写 `upcast`，见 `COMBAT-SPELLS.md` §3.1） |
| 5 | 高于上限的判定 | 施法属性**检定**，DC = 10 + 被反制法术环级（**无**熟练加值） | 施法者作**体质豁免**，DC = 反制者的法术豁免 DC | `interrupt_spell.check`（`dc_base: 10` + `plus_source_level`）或 `interrupt_spell.save`（`{spell_dc}`） | SRD 5.1 p.131；SRD 5.2.1 p.120 |
| 6 | 升环 | 4 环槽反制 4 环法术 → 自动成功；槽位越高覆盖越广 | 不适用（无升环条款；高环施放不改变判定） | `scale_with_slot: true/false`；`cast --slot N` 已由 T4 处理扣槽与 `{slot_level}` | SRD 5.1 p.131；`COMBAT-SPELLS.md` §7 |
| 7 | 反制者花费 | 1 反应 + 1 个 ≥ 3 环法术位；`--slot` 可升环 | 同左 | `Trigger.cost`/`Ability.cost` + `spend_cost` + `spend_reaction`（`engine/attack.rs:1281`） | 两版数据 `cost: spell-slot-3` |
| 8 | 目标法术的花费 | 法术已发动：**动作与法术位都消耗**，只是效果失效（失败关闭，不退费） | 法术消散：**动作/附赠/反应作废，法术位不消耗** | `cancel.refund_slot` / `cancel.waste_action` / `cancel.clear_turn_marker` | SRD 5.1 p.131（「spell fails and has no effect」，**口径待 U-2 核对**）；SRD 5.2.1 p.120（明文「slot isn't expended」） |
| 9 | 同回合规则 | 附赠动作法术之后，本回合不能再施法（1 动作戏法除外）——反制作为反应，在自己回合内同样受限 | 每回合至多消耗一个法术位——反制消耗槽，故自己回合内受限 | 复用 `check_spell_turn`（`engine/abilities.rs:19`）/ `check_slot_spell_turn`（`:74`），不新增记账 | 章程 Decision Log 2026-11-25 条目；`engine/abilities.rs` |
| 10 | 非法目标 | 不是法术、看不见、超距、失能、无反应、无 ≥ 3 环槽 → 不提供窗口，无任何消耗 | 同上，另加「被反制法术无任何成分」 | 触发门槛前置校验；失败一律无副作用 | 两版文本；错误语义见 §9.5 |
| 11 | 与 Ready 的交互 | Ready 释放的施法同样是「正在施法」，可被反制；预付的槽**不退** | 可被反制；按第 8 行，预付的槽**退**（与既有 Ready「一律不退」规则冲突，见 DEC-C） | Ready 走 `use_resolved_ability`（`engine/ready.rs`），与普通施法同钩子 | 章程 `## Success criteria` 的 Ready 条目（`:204`/`:247`）；SRD 5.2.1 p.120 |
| 12 | 与长施法的交互 | 长施法在交接回合的施法动作上产生同一事件；反制成功 → 进度作废、不产出效果、槽不退 | 同上；槽按第 8 行退 | 交接路径 `long_cast.rs`（`CastRecipe`）；探索期无遭遇，只能 DM 手动 | #439 / #445 实测；DEC-B |
| 13 | 反制链 | 允许；无反制次数上限 | 允许（Counterspell 自身只有姿势成分，满足第 3 行） | LIFO 逐个窗口，见 §9.4 | 两版文本；§9.4 排序规则 |
| 14 | 可判定输出 | 成功/失败、双方槽位变化、反应消耗、目标法术是否产出效果 | 同上 + 槽退还记录 | 稳定日志行，见 §9.3 末 | 本契约新增，CS-1 固定 |

**矩阵自检**：第 1–6 行是「能不能反制、怎么判」；第 7–9 行是「双方各付什么」；第 10–13 行是「边界与组合」。每行都同时给规则来源与代码落点，实现任务（§9.6）按行拆验收。

### 9.2 触发点：`on_spell_cast` 放在哪里

现有触发管线是**防御型**的：`try_defensive_reaction`（`engine/triggers.rs:92`）只在「自己被命中」或「自己被法术指向」时替**受击者**询问，事件主体与持有者是同一个生物。Counterspell 不同：持有者是**旁观者**，事件主体是**别人正在进行的施法**。因此需要新事件，而不是复用 `on_targeted_spell`。

钩子位置固定在 `use_resolved_ability`（`engine/abilities.rs:417`）内，具体在**扣费之后、`record_spell_turn` / `begin_concentration` / `apply_effects` 之前**（`:585`–`:591`）。理由三条，逐条可验：

1. 两版都要求「施法已经发生」：2014 法术位已扣、动作已花；2024 明文「action … is wasted, slot isn't expended」。放在扣费前就要额外伪造「已花动作」，放在效果后则无法撤回已结算的伤害与专注。
2. 专注与效果尚未开始：被反制成功的法术不得 `begin_concentration`（`engine/abilities.rs:592`），也不得进入 `apply_effects`（`:667`/`:693`）。
3. 骰子尚未投：此时只有施法前的确定性校验，反制判定（2014 检定 / 2024 豁免）是本次结算的第一个随机量，重放语义最干净。

钩子的触发条件（全部满足才提供窗口）：施法者带 `spell` 块并通过 `plan_spell_cast`（`engine/abilities.rs:159`）；观察者 `can_see` 施法者；距离 ≤ 60；观察者有可用反应（`has_reaction`，`state.rs:681`，回合开始清零 `engine/turns.rs:194`）；观察者能付出触发成本；2024 另需被反制法术至少一个成分。

多个候选反制者时，窗口顺序固定为**（距离升序，先攻降序，索引升序）**，避免 HashMap 迭代顺序导致「谁先被问」不稳定；同一观察者的多个触发按数据顺序。

### 9.3 数据形状：三个新增，零 edition 分支

新增三样东西，其余全部复用既有结构（`Ability`、`Trigger`、`Predicate`、`Effect`、`SaveEffect` 的骰子与 DC 表达式、`spend_cost`、`spend_reaction`、反应窗口）：

1. `TriggerWhen::OnSpellCast`（serde `on_spell_cast`）：新事件值，`content/schema.rs:2093` 的枚举加一项。
2. `Predicate::SourceHasAnyComponent`（`source_has_any_component: true`）：只给 2024 数据用，`content/schema.rs:2121` 的枚举加一项。
3. `Effect::InterruptSpell(InterruptSpellEffect)`：`content/schema.rs:1796` 的枚举加一项，字段如下。

```yaml
# 2014：3 环及以下自动成功；升环按槽位提高上限；高于上限作施法属性检定，DC = 10 + 法术环级
triggers:
  - on: on_spell_cast
    reaction: true
    when: { attacker_within: 60 }
    effects:
      - interrupt_spell:
          auto_max_level: 3
          scale_with_slot: true
          check: { ability: spellcasting, dc_base: 10, plus_source_level: true }
          cancel: { refund_slot: false, waste_action: true }

# 2024：无自动成功区间；施法者作体质豁免，DC = 反制者的法术豁免 DC；槽不消耗
triggers:
  - on: on_spell_cast
    reaction: true
    when: { all: [ { attacker_within: 60 }, { source_has_any_component: true } ] }
    effects:
      - interrupt_spell:
          auto_max_level: null
          scale_with_slot: false
          save: { ability: constitution, dc: "{spell_dc}" }
          cancel: { refund_slot: true, waste_action: true, clear_turn_marker: true }
```

约定：

- **效果作用对象是「触发中的那次施法」，不是目标生物。** `EffectContext` 的 `target` 不参与判定（Counterspell 的 `target: self` 保持不变，`cast` 入口不加目标参数）；事件带过来的施法者与法术 id 才是作用对象。这与 `Save` 效果的「以 `target` 为投骰者」不同，实现时必须在 `InterruptSpell` 里把投骰者显式指向**被反制的施法者**。
- `check` 与 `save` 互斥，二者都缺省表示「总是自动成功」（数据里不出现，留给未来的低环反制类法术）。
- `auto_max_level` 与 `scale_with_slot` 一起决定自动成功上限：`auto_max_level = 3` 且 `scale_with_slot = true` 时上限 = `max(3, 本次反制所用槽位环级)`；2024 两者分别 `null` / `false`，任何环级都要豁免。
- `cancel.refund_slot`：退回被反制法术消耗的槽（资源 `current` 加回 1，且不影响其它资源）；`cancel.clear_turn_marker`：2024 退款时必须同时撤掉该施法者本回合的「已消耗槽」记录（`record_spell_turn`，`engine/abilities.rs:587`），否则退款后仍然不能再施法（DEC-F）。
- 被反制法术没有槽（戏法）时，`refund_slot` 是无操作：不写 `SLOT REFUNDED`，也不报错；2024 对戏法的效果只有「动作作废」。
- `cancel.waste_action`：两版都为 `true`——动作/附赠/反应一律不退；引擎侧等价于「不撤销 `spend_action`」，字段保留是为了让数据自解释。
- **不新增表达式变量**：2014 的 DC 用结构化字段 `dc_base` + `plus_source_level` 表达，不引入 `{source_spell_level}`；2024 用既有的 `{spell_dc}`（`score_context`）。

`content check`（`content/check.rs`）新增规则，全部为 error（这些组合都会导致静默错结算）：

| 检查 | 理由 |
|------|------|
| `interrupt_spell` 只允许出现在 `on: on_spell_cast` 且 `reaction: true` 的 trigger 里 | 否则永远不触发，数据静默失效 |
| 带 `interrupt_spell` 的能力必须有 `spell` 块、`casting_time.unit: reaction`、`level ≥ 3` | Counterspell 的目录事实；缺失时 `plan_spell_cast` 走不到该路径 |
| `check` 与 `save` 同时出现 | 二选一；两版差异必须由数据表达，不能叠加 |
| `check.ability` 不是施法属性，或 `check.dc_base` 缺失时 `plus_source_level` 为真 | 判定无法计算 |
| `save.dc` 引用不到 `{spell_dc}` 且不是常量 | 2024 的 DC 来源必须是反制者 |
| `cancel.refund_slot: true` 但 `cancel.clear_turn_marker: false` | 半退款：资源回滚了但同回合记录仍在（DEC-F 的失败模式） |
| 2014 数据出现 `source_has_any_component` | 与 2014 文本冲突（第 3 行）；跨版误用必须报错而不是静默生效 |

稳定日志行（CS-1 固定，测试逐字断言）：`COUNTERSPELL: <反制者> counters <法术>`、`COUNTERSPELL CHECK: <反制者> d20 <n> + <mod> = <total> vs DC <dc> <success|failure>`、`COUNTERSPELL SAVE: <施法者> CON <n> + <mod> = <total> vs DC <dc> <success|failure>`、`COUNTERSPELL FAILED: <法术> resolves`、`SLOT REFUNDED: <资源>`。日志不含未识别生物的名字（沿用 `ReactionWindow.context` 的既有约束，`reactions.rs:34`）。

### 9.4 玩家窗口、重放与断线续档（AC-2）

**触发不等于自动。** PC 一律走待确认：`confirm_player_reaction`（`engine/movement.rs:824`）只对 `is_pc()` 询问，非 PC 直接返回 `true`。`status` 暴露窗口 id、角色与反应名，回答走 `reaction <id> take|pass`（`cli.rs:437`）。NPC 是否自动反制是 DEC-A，不在本契约里拍板。

**一次一个窗口。** `ReactionReplay::ask`（`reactions.rs:100`）在已有 `waiting` 时返回 `false`（投机分支不提交），因此一次运行不会连续弹两个窗口；第二个窗口在下一次回放（同一命令 + 已记录答案）里出现。这条机制同时给出反制链的解法，不需要新状态机：

- **链式 LIFO**：A 施法 → B 反制 → C 反制 B。C 的窗口先结算：C 成功则 B 的 Counterspell 无效（B 的反应与槽已花，A 的法术照常）；C 失败则 B 的反制照常判定。每个窗口独立 id，逐次回答，每次回答后重放整条命令。
- **`pass` 是零成本**：不花反应、不花槽、不改任何状态，被反制的法术照常结算；`take` 才 `spend_cost` + `spend_reaction`（`engine/attack.rs:1281`），且都在判定成功/失败**之前**发生（两版都是「先施放反制，再看结果」）。

**重复与过期确认（三层，各自有独立文案）。**

1. CLI 层：没有待确认时提交 `reaction <id> …` → `no player reaction is pending`（`cli/game.rs:125`）；id 与当前窗口不一致 → `reaction ID is no longer current.` + 当前提示（`cli/game.rs:132`）。两者都是 `Outcome::Refused`，状态零变化。
2. 重放层：答案只有在 `window` 完全相等时才被消费（`reactions.rs:111`，比较含 `id`/`who`/`reaction`/`context`/`rolls_used`）；不等则置 `diverged`，`finish` 以 `pending reaction no longer matches the recorded combat event; state unchanged`（`reactions.rs:128`–`:131`）整体失败关闭，不写盘。
3. 因此「同一 id 再答一次」在结算后落到第 1 层（无待确认），在结算前重复提交落到第 2 层（答案对不上事件）；「隔了几次操作再答旧 id」落到第 1 层。三条路径都是失败关闭、消息稳定、状态不变——可判定验收点，不是「尽量拒绝」。

**断线续档与原骰复用。** `PendingCommand`（`reactions.rs:16`）随 `EncounterState.pending_command`（`state.rs:89`）写盘：记录原命令、`nonce`、已答项、`rolls` 与当前窗口；pending 期间存档 schema 为 2，结算后回到 1（章程 2026-11-25 条目）。重放时 `ReplayDice` 按 `rolls` 前缀复现原骰，不重新抽取；`finish` 只保留「做决定之前」的骰（`rolls_used` 截断，`reactions.rs:132`–`:135`），所以 `pass` 之后被丢弃的投机分支不会污染下一次结算。

**判定必须在 `take` 之后投。** 2014 的属性检定与 2024 的体质豁免都是本次结算的第一个随机量；若在窗口打开前就投，`pass` 分支会白白消耗骰子并让复现对不上。Shield 的 `would_miss_with_ac_bonus` 在 PC 重放里有同类投机检查（`engine/triggers.rs:157` 的 `tactical_ac_check`），CS-1 必须给 Counterspell 同样的保证：判定骰进 `rolls`，且 `rolls_used` 覆盖它。

**资源互斥（Shield / Ready / 反制）。** 同一 PC 每轮只有一次反应（`has_reaction` + `spend_reaction`）。窗口先到者占用反应，后到者不再提供；被反制成功的法术**不会**再打开 Shield 的 `on_hit_taken` / `on_targeted_spell` 窗口（法术根本没结算）。Ready 预付的槽不因反制而重复扣费（引擎不去重付），但退款与否按 DEC-C。

### 9.5 合成场景矩阵（AC-2）

全部用合成内容（不引用版权文本、不碰真实存档）。「可判定」指：退出码、稳定日志行、资源 `current` 前后值、目标法术是否产出效果，四项至少两项可逐字断言。

| ID | 规则集 | 设定 | 期望 |
|----|--------|------|------|
| S-1 | 2014 | 敌方施放 3 环法术，PC 用 3 环反制 | 自动成功；`COUNTERSPELL:` 行；双方各扣 1 个对应槽；PC 反应已用；目标法术零效果 |
| S-2 | 2014 | 敌方施放 5 环法术，PC 用 3 环反制，检定成功 | 检定骰入 `rolls`；`CHECK … success`；目标法术零效果 |
| S-3 | 2014 | 同上但检定失败 | `CHECK … failure` + `COUNTERSPELL FAILED:`；目标法术照常结算；PC 槽与反应**仍消耗** |
| S-4 | 2014 | 敌方施放 4 环，PC 用 **4 环**反制 | 自动成功（`scale_with_slot` 把上限抬到 4）；PC 扣 `spell-slot-4` |
| S-5 | 2014 | 敌方施放无成分的法术（合成：`components` 全 false） | 仍可反制（第 3 行）；成功则失效 |
| S-6 | 2024 | 敌方施放 3 环，PC 反制，CON 豁免失败 | `SAVE … failure`；法术消散；`SLOT REFUNDED: spell-slot-3` 出现且敌方槽 `current` 回加 1；本回合槽记录清除；敌方动作已花 |
| S-7 | 2024 | 同上但豁免成功 | `SAVE … success` + `COUNTERSPELL FAILED:`；目标法术照常；敌方槽不退（无 `SLOT REFUNDED`）；PC 槽与反应已花 |
| S-8 | 2024 | 敌方施放无任何成分的法术 | **不提供窗口**（谓词不满足）；PC 零消耗；目标法术照常；`status` 无窗口 |
| S-9 | 两版 | PC 选择 `pass` | 零消耗、状态不变、目标法术照常；`pending` 清除 |
| S-10 | 两版 | 同一窗口 id 重复 `take`；或结算后再答旧 id | 非零退出：结算后 → `no player reaction is pending`；窗口已更换 → `reaction ID is no longer current.`；重放不匹配 → `pending reaction no longer matches …; state unchanged`；三条路径资源与状态均不变 |
| S-11 | 两版 | `take` 后立刻 `kill` 进程，新进程 `status` → 回答 | 窗口、角色、法术一致；判定复现原骰（同值），不重掷 |
| S-12 | 两版 | A 施法 → B 反制 → C 反制 B；C 成功 | LIFO：C 先结算；B 的反制无效（B 的反应与槽已花）；A 的法术照常 |
| S-13 | 两版 | A 施法 → B 反制 → C 反制 B；C 失败 | B 的反制照常判定；B 成功则 A 失效 |
| S-14 | 两版 | 同一 PC 同轮先触发 Shield 窗口，再遇到可反制施法 | 反应只有一个：Shield `take` 后反制窗口不再提供；`pass` 则反制窗口仍可提供 |
| S-15 | 两版 | Ready 预付的施法被反制 | 不重复扣费；2014 不退槽；2024 退槽 + 清同回合记录（DEC-C/DEC-F 决定前只做 2014 分支） |
| S-16 | 两版 | 长施法交接回合被反制 | 进度作废、不产出效果；槽按第 8 行（DEC-B） |
| S-17 | 两版 | 反制非法术能力 / 超距 / 不可见 / 失能 / 无 ≥ 3 环槽 / 无反应 | 窗口不出现或直接拒绝；零消耗；错误行可判定 |
| S-18 | 两版 | 载入 `STATE_SCHEMA_VERSION` 1 的旧遭遇（无 counterspell 字段） | 正常加载；无窗口；行为与今天逐字节一致 |

### 9.6 实现分包（AC-3）

四个任务，每个都能独立验收、独立回退；路径互不重叠，可按依赖并行。风险等级由 Master 按 `kit/orchestration.md` 4.2 用真实 Diff 计算，本契约不预先标注。

| 任务 | 单一目标 | 依赖 | 主要允许路径 | 关键正负用例 |
|------|----------|------|--------------|--------------|
| CS-1 | 事件 `on_spell_cast` + 判定钩子 + `interrupt_spell` 效果（只用合成内容） | 无 | `tools/combat-sim/src/content/{schema,check}.rs`、`tools/combat-sim/src/engine/{abilities,triggers}.rs`、`tools/combat-sim/tests/{content,combat_spells}.rs`、`tools/combat-sim/docs/COMBAT-SPELLS.md` | S-1/S-2/S-6/S-9 的正向；S-17 的六种拒绝；`content check` 七条 error 各一例 |
| CS-2 | 两版 Counterspell 的真实数据与内容回归 | CS-1 | `LetsPlay/Rules/combat/2014/srd/srd-spells.yaml`、`LetsPlay/Rules/combat/{2014,2024}/spells.yaml`、`tools/combat-sim/tests/{spell_data,real_content,cli}.rs`、`LetsPlay/docs/spellcasting.md`、`docs/PROJECT-CHARTER.md` | S-4/S-5/S-8；2014 手写覆盖层优先；两版 `content check` 全绿；未改其它条目 id/顺序 |
| CS-3 | PC 窗口、重复/过期、断线续档、反制链 | CS-1 | `tools/combat-sim/src/reactions.rs`、`tools/combat-sim/src/cli/game.rs`、`tools/combat-sim/tests/cli.rs`、`docs/SPELLCASTING.md`、`docs/PROJECT-CHARTER.md` | S-9..S-14；旧 pending schema 2 往返；同一 id 二次回答失败且状态不变 |
| CS-4 | Ready / 长施法 / 旧状态兼容与 DM 文档 | CS-1、CS-3 | `tools/combat-sim/src/engine/{ready,triggers}.rs`、`tools/combat-sim/src/long_cast.rs`、`LetsPlay/docs/spellcasting.md`、`docs/PROJECT-CHARTER.md` | S-15/S-16/S-18；长施法进度作废不重复扣费；`STATE_SCHEMA_VERSION` 保持 1 |

三条约束写进每个子任务的验收：**不新增依赖**；**不降低测试强度**（不删断言、不加 skip）；**改变行为或规则支持的 PR 在同一 PR 更新章程**（LIVING CHARTER，D-10）。

**状态与决策门**：本契约不新增持久化文件、不改 `STATE_SCHEMA_VERSION`（保持 1）、不动 advancement 锁与资源锁；唯一的持久变化是 pending 期间沿用既有 schema 2、结算后回到 1。若某个子任务发现必须新增持久字段、迁移旧状态、改变锁语义或触及隐私边界，按 `AGENTS.md` 第 5 节进入 `NEEDS_HUMAN_DECISION`，不得夹带在实现 PR 里。

### 9.7 需要决定的项（实现前必须落定）

| ID | 问题 | 选项 | 建议 | 未定前的实现边界 |
|----|------|------|------|------------------|
| DEC-A | NPC 是否自动反制？ | A：固定策略「能付且目标是敌对施法就 take」；B：只对 DM 标记的施法者；C：NPC 一律 pass | A（可预测、可测），策略写进数据 `ai.role` | 只实现 PC 窗口；NPC 保持 manual |
| DEC-B | 长施法被反制的语义与扣槽时点 | A：进度作废，2014 不退槽、2024 退槽；B：反制对长施法无效 | A，但扣槽时点以 #439/#445 实测口径为准（U-3） | 先不做长施法分支 |
| DEC-C | Ready 预付法术被反制时 2024 是否退槽 | A：退（按 2024 原文「slot isn't expended」）；B：不退（沿用 Ready「一律不退」既有规则） | A，并在章程记录这条例外 | 只做 2014 分支（不退）；2024 走 manual |
| DEC-D | 是否为 Counterspell 写 `spell` 块与新效果（内容格式变化） | A：写（与 T5 手写层一致）；B：只写 `spell_catalog` + 新效果（block 不一致） | A | 不加数据，运行时保持 manual |
| DEC-E | 反制链是否设上限 | A：不设上限（规则如此），引擎按 LIFO 逐个窗口；B：上限 1 层，更深交 DM | A | 只支持单层 |
| DEC-F | 2024 退款是否撤销「本回合已用槽」记录 | A：撤销（否则退款后仍不能再施法）；B：不撤销（更保守） | A | 不实现 `refund_slot` |
| DEC-G | PC 多窗口的交互形态（一次一个 id）是否接受 | A：接受（沿用现有 `reaction <id>`）；B：改成链式一次确认 | A | 已在 §9.4 按 A 设计，若改需重写该节 |

DEC-A..DEC-F 需要在 CS-1/CS-3/CS-4 启动前由项目所有者或 Master 落定并写进章程；DEC-G 属产品行为，未定则 CS-3 不开工。

### 9.8 未验证假设

| ID | 假设 / 未知 | 怎么验证 | 影响 |
|----|-------------|----------|------|
| U-1 | 2024 的豁免 DC 是反制者的法术豁免 DC；tracked pack 的 `manual` 省略了这句 | 用 SRD 5.2.1 p.120 原文核对（`manual` 文本见 `srd-5.2.1-spells.pack.json:5736`） | 第 5 行；CS-2 数据 |
| U-2 | 2014 被反制的法术**槽位消耗**（「fails and has no effect」不等于退费） | 以 SRD 5.1 p.131 与同版规则书施法章核对；结论写进章程 | 第 8 行；CS-2 |
| U-3 | 长施法在开始时扣槽还是完成时扣槽 | 用 #439 / #445 的实测记录核对 `long_cast` 的扣费点 | DEC-B；CS-4 |
| U-4 | `can_see` 的引擎语义（遮蔽、隐形、黑暗）是否等价于规则的「see a creature」 | 读 `engine/senses.rs` 语义并与两版视觉规则对照 | 第 2 行；CS-1 门槛 |
| U-5 | 同一次事件里多个反制者的排序（距离/先攻/索引）能被玩家与 AI 接受 | CS-3 的合成用例 + 玩家侧确认 | §9.2 排序规则 |

### 9.9 本文与验收标准的对应

| AC | 本文章节 | 可核对的形式 |
|----|----------|--------------|
| AC-1 | §9.1（14 行 × 5 列）、§9.2（钩子位置与三条理由） | 每行都有规则来源（SRD 页码 / tracked 数据行）与代码落点（文件:行） |
| AC-2 | §9.3（数据形状与日志）、§9.4（窗口/重放/过期/互斥）、§9.5（S-1..S-18） | `pass` 零成本、重复/过期失败关闭、原骰复用、LIFO 链、Shield/Ready 互斥都有可判定期望 |
| AC-3 | §9.6（CS-1..CS-4 + 路径 + 正负用例）、§9.7（DEC-A..G）、§9.8（U-1..U-5） | 子任务范围有限、路径不重叠、每个都有正负用例；锁/schema/隐私变更全部落在 DEC 与决策门内 |

## 10. 高级法术第二场景：Dispel Magic 两版结算契约（设计，未实现）

> 状态：**设计，未实现（2026-12-06，Phase B / v1.10.0，任务 B0）。** 本节只定义目标行为、数据形状、合成场景与实现分包；不修改代码、规则数据、存档 schema、玩家文档或 CI。当前运行时 `dispel-magic` 仍走手动确认：2014 由 `LetsPlay/Rules/combat/2014/srd/srd-spells.yaml` 的旧占位条目解析，2024 由随包 SRD 的 `manual` 文本解析，效果由 DM 裁定。
> 基线：`main` @ `3c76725`（#484 合入后）。交付时 `main` 已前进到 `3be3f2c`（#485 只改 `talkdnd`，`combat-sim` 未变），本文代码行号仍以 `3c76725` 为准。
> 规则来源：随包 SRD 的 `manual` 字段——`LetsPlay/Rules/combat/2014/srd/srd-5.1-spells.pack.json` 与 `LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json` 中 `id: dispel-magic` 的条目（SRD 5.1 / SRD 5.2.1「Dispel Magic」）。本节只做简短转述，不抄原文。2026-12-06 已对照官方 SRD 5.1 / 5.2.1 PDF 逐行确认：本矩阵 16 行全部成立，两版只有「ongoing」一处措辞差异。
> 与既有决定的关系：`Ability` 唯一执行器、法术元数据、`spell_catalog` 只读边界（§2.5、§3.1）不变；D-1..D-12 不变；§9 的 Counterspell 契约不变。本节新增 D-B1..D-B5 的实现契约。

### 10.1 逐版规则矩阵（D-B1..D-B4）

两版 `Dispel Magic` 的机械文本**没有差异**：2024 只是把 2014 的 “Any spell” 写成 “Any ongoing spell”，并显式说 “ongoing”；目标列表、3 环/升环门槛、施法属性检定与 DC 全部相同。因此引擎仍然**零 edition 分支**，两版数据可以同形。下表逐行给出规则来源与代码落点。

| # | 维度 | 2014（SRD 5.1） | 2024（SRD 5.2.1） | 引擎落点 | 来源 |
|---|------|-----------------|-------------------|----------|------|
| 1 | 环级 / 学派 / 施法时间 / 成分 | 3 环、防护、1 action、V/S | 同左 | `Ability { slot_level: 3, activation: action }` + `SpellMeta { level: 3, casting_time.unit: action, components.verbal/somatic }` | 两版 `manual` 首行 |
| 2 | 射程与目标 | 120 尺；一个生物、对象或魔法效果 | 同左 | `range: 120` + `target: {type: creature}`（B1 只做生物，见 §10.7 DEC-B1-4） | 两版 `manual` 第 2 段 |
| 3 | 自动结束阈值 | 目标身上 `level <= 3` 的法术结束；使用更高环槽时，`level <= 所用槽位环级` 的法术也自动结束 | 同左 | `DispelMagicEffect.auto_max_level = 3` + `scale_with_slot = true` | 两版 `manual` 第 2 段与 “At higher levels” |
| 4 | 高于阈值 | 用**施法属性**做一次属性检定（不是豁免、不加熟练），DC = 10 + 目标法术环级 | 同左 | `DispelMagicCheck { ability: spellcasting, dc_base: 10, plus_spell_level: true }`；投骰者 = 驱散者 | 两版 `manual` 第 2 段 |
| 5 | 覆盖范围 | 目标身上**所有**符合条件的法术逐项结算，不是只选一个 | 同左（“Any ongoing spell ... For each ongoing spell”） | 先按 §10.2 的分组键把条件归并成“项”，再逐项判定 | 两版 `manual` 第 2 段 |
| 6 | 驱散者的花费 | 1 个动作 + 1 个 3 环或更高法术位 | 同左 | 既有 `plan_spell_cast` / `spend_cost` / `spend_action`；`--slot` 升环 | 两版 `manual`；§4.1 |
| 7 | 被驱散法术的花费 | 法术已发动：动作与法术位都消耗，只是效果结束（失败关闭，不退费） | 同左 | `DispelMagicEffect` 只移除条件/专注，不触碰目标法术施法者的资源 | 两版文本均未给退款条款 |
| 8 | 目标是专注者 | 结束目标身上的法术；该法术在其**所有**目标上的效果随之结束 | 同左 | 调 `break_concentration`（`engine/concentration.rs:370`），它清除所有 `concentration && source == 目标` 的条件 | 两版文本 + 既有专注模型 |
| 9 | 目标是他人专注法术的受益者 | 只结束该目标身上的这一项；施法者继续专注，其他受益者保留（规则解释，见 DEC-B1-11） | 同左 | 只删除目标 `conditions` 中同一分组键的条件，不动 `state.concentration` | 两版文本 “on the target”；DEC-B1-11 |
| 10 | 与 Counterspell | 可被反制；反制成功则驱散不产生效果 | 同左 | 走 §9 的 `on_spell_cast` 钩子；被反制后不进入 `apply_effects`（`engine/abilities.rs:859` 的早返回） | §9；章程 2026-12-05 条目 |
| 11 | 与 Ready / 长施法 | 走正常施法路径；Ready 预付与长施法完成回合同样会产生 `on_spell_cast` 事件 | 同左 | `engine/ready.rs:92`、`long_cast.rs` 的 `CastRecipe`；不新增状态机 | §9.1 第 11–12 行 |
| 12 | 同回合限制 | 附赠动作法术后不能再施法（1 动作戏法除外）；驱散是 1 action，通常不受限 | 每回合至多消耗一个法术位；驱散消耗槽，故同回合第二次用槽施法会被拒 | 复用 `check_spell_turn`（`engine/abilities.rs:19`）与 `check_slot_spell_turn`（`:74`） | 章程 2026-11-25 条目 |
| 13 | 非法目标 / 失败关闭 | 无目标、超距、看不见（B1 不检查视线）、无施法属性、无槽、失能 → 拒绝且无任何消耗 | 同左 | 目标与距离在 `use_resolved_ability` 前置校验（`abilities.rs:744`）；施法属性在 `plan_spell_cast`（`:159`）新增前置校验 | 两版文本；§4.3 错误语义 |
| 14 | 目标身上没有可驱散法术 | 仍然消耗动作与法术位，只产生“无效果” | 同左 | 效果分支写 `DISPEL NONE` 日志，不退款 | 两版文本（未给“必须有法术”前置） |
| 15 | 对象与“魔法效果本身” | 可以选择对象或魔法效果 | 同左 | B1 不建模对象；持续区域在 B2a 后按区域 id 解除（§11）；B1 对 `target: zone` 数据直接拒绝 | 两版文本；DEC-B1-4 |
| 16 | 可判定输出 | 哪一项法术、环级、检定值、成功/失败、是否结束专注 | 同左 | 稳定日志行见 §10.3 末 | 本契约新增 |

**矩阵自检**：第 1–5 行回答“驱散什么、怎么判”；第 6–9 行回答“双方各付什么、专注如何收尾”；第 10–15 行回答“边界与组合”。两版没有机械差异，因此第 3、4 行的数据在两版必须逐字相同；任何未来差异只能进数据或本矩阵，不能写 edition 分支。

### 10.2 触发点与环位追踪（D-B1、D-B3）

`dispel-magic` 不新增触发器；它是普通动作施法，在 `use_resolved_ability` 的既有扣费与效果管线内结算。真正需要新增的是**环位记录**与**分组**。

**`cast_level` 的写入点。** `ActiveCondition`（`state.rs:868`）与 `ConcentrationState`（`state.rs:281`）各加一个 additive 字段：

```rust
#[serde(default, skip_serializing_if = "Option::is_none")]
pub cast_level: Option<u32>,
```

旧状态没有该字段时读为 `None`；`STATE_SCHEMA_VERSION` 保持 1。写入路径固定为：

1. `use_resolved_ability` 在 `abilities.rs:845`–`:851` 计算本次有效环位 `slot_level`（`--slot` 优先，其次契约槽、奥术、`ability.slot_level`）。
2. `abilities.rs:887`–`:890` 把它写进 `effect_source.slot_level`；`apply_effects` → `apply_condition_internal`（`engine/effects.rs:122`）在创建条件时把 `context.source.slot_level` 转成 `u32` 写入 `cast_level`。非法术能力没有 `source.slot_level`，保持 `None`。
3. `begin_concentration`（`engine/concentration.rs:7`）增加一个 `cast_level: Option<u32>` 参数，写入 `ConcentrationState.cast_level`（`:18`–`:24`）与专注条件（`:27`–`:41`）。调用点共 4 处：`abilities.rs:882`（普通施法）、`concentration.rs:189`/`:350`（长施法与完成）、`ready.rs:92`（Ready 预付）。普通施法传第 1 步的 `slot_level`；长施法传 `CastRecipe.slot_level`。Ready 没有升环入口（`ReadyOptions` 没有 `--slot`），触发时 `plan` 与 `cast.slot_level` 均为空，所以预付时记 `ability.slot_level`，与触发时效果管线记录的值一致（B1-1 实现时确认，修正了本节原先「Ready 传 `slot_level`」的写法）。
4. 只记录 `> 0` 的环位；戏法与无槽能力保持 `None`。`ActiveCondition` 的 `created_by`（`:883`）仍是能力 id，`source`（`:871`）仍是施法者名，二者不替代 `cast_level`。**存储口径与解析口径不同**：戏法的 `cast_level` 是 `None`（没有消耗环位），但解析环级时不能因此跳过；`SpellMeta.level` 是必填字段（`content/schema.rs:1490`–`:1493`），合法内容总能得到环级，戏法得到 `0`。

**分组键（D-B3）。** 对目标 `T`，收集其 `conditions` 中满足以下全部条件的实例：

- `created_by = Some(id)`，且 `state.content.abilities.get(id)` 存在并带 `spell: Some(_)`（证明它是法术，而不是普通特性）；
- `source = Some(name)`，且该名字能解析到现存战斗者；
- 环级 `level = cast_level.or(ability.slot_level).or(spell.level)` 存在且 `>= 0`。

`spell.level` 是**兜底来源**，不是可选项：`SpellMeta.level` 必填，所以只要能力带 `spell` 块，环级就一定可知。戏法的 `cast_level` 为 `None`、`ability.slot_level` 也可能为 `None`，但 `spell.level = 0`，因此 `level = 0`；两版文本都是 “Any spell of 3rd level or lower”，0 环戏法应被自动驱散。

分组键为 **`(source, created_by, level)`**，每组视为目标身上的一项法术。同一施法者的同一法术对同一目标只可能有一份实例：`apply_condition_internal` 以 `condition` id 查找并整体替换（`conditions.rs:89`–`:100`），因此刷新会保留最新 `cast_level`，不会并发两份。若一次施法施加多个不同条件（例如同时 `charmed` 与 `incapacitated`），它们共享同一 `source/created_by/cast_level`，会归入同一项并一起结束，符合“一项法术”的语义。

**目标自己是专注者。** 若 `state.concentration[T].ability = Some(id)` 且该 id 是带 `spell` 的能力，而目标的条件中还没有该项（例如只影响他人的法术），把它补成一项：`source = T`、`level = ConcentrationState.cast_level.or(ability.slot_level).or(spell.level)`。解除这一项时调 `break_concentration(T)`（`concentration.rs:370`），由它把 `concentration && source == T` 的条件从所有战斗者身上移除；这与既有“死亡/失能结束专注”的清理路径一致。**长施法进行中**（B1-2 实现时确认），这个字段是 `"long-cast:<cast id>"` 标记（`long_cast.rs` 的 `CONCENTRATION_PREFIX`），既不是能力 id 也不是已发动的法术：不算一项，目标身上没有其它法术时得到 `DISPEL NONE`。

**歧义与处理。** 以下情形不在 B1 猜测，逐条失败关闭或写日志：

| 情形 | 处理 |
|------|------|
| `created_by` 缺失或解析不到能力 | 不算一项法术，跳过；不写日志（普通条件） |
| 能力存在但没有 `spell` 块 | 不算法术，跳过；普通法术来源不完整时由 `content check` 报警 |
| `source` 缺失或解析不到施法者 | 不算一项法术，跳过并写 `DISPEL SKIP: <condition> (unknown source)` |
| 环级缺失（能力带 `spell` 块却仍拿不到 `cast_level`/`slot_level`/`spell.level`） | 只可能来自手改或损坏状态；合法内容不可达（`SpellMeta.level` 必填）。不猜；写 `DISPEL SKIP: <spell> (unknown level)`，该目标继续保留 |
| 同一 `(source, created_by)` 出现两个不同 `level` | 理论上只可能来自手改状态；按 `level` 各算一项，逐项结算，日志逐项写 |
| 目标身上有多个同名条件的重复实例 | 引擎按 id 替换，正常不会出现；若手改状态出现重复，先按 `condition` 去重，取第一条的 `cast_level` |

**结算顺序。** 分组后按 `(level, created_by, source)` 升序稳定排序，再逐项判定。排序是契约的一部分：每个高于阈值的项消耗一个 d20，顺序不稳定会让 `--seed` 重放对不上，也会让日志不可断言。逐项结算时每结束一项后要重新核对剩余项（B1-2 实现时确认）：`break_concentration` 可能把后面某项的条件一并移除，已不存在的项不写 `DISPEL:` 行、也不再为它投骰。

### 10.3 数据形状：一个新效果，零 edition 分支（D-B5）

只新增一个 `Effect` 变体，其余全部复用既有结构（`Ability`、`SpellMeta`、`AbilityCost`、`spend_cost`、`spend_action`、`begin_concentration`、`break_concentration`、`D20Roll`、`LogSink`）。

1. `Effect::DispelMagic(DispelMagicEffect)`：`content/schema.rs:1796` 的枚举加一项；`EFFECT_KEYS`（`:1814`）加 `"dispel_magic"`；`Deserialize` 的 `match`（`:1858`）加分支。
2. `DispelMagicEffect` 字段：

```rust
#[serde(deny_unknown_fields)]
pub struct DispelMagicEffect {
    /// 基础自动结束上限；`scale_with_slot` 为真时取 max(该值, 本次施法环位)。
    #[serde(default = "default_dispel_auto_max")]
    pub auto_max_level: u8, // 3
    #[serde(default = "default_true")]
    pub scale_with_slot: bool,
    pub check: DispelMagicCheck,
}

#[serde(deny_unknown_fields)]
pub struct DispelMagicCheck {
    /// `spellcasting` 解析为驱散者自己的施法属性；也接受 str/dex/con/int/wis/cha。
    pub ability: String,
    /// DC = dc_base + 目标法术环级。
    pub dc_base: i32,
    #[serde(default)]
    pub plus_spell_level: bool,
}
```

3. 两版数据同形，写在各自手写层：

```yaml
- id: dispel-magic
  name: Dispel Magic
  tags: [spell, abjuration]
  activation: action
  cost: {resource: spell-slot-3, amount: 1}
  slot_level: 3
  range: 120
  target: {type: creature}
  effects:
    - dispel_magic:
        auto_max_level: 3
        scale_with_slot: true
        check: {ability: spellcasting, dc_base: 10, plus_spell_level: true}
  spell:
    level: 3
    school: abjuration
    casting_time: {amount: 1, unit: action}
    components: {verbal: true, somatic: true}
    range_text: "120 feet"
    duration_text: Instantaneous
    upcast: {text: "A higher slot raises the automatic ceiling.", dice_unchanged: true}
  source: "SRD 5.1 Dispel Magic"   # 2024 写 5.2.1
```

4. **移除 2014 遗留占位**：删除 `LetsPlay/Rules/combat/2014/srd/srd-spells.yaml` 的 `dispel-magic` 条目（`:2323`–`:2339`），由 `2014/spells.yaml` 的新结构化条目覆盖 pack。2024 的 pack 条目继续只带 `spell_catalog`，由 `2024/spells.yaml` 覆盖；`content check` 的“spell tag without metadata”警告应随之消失，而不是新增警告。
5. **升环但不换骰**：`plan_spell_cast`（`abilities.rs:159`）当前对 `slot > base_level` 且 `spell.upcast` 存在但 `dice_by_level` 没有该级的情况直接 `bail!`（`:276`–`:282`）；没有 `upcast` 块时则设 `manual_followup = true` 并要求 `--confirm-manual`（`:283`–`:290`）。`dispel-magic` 的升环完全由 `auto_max_level`/`scale_with_slot` 表达，没有主伤害骰，因此需要 additive 的 `UpcastSpec.dice_unchanged: bool`（`schema.rs:1467`）：为真时允许任意 `slot > base`、`manual_followup` 保持 `false`，并写一行 `UPCAST: <法术> slot <N> (no dice; effects scale)`。这是本场景唯一需要动 `plan_spell_cast` 的地方，见 §10.7 DEC-B1-2。

**`content check` 新增规则（全部 error，避免静默错结算）：**

| 检查 | 理由 |
|------|------|
| `dispel_magic` 出现在没有 `spell` 块的能力上 | 环级与施法属性都无从判定 |
| B1 中 `target.type` 不是 `creature`（`self`/`zone`） | B1 只做生物；对象与区域必须在后续场景显式开启 |
| `check.dc_base` 缺失或非正 | 缺失时反序列化失败（该字段必填——`content check` 的错误在加载时不强制，给缺省值会让漏写的数据静默运行；B1-2 确认）；非正由 `content check` 报 error。DC 无法计算 |
| `check.ability` 既不是 `spellcasting` 也不是六属性之一 | 投骰修正无法解析 |
| `plus_spell_level: false`（结构里没有其它 DC 来源，所以一律报 error；B1-2 确认） | 高环法术会永远用错 DC |
| `auto_max_level == 0` 且 `scale_with_slot: false` | 任何法术都要检定；若确实如此应显式写 `check`，不要用 0 表示 |
| `dice_unchanged: true` 但 `dice_by_level` 非空 | 数据自相矛盾 |
| 同时出现 `upcast.dice_by_level` 的某项会替换主伤害，但能力没有任何 `Attack`/`Save`/`Damage`/`Heal` | 升环骰无处落地 |

**结算（`apply_effect` 的新分支，`effects.rs:34`）：**

1. 从 `context.source.slot_level` 取驱散者的施法环位 `slot`；缺失则报错（B1 不应发生，`plan_spell_cast` 已保证）。
2. 阈值 `auto_max = if scale_with_slot { max(auto_max_level, slot) } else { auto_max_level }`。
3. 按 §10.2 分组目标身上的法术项，稳定排序。
4. 对每项：`level <= auto_max` → 结束；否则 `D20Roll::roll(spellcasting_check_modifier(state, actor, ability), Normal, rng)`，与 `dc_base + level` 比较。
5. “结束一项”：删除目标身上该分组键的全部条件；若该项是目标自己的专注法术，改调 `break_concentration(target)`；若该项带 `concentration` 但目标是受益者，只删目标条件，不动施法者专注。
6. 不触碰目标法术施法者的资源，也不退驱散者自己的槽；驱散者的槽已在 `use_resolved_ability` 扣过。

**稳定日志行（逐字断言）：**

- `DISPEL: <caster> ends <spell> (level N) on <target>`
- `DISPEL CHECK: <caster> d20 <n> + <mod> = <total> vs DC <dc> <success|failure>`
- `DISPEL FAILED: <spell> (level N) remains on <target>`
- `DISPEL CONCENTRATION: <target>'s concentration on <spell> ends`
- `DISPEL NONE: <target> has no dispellable spell`
- `DISPEL SKIP: <spell> (unknown level)` / `DISPEL SKIP: <condition> (unknown source)`

日志不输出未识别生物的名字；`--hide-dc` 继续由 `player::hide_dcs` 处理，`DISPEL CHECK ... DC` 行与既有豁免行同一口径。`DISPEL CHECK` 的修正项用 `format_signed_term`（`+ 2` / `- 1`），与 `COUNTERSPELL CHECK` 行同一格式。目标自己的专注法术被结束时，`DISPEL:` 行与 `DISPEL CONCENTRATION:` 行都写，`DISPEL:` 在前；目标身上只有来源无法解析的条件时，先写 `DISPEL SKIP` 行、再写 `DISPEL NONE:`。以上三条是 B1-2 实现时确认的口径。

### 10.4 日志、重放与断线续档（D-B4）

**没有玩家窗口。** `dispel-magic` 是普通动作施法，不产生 `pending_command`，不使用 schema 2，不引入 `reaction <id>`。它可能被 Counterspell 的窗口拦截，但那是 §9 的既有机制，不是本场景的新状态。

**原子写入。** 一次 `cast` 只在命令末尾写一次 `*.state.json`；失败关闭发生在扣费前（目标/距离/施法属性/槽/同回合），因此失败不扣槽、不改状态。检定失败发生在扣费后，按 RAW **不退槽**；这不是“失败关闭”，而是“结算失败”。

**重放。** 分组顺序稳定 + 每项只投一个 d20，使 `--seed N` 对同一初始状态可逐字复现。重复执行同一命令不是幂等的：第一次已把法术结束，第二次得到 `DISPEL NONE`，并再次消耗动作与槽（如果仍有槽）。契约测试必须覆盖“同一命令运行两次”的结果，而不是假设幂等。

**断线续档。** 写盘成功即完成；没有中间态。若写盘前进程被杀，状态保持命令前（法术仍在、槽未扣），重跑是安全的首次执行。若写盘后断开，状态已包含结束结果与日志，`status` 可直接看到剩余法术项。

**与 `--json`。** `dispel` 本身不新增 JSON 输出；`status --json` 通过条件列表的变化体现结果（`conditions` 中该项消失，`concentrating` 变 `false`）。B1 不新增状态字段之外的投影。

### 10.5 合成场景矩阵（后续直接转成契约测试）

全部使用合成内容（通用 id、通用条件、不引用版权文本），并同时跑 2014/2024 两套 `ruleset`。`content check` 必须在两版全绿。

| ID | 规则集 | 设定 | 期望 |
|----|--------|------|------|
| D-1 | 2014 | 目标身上有 3 环法术施加的 1 个条件；施法者用 3 环驱散 | 自动结束；`DISPEL:` 行；目标条件消失；驱散者动作与槽已花 |
| D-2 | 2014 | 目标身上有 5 环法术条件；检定成功 | `DISPEL CHECK ... success`；条件消失 |
| D-3 | 2014 | 同 D-2 但检定失败 | `DISPEL CHECK ... failure` + `DISPEL FAILED:`；条件保留；**驱散者槽与动作仍花** |
| D-4 | 2014 | 4 环法术 + 用 4 环槽驱散 | 自动结束（`scale_with_slot` 把上限抬到 4）；日志 `level 4` |
| D-5 | 两版 | 目标同时有 2 环与 5 环两项法术；检定成功 | 两项都结束；日志顺序固定（2 环在前，5 环在后）；只投 1 个 d20 |
| D-6 | 两版 | 目标自己是专注者，其专注法术还影响第三个生物 | `DISPEL CONCENTRATION:`；目标专注清空；第三个生物身上的该法术条件同时消失 |
| D-7 | 两版 | 目标身上有他人施加的专注法术（如祝福），施法者仍在专注 | 按 DEC-B1-11 选项 A：只删目标身上的条件；施法者 `concentrating` 仍为真；其他受益者保留 |
| D-8 | 两版 | 目标身上有非法术条件（`created_by: null`） | 不被误删；日志无该项 |
| D-9 | 两版 | 目标身上只有戏法施加的条件（`cast_level: None`，`spell.level = 0`） | 视为 0 环，自动结束；`DISPEL: ... (level 0)`；不写 `DISPEL SKIP` |
| D-10 | 两版 | 目标身上没有任何可驱散法术 | `DISPEL NONE:`；动作与槽仍消耗 |
| D-11 | 两版 | 驱散者没有 `spellcasting` 属性 | 扣费前失败；退出码非零；槽、动作、目标状态零变化 |
| D-12 | 两版 | 目标不是生物（对象或区域） | B1 在数据/参数层拒绝；零消耗；错误行给出“B2a 后按区域 id 解除”的提示 |
| D-13 | 2024 | 同 D-1 | 与 2014 逐字相同的结果与日志（两版无机械差异） |
| D-14 | 两版 | 载入没有 `cast_level` 的旧状态 | 正常加载；先按能力 `slot_level` 回退，再按 `spell.level` 回退；两者都没有才 `DISPEL SKIP`（合法内容不可达） |
| D-15 | 两版 | `--slot 2` 低于基础 3 环 | 既有 `plan_spell_cast` 拒绝；零消耗 |
| D-16 | 两版 | `--slot 9` 驱散 9 环法术 | 自动结束（上限 9）；日志 `level 9` |
| D-17 | 2014 | `content check` 两版内容 | 旧 `srd-spells.yaml` 占位已删；`dispel-magic` 来源是 `2014/spells.yaml`；无“spell tag without metadata”错误/警告 |
| D-18 | 两版 | 同一命令连续执行两次 | 第二次 `DISPEL NONE`；再次消耗动作与槽（若可用）；状态可判定 |
| D-19 | 两版 | 驱散被 Counterspell 反制 | 走 §9；驱散零效果；驱散者槽按 §9 规则处理；不产生 `DISPEL:` 行 |
| D-20 | 两版 | 目标身上同一法术施加了两个不同条件 | 两个条件归为同一项，一起结束；日志只出现一次 `DISPEL:` |
| D-21 | 两版 | 目标是队友（`side: party`），身上有敌人施加的法术条件（B1-2 新增） | `creature` 目标没写 `side` 时可以选任意一方；条件被结束 |
| D-22 | 两版 | 目标正在长施法（`concentration.ability` 是 `"long-cast:<id>"` 标记）（B1-2 新增） | `DISPEL NONE:`；长施法不受影响 |
| D-23 | 两版 | 同一 `--seed`、同一初始状态，同一命令运行两次（B1-2 新增） | 日志与状态逐字相同 |
| D-24 | 两版 | `rules.concentration_condition` 为空，目标自己的专注法术只靠 `state.concentration` 可见（B1-2 新增） | 仍被补成一项并结束；第三生物身上的该法术条件同时消失 |
| D-25 | 两版 | 自然 1（+9，DC 10）与自然 20（-2，DC 19）（B1-2 新增） | 属性检定不自动失败，也不自动成功 |
| D-26 | 两版 | 目标身上只有 `source` 缺失或解析不到的条件（B1-2 新增） | `DISPEL SKIP: <condition> (unknown source)`；条件保留；随后 `DISPEL NONE:` |
| D-27 | 两版 | 目标的专注法术结束时顺带移除了后面一项的条件（B1-2 新增） | 该项不写 `DISPEL:` 行，也不投骰 |
| D-28 | 两版 | 没有施法属性的生物对驱散执行 Ready 预付（B1-2 新增） | 失败，零消耗，不存 Ready 记录 |

### 10.6 实现分包（B1）与门禁

**实现进度（2026-12-06）**：B1 全部四步（B1-1 `cast_level`、B1-2 `Effect::DispelMagic`、B1-4 `UpcastSpec.dice_unchanged`、B1-3 两版真实数据/删 2014 占位/玩家文档）均已完成。

四个子任务，B1-1 是纯 additive 状态，B1-2 才引入行为。B1-2 与 B1-4 都动 `schema.rs`/`abilities.rs`，必须按 **B1-1 → B1-2 → B1-4 → B1-3** 的顺序串行合并；否则 B1-3 数据里的 `UpcastSpec.dice_unchanged` 会被 `deny_unknown_fields` 拒绝。每个子任务都必须带正负用例，且不得降低既有测试强度。

| 任务 | 单一目标 | 依赖 | 主要允许路径 | 关键正负用例 |
|------|----------|------|--------------|--------------|
| B1-1 | `cast_level` additive 字段 + 4 个写入点；旧状态字节不变 | 无 | `tools/combat-sim/src/state.rs`、`engine/{abilities,conditions,concentration,effects,ready}.rs`、`tools/combat-sim/tests/combat_spells.rs` | D-14；旧状态加载与保存 round-trip；非法术能力 `cast_level: None` |
| B1-2 | `Effect::DispelMagic` + 分组 + 检定 + 稳定日志（合成内容） | B1-1 | `content/{schema,check}.rs`、`engine/{effects,abilities,ready,triggers,dispel}.rs`、`tools/combat-sim/tests/dispel_magic.rs`（按实际落地修订） | D-1..D-10、D-19..D-28；`content check` 6 条 error 各一例（另 2 条属于 B1-4） |
| B1-3 | 两版真实数据 + 删除 2014 占位 + 玩家文档 | B1-2、B1-4 | `LetsPlay/Rules/combat/{2014/srd/srd-spells.yaml,2014/spells.yaml,2024/spells.yaml}`、`LetsPlay/docs/spellcasting.md`、`tools/combat-sim/tests/{spell_data,real_content}.rs` | D-13、D-17；两版 `content check` 全绿；未改其它条目 id/顺序 |
| B1-4 | `UpcastSpec.dice_unchanged` + 升环校验 + 兼容/重放 | B1-2 | `content/schema.rs`、`content/check.rs`、`engine/abilities.rs`、`tools/combat-sim/tests/combat_spells.rs` | D-4、D-15、D-16、D-18；`--seed` 重放逐字一致 |

**门禁（每个 PR 都要满足）：**

- `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`。
- 两版 `combat-sim content check` 全绿（2014 与 2024 各跑一次）。
- `cargo run --package talkdnd-dev -- check-leaks` 与 `check-letsplay`。
- 不新增 crate 依赖；不改主存档 schema；`STATE_SCHEMA_VERSION` 保持 1；不改 `LetsPlay/AGENTS.md`。
- 若某个子任务发现必须迁移旧状态、改变锁语义或触碰隐私边界，按 `AGENTS.md` 第 5 节进入 `NEEDS_HUMAN_DECISION`，不得夹带。

### 10.7 需要决定的项（实现前必须落定）

| ID | 问题 | 选项 | 建议 | 未定前的实现边界 |
|----|------|------|------|------------------|
| DEC-B1-1 | 分组键是否就是 `(source, created_by, level)`，`level` 由 `cast_level`/`slot_level`/`spell.level` 依次回退 | A：是；B：加上 `applied_round`；C：只按 `concentration` 分组 | A。`applied_round` 会被刷新（`conditions.rs:86`），不能做稳定键；`concentration` 会漏掉非专注法术；`spell.level` 必填，戏法得到 0 | 只实现 A；其余情形写 `DISPEL SKIP` |
| DEC-B1-2 | 升环但无骰的法术如何绕过 `plan_spell_cast` 的 bail/confirm | A：新增 `UpcastSpec.dice_unchanged: bool`；B：给 `dispel-magic` 写一个空 `upcast` 并对 `Effect::DispelMagic` 特判；C：要求 `--confirm-manual` | A。B 是引擎对具体效果的特判，违反“唯一执行器”；C 把已建模的升环误报成 manual | 不实现 `--slot > 3`；B1 只支持 3 环 |
| DEC-B1-3 | 一次驱散结束目标身上**所有**合格法术，还是只选一项 | A：全部；B：一项（需 `--target-spell` 选择） | A，两版文本都是 “Any spell ... For each spell”。B 需要新的目标参数与窗口 | 只按 A 实现；若需 B 另立契约 |
| DEC-B1-4 | B1 是否覆盖“对象/魔法效果” | A：只做生物，区域留给 B2a；B：同时做对象；C：同时做区域 | A。对象在遭遇状态里没有独立实体；区域 id 在 B2a 才存在 | `target: zone` 数据在 `content check` 直接报错 |
| DEC-B1-5 | 目标身上无可驱散法术时是否仍扣槽 | A：扣（RAW 未给前置条件）；B：拒绝且不扣 | A | 写 `DISPEL NONE:` |
| DEC-B1-6 | 旧二进制读到 `cast_level` 的行为 | A：静默忽略（serde 默认）；B：拒绝整个状态 | A。`ActiveCondition`/`ConcentrationState` 没有 `deny_unknown_fields`；旧二进制本来也不会结算驱散 | 不需要额外版本门 |
| DEC-B1-7 | 驱散者没有施法属性时何时失败 | A：`plan_spell_cast` 扣费前；B：效果内失败（已扣费） | A | B1 只在 A 下实现 |
| DEC-B1-8 | 目标自己的专注法术是否总是整条结束（含其他目标） | A：是；B：只结束目标身上的条件 | A，按 §10.1 第 8 行 | 由 `break_concentration` 实现 |
| DEC-B1-9 | 日志措辞是否冻结为 §10.3 的 6 行 | A：冻结；B：允许后续调整 | A（与 CS-1 同口径） | 测试逐字断言 |
| DEC-B1-10 | 2014 旧占位删除是否算“行为变化”需要章程条目 | A：是，随 B1-3 在章程记录；B：只算数据清理 | A，因为 `content check` 警告与运行时来源都变了 | B1-3 未合并前保留旧占位 |
| DEC-B1-11 | 对多目标法术的**一名受益者**驱散时，效果范围是“该目标身上的这一项”还是“整条法术” | A：只结束该目标身上的效果，施法者继续专注、其他受益者保留；B：整条法术对所有目标结束 | A。贴两版 “on the target ends” 的字面；想达成 B 的 DM 仍可再驱散专注者或手动结束专注 | 只实现 A；B 需要显式 UI/命令另立契约 |

### 10.8 未验证假设

| ID | 假设 / 未知 | 怎么验证 | 影响 |
|----|-------------|----------|------|
| U-B1-1 | 两版除 “ongoing” 外没有机械差异 | 对照两版 `manual` 全文；已在 2026-12-06 读取，但仍建议在 B1-3 用真实 SRD PDF 复核一次 | 第 3、4 行；两版数据同形 |
| U-B1-2 | 所有由法术施加的条件都会写 `created_by` 与 `source` | **已核对**：效果管线这一处写 `created_by` 与 `source`，其余 8 个调用点（非法术路径）都是 `None`，会被静默跳过 | 分组键；D-8 |
| U-B1-3 | 同一 `(source, created_by)` 不会并发两份 | **已核对**：按 `condition` id 整体替换；手改状态除外 | 分组键；D-20 |
| U-B1-4 | 施法属性检定不加熟练，`spellcasting_check_modifier` 正是这个语义 | 读 `engine/triggers.rs:243`–`:255`；与 SRD 第 4 行对照 | DC 与投骰修正 |
| U-B1-5 | `break_concentration` 不会误删另一项专注法术的条件 | 它按 `source == name && concentration` 清除，不检查 `created_by`；若同一施法者有两个专注来源（不应发生）会误删。B1-2 的 D-27 用例固定了这种级联下的日志口径（被顺带移除的项不写行、不投骰）；「同一施法者不会有两个专注来源」的断言改由 B2a-2 承担（§11.9 U-B2-7） | D-6、D-27 |
| U-B1-6 | `--slot` 升环不会触发 `check_manual_spell_cast` 的 manual 路径 | 依赖 DEC-B1-2 的 `dice_unchanged`；当前代码会触发 | D-4、D-16 |

### 10.9 本文与路线图 Phase B 第 2 条的对应

`docs/POST-V1.9-ROADMAP.md` Phase B 第 2 条要求“结构化 `dispel-magic`：替换旧手动占位，按规则结算 `<= 槽位` 自动驱散、高环检定 `DC = 10 + 目标法术环位`，同步清理条件与关联专注，两版日志可追溯”。对应关系：

| 路线图要求 | 本文章节 | 可核对形式 |
|------------|----------|------------|
| 替换旧手动占位 | §10.3 第 4 条、D-17 | 2014 旧条目删除；两版来源可查 |
| `<=` 槽位自动驱散 | §10.1 第 3、6 行；§10.3 第 5 步 | 阈值公式 + 升环场景 D-4/D-16 |
| 高环检定 DC = 10 + 环位 | §10.1 第 4 行；§10.3 第 4 步 | 日志逐字 `DISPEL CHECK` |
| 清理条件与关联专注 | §10.1 第 8–9 行；§10.2 分组；D-6/D-7 | 条件与 `state.concentration` 前后值 |
| 两版日志可追溯 | §10.3 末；§10.5 | 6 条稳定日志 + D-1..D-20 |

## 11. 第三场景：持续区域内核与场域法术（设计，未实现）

> 状态：**设计，未实现（2026-12-06，Phase B / v1.10.0，任务 B0）。** 本节定义 `EncounterState` 的区域状态、数据形状、几何复用、触发管线、CLI/状态投影与 B2a/B2b 分包；不修改代码、规则数据、存档 schema、玩家文档或 CI。当前运行时 `spirit-guardians`、`moonbeam` 等仍只有 `Note` + `manual`；`web` 只有施放瞬间的一次 `Save`，没有持续区域。
> **修订（2026-12-06）**：B1-1 合并后按 `main` `cb62b77` 的代码事实逐条核对了 §11.2–§11.9，修正 16 处与代码不符的假设（见 §11.10）；分包由 B2a-1/2/3 改为 **B2a-1 → B2a-4**，区域遮蔽延后到第一个需要它的法术。下文带「修订」标记的段落以修订后的口径为准。
> 基线：行号以 `3c76725` 为准，已漂移；一律按函数名 / 结构体名定位。
> 规则来源：官方 SRD 5.1 与 SRD 5.2.1 PDF 的对应条目（修订：初稿依据随包 SRD 的 `manual` 字段，全量审计发现随包文本有转述错误，例如 `spike-growth` 把「必须检定」写成「可以检定」，所以改以官方原文为准）；下文只做简短转述并标条目名。
> 范围：B2b 只做路线图点名的 5 个法术；B2a 是内核，任何新增场域法术都必须先复用同一内核，不写第二个结算器。

### 11.1 逐版规则矩阵（五个法术）

> 规则来源（修订，2026-12-06）：官方 SRD 5.1 与 SRD 5.2.1 PDF 的对应条目。本节 41 行与 §10.1 的 16 行共 57 行逐行核对：52 行确认、5 行修正（带「修订」标记，见 §11.10）。五个法术的材料成分文本两版都不同（Web 除外），结构同为 V/S/M，所以不要按材料字符串做跨版本一致性校验。

#### 11.1.1 Moonbeam（SRD 5.1 / 5.2.1「Moonbeam」）

| 维度 | 2014 | 2024 | 数据表达 |
|------|------|------|----------|
| 环级 / 施法 / 成分 | 2 环、1 action、V/S/M | 同左 | `spell.level: 2`、`casting_time.unit: action` |
| 范围 / 形状 | 120 尺内一点；半径 5 尺、高 40 尺的圆柱 | 同左 | `target: {type: zone}` + `AreaSpec { shape: cylinder, radius: 5, width_ft: 40 }` |
| 持续 / 专注 | 至多 1 分钟、专注 | 同左 | `Ability.duration { minutes: 1 }` + `concentration: true` |
| 出现触发 | 文本没有“出现时”触发 | 圆柱出现时，区域内每个生物做一次豁免 | `ZoneTriggers.on_appear` 只在 2024 数据非空 |
| 进入 / 回合触发 | 一回合内首次进入，或在其回合开始时位于区域内（修订：「a turn」不是「其回合」）。原文**没有**「区域移入其空间」 | 区域移入其空间、进入区域、或在其回合结束时位于区域内；每回合至多一次 | `on_enter` + `on_turn_start`（2014，不写 `enter_on_moved_into`）；`on_appear` + `on_enter` + `on_turn_end`（2024，另写 `enter_on_moved_into: true`，由 `zone move` 的扫掠触发，DEC-B2-22）；两版都靠 `fired` 保证每回合至多一次 |
| 豁免 / 伤害 | CON 豁免；失败 2d10 光耀，成功半伤 | 同左 | `Save { ability: con, half: true, on_fail: [Damage { 2d10, radiant }] }` |
| 变形特殊条款 | 针对 **Shapechanger 类型**的生物：豁免带劣势；失败恢复原形，离开光柱前不能再变形 | 针对当前处于变形状态的生物：失败恢复原形（没有劣势条款）。修订：两版的触发对象不同 | 劣势与“离开前不能再变形”超出既有 `Save` 字段；B2b 把它写成一段自拟的 `manual` 短句，随 `status` 展示、由 DM 结算（DEC-B2-20 之后不再因此要求 `--confirm-manual`） |
| 移动 | **施放之后的每个自己回合**可用 1 action 把光柱移动 60 尺（修订：原文没有「至多」） | 在**后续回合**用 Magic action 移动至多 60 尺 | `ZoneMove { activation: action, max_ft: 60 }`；两版都映射 `Activation::Action`；`zone move` 在创建当回合被拒绝（DEC-B2-21） |

#### 11.1.2 Spirit Guardians（SRD 5.1 / 5.2.1「Spirit Guardians」）

| 维度 | 2014 | 2024 | 数据表达 |
|------|------|------|----------|
| 环级 / 施法 / 成分 | 3 环、1 action、V/S/M | 同左 | `spell.level: 3` |
| 范围 / 形状 | 以你为中心 15 尺 | 15 尺 Emanation | `target: {type: self}` + `AreaSpec { shape: emanation, radius: 15 }` |
| 持续 / 专注 | 至多 10 分钟、专注 | 同左 | `duration { minutes: 10 }` + `concentration: true` |
| 出现触发 | 无 | 无（文本是“进入/结束回合”） | `on_appear: []` |
| 进入 / 回合触发 | 一回合内首次进入，或在其回合开始时位于区域内（修订：「a turn」不是「其回合」）。原文**没有**「区域移入其空间」 | Emanation 移入其空间、进入、或在其回合结束时位于区域内；每回合至多一次 | `on_enter` + `on_turn_start`（2014，不写 `enter_on_moved_into`）；`on_enter` + `on_turn_end`（2024，修订：没有 `on_turn_start`），另写 `enter_on_moved_into: true`——施法者移动使 Emanation 压到生物身上时触发 `on_enter`（修订，DEC-B2-22） |
| 豁免 / 伤害 | WIS 豁免；失败 3d8 光耀（善良/中立）或 3d8 黯蚀（邪恶），成功半伤 | 同左 | `Save { ability: wis, half: true, on_fail: [Damage { 3d8, radiant 或 necrotic }] }`；阵营选择用数据/`Choice` |
| 减速 | 区域内速度减半 | 同左 | `ZoneTag::SpeedHalved` |
| 指定不受影响 | 施放时可指定任意数量**你能看见**的生物不受影响 | 可指定生物不受影响，但文本删掉了「你能看见」（修订） | 创建时 `--exempt <name>` 写入 `ActiveZone.immune`（§11.3）；「可见」不做校验（与 B1 不检查视线同一口径） |
| 移动 | 无 | 无 | `ZoneMove: None`；`follow_caster: true` |

#### 11.1.3 Web（SRD 5.1 / 5.2.1「Web」）

| 维度 | 2014 | 2024 | 数据表达 |
|------|------|------|----------|
| 环级 / 施法 / 成分 | 2 环、1 action、V/S/M | 同左 | `spell.level: 2` |
| 范围 / 形状 | 60 尺内一点；20 尺立方 | 同左（“20-foot Cube there”） | `target: {type: zone}` + `AreaSpec { shape: cube, radius: 20 }` |
| 持续 / 专注 | 至多 1 小时、专注 | 同左 | `duration { minutes: 60 }` + `concentration: true` |
| 进入 / 回合触发 | 在其回合开始时位于区域内，或在其回合中进入 | 一回合内首次进入，或在其回合开始时位于区域内 | `on_enter` + `on_turn_start`；两版文本差异只影响“进入”是否要求首次，可用同一 `on_enter` + `once_per_turn` 近似 |
| 豁免 / 条件 | DEX 豁免；失败被束缚，直到离开或挣脱 | 同左 | `Save { ability: dex, on_fail: [ApplyCondition { restrained }] }` |
| 地形 / 遮蔽 | 困难地形、轻度遮蔽 | 同左 | `ZoneTag::DifficultTerrain` + `ZoneTag::LightlyObscured`；遮蔽标签随 Web 所在的 B2b-3 由 B2a-5 解禁（修订） |
| 挣脱 | 被束缚者用 1 action 做 STR 检定对抗法术 DC | 同左（STR (Athletics)） | 新增 `zone escape <id> <creature>` 动作，复用 `CheckEffect` 的 STR/熟练口径 |
| 锚定 | 未锚定（未跨两个固体、未铺在地面/墙/顶）时在施法者下回合开始崩塌 | 同左 | `ActiveZone.anchored: bool`；未锚定写 `remaining_rounds: 1` 并在施法者下回合开始移除 |
| 易燃 | 5 尺立方遇火 1 轮烧尽，起火格内开始回合者受 2d4 火焰 | 同左 | B2b 最小项：`Note` + DM；完整燃烧需要火焰交互（§11.8） |

#### 11.1.4 Spike Growth（SRD 5.1 / 5.2.1「Spike Growth」）

| 维度 | 2014 | 2024 | 数据表达 |
|------|------|------|----------|
| 环级 / 施法 / 成分 | 2 环、1 action、V/S/M | 同左 | `spell.level: 2` |
| 范围 / 形状 | 150 尺内一点；20 尺半径 | 20 尺半径 Sphere | `target: {type: zone}` + `AreaSpec { shape: sphere, radius: 20 }` |
| 持续 / 专注 | 至多 10 分钟、专注 | 同左 | `duration { minutes: 10 }` + `concentration: true` |
| 移动伤害 | 进入或在区域内移动，每移动 5 尺受 2d4 穿刺 | 同左 | **需要第五个触发 `on_move { per_feet: 5 }`**；`on_enter` 不足以表达“每 5 尺” |
| 地形 | 困难地形 | 同左 | `ZoneTag::DifficultTerrain` |
| 伪装 | 施放时看不见区域的生物**必须**做 WIS (Perception) 检定对抗法术 DC，成功则识别危险（修订：原文是 must，随包文本误作 can） | 需 Search 动作 + WIS (Perception 或 Survival) | `Note` + DM；或 `ZoneSpec.camouflage` 小扩展（§11.8） |
| 出现 / 回合触发 | 无 | 无 | `on_appear: []`；`on_turn_start/end: []` |

#### 11.1.5 Wall of Fire（SRD 5.1 / 5.2.1「Wall of Fire」）

| 维度 | 2014 | 2024 | 数据表达 |
|------|------|------|----------|
| 环级 / 施法 / 成分 | 4 环、1 action、V/S/M | 同左 | `spell.level: 4` |
| 范围 / 形状 | 120 尺内固体表面；60 尺长×20 尺高×1 尺厚，或直径 20 尺的环形墙 | 同左 | 直墙：数据写 `shape: line` + `height_ft: 20`，运行时是 `ZoneGeometry::Wall { length_ft: 60, height_ft: 20, ring: false }`；环形墙：同一几何 `ring: true`（修订：`AreaShape::Line` 没有高度轴） |
| 持续 / 专注 | 至多 1 分钟、专注 | 同左 | `duration { minutes: 1 }` + `concentration: true` |
| 出现触发 | 墙出现时，区域内每个生物 DEX 豁免；失败 5d8 火焰，成功半伤 | 同左（“each creature in its area”） | `on_appear` + `Save { ability: dex, half: true, on_fail: [Damage { 5d8, fire }] }` |
| 持续伤害（选定一侧） | 施法时选定一侧；在其回合结束时位于该侧 10 尺内或墙内，受 5d8 火焰 | 同左 | `ActiveZone.side: Selector` + `on_turn_end` 的侧向判定；另一侧无伤害 |
| 进入墙内 | 一回合内首次进入墙内或在其回合结束时在墙内，受 5d8 | 同左 | `on_enter` + `on_turn_end` |
| 不透明 | 墙不透明 | 同左 | `ZoneTag::Opaque`（视觉查询用；B2b 可先 manual） |
| 升环 | 5 环起每环 +1d8 | 同左 | `spell.upcast.dice_by_level` 替换 `on_appear`/`on_turn_end` 的主伤害 |

**矩阵自检**：五个法术都把“谁在区域内、何时触发、触发什么”拆成数据字段；2014/2024 的差异集中在 `on_appear` 的有无（Moonbeam）、`on_turn_end` 的有无（Moonbeam/Spirit Guardians）、速度减半与地形标签。`spike-growth` 暴露了 D-B8 四个触发点不够用，见 §11.8 DEC-B2-2。

### 11.2 状态与几何（D-B7、D-B9）

`EncounterState`（`state.rs`，结构体从 `:45` 起）加一个 additive 字段：

```rust
#[serde(default, skip_serializing_if = "Vec::is_empty")]
pub zones: Vec<ActiveZone>,
```

`STATE_SCHEMA_VERSION` 保持 1；空 `zones` 不序列化，所以旧状态文件逐字节不变。

**代码事实（修订）。** `EncounterState` 的 `extra` 是 `#[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]`（`state.rs:96-99`），所以旧二进制读到 `zones` 会把它原样保留在 `extra` 里、完全不生效（DEC-B2-10）。`STATE_SCHEMA_VERSION` 只对普通状态等于 1：存在 `pending_command` / `casting` / `registration` 时期望版本是 2–5（`expected_schema_version`），构造带这些字段的测试状态要写对应版本。**`EncounterState` 的 `PartialEq` 是手写的**（`state.rs:124-146`）：新增 `zones` 必须加进比较，否则 round-trip 断言会假通过。`ActiveZone` 字段表：

| 字段 | 类型 | 含义 / 写入点 |
|------|------|----------------|
| `id` | `String` | 稳定 id，建议 `<ability_id>-<created_round>`；同回合重复则加 `-2`、`-3` 后缀 |
| `ability` | `String` | 来源能力 id（用于日志、`content check` 与替换） |
| `source` | `Option<String>` | 施法者名；场景危险区可为 `None` |
| `cast_level` | `Option<u32>` | 与 §10.2 同一语义；用于升环与驱散 |
| `geometry` | `ZoneGeometry` | `Area(AreaShape, size_ft, width_ft)`：Sphere / Emanation / Cylinder / Cube / Cone，直接复用 `space::area_cells`（Cylinder 的 `size_ft` 是半径、`width_ft` 是高度，从原点层向上）；`Wall { length_ft, height_ft, ring }`：直墙或环形墙，是 zone 自己的几何，不进入 `space::AreaShape`（见下方「墙的高度」） |
| `origin` | `ZoneOrigin` | `Fixed { position, facing }` 或 `Caster { name }`；`follow_caster` 为真时每次触发按名字解析 |
| `follow_caster` | `bool` | emanation 必为真；`content check` 校验 |
| `tags` | `Vec<ZoneTag>` | `DifficultTerrain`、`SpeedHalved`。遮蔽类标签（`LightlyObscured` / `HeavilyObscured` / `Opaque`）在感知接入之前由 `content check` 拒绝（DEC-B2-12 延后） |
| `dc` | `Option<i32>` | 施放时定格的豁免 DC（`score_context(caster).spell_dc`），见 D-B10 |
| `remaining_rounds` | `Option<u32>` | `None` = 直到专注结束；`1 分钟 = 10`、`10 分钟 = 100`、`1 小时 = 600` |
| `concentration` | `bool` | 与 `Ability.concentration` 一致；专注结束时清理 |
| `fired` | `BTreeMap<String, (u32, usize)>` | 生物名 → 最近一次触发的 `(round, turn)`；实现“每回合至多一次” |
| `created_round` | `u32` | `state.round` |
| `side` | `Option<ZoneSide>` | Wall of Fire 的选定侧（`Near`/`Far`），按施法时朝向定格 |
| `anchored` | `bool` | Web 锚定；未锚定时 `remaining_rounds = 1` |
| `immune` | `Vec<String>` | 施放时指定不受影响的生物名 |
| `manual` | `Option<String>` | 未能自动化的子句（变形、伪装、燃烧等），随 `status` 展示 |

`ZoneTriggers` 与 `ZoneSpec`（数据侧，`content/schema.rs` 的 `Ability` 旁）：

```rust
#[serde(deny_unknown_fields)]
pub struct ZoneSpec {
    pub area: AreaSpec,          // 复用 content/schema.rs:1350
    #[serde(default)] pub ring: bool,
    #[serde(default)] pub height_ft: Option<i32>,   // 仅 line 形状：墙高，必须 > 0
    #[serde(default)] pub follow_caster: bool,
    #[serde(default)] pub tags: Vec<ZoneTag>,
    #[serde(default)] pub triggers: ZoneTriggers,
    #[serde(default)] pub move: Option<ZoneMove>,
    #[serde(default)] pub side: Option<ZoneSide>,
    #[serde(default)] pub enter_on_moved_into: bool,   // 修订（DEC-B2-22）：区域移到生物身上算不算它进入
}

pub struct ZoneTriggers {
    #[serde(default)] pub on_appear: Vec<Effect>,
    #[serde(default)] pub on_enter: Vec<Effect>,
    #[serde(default)] pub on_move: Option<ZoneMoveDamage>,  // 每 per_feet 尺触发一次
    #[serde(default)] pub on_turn_start: Vec<Effect>,
    #[serde(default)] pub on_turn_end: Vec<Effect>,
}

pub struct ZoneMoveDamage {
    pub per_feet: i32,
    pub effects: Vec<Effect>,
}

pub struct ZoneMove {
    pub activation: Activation,  // action | bonus_action
    pub max_ft: i32,
}
```

`Ability.zone: Option<ZoneSpec>` 加在 `area` 之后。`Ability.effects` 仍在施放瞬间结算（保持既有语义）；五个 B2b 法术把瞬时/持续效果放进 `zone.triggers`，`Ability.effects` 留空或只放 `Note`。**注意（修订）**：`is_self_source_area` 要求 `effects` 非空且不全是 `Note`（`engine/abilities.rs`），所以这类能力不会走 #484 的自源范围成员路径，而是走 `TargetType::SelfTarget` 的普通分支；`on_appear` 的成员集合必须由 zone 钩子自己算，不能依赖既有的 self-area 路径。

**几何复用（修订）。** 带空间状态的网格场景直接调 `space::area_cells`（`space/query.rs`）与 `space::area_intersection`，成员判定沿用 #484 的 `area_members`（`engine/abilities.rs`）；朝向复用 `zone_area_facing`，中心点复用 `resolve_area_center`（`engine/ready.rs`，依次接受 `x,y`、区域名、生物名）。**空间查询是按需启用的**：`Grid` 场景若没有 `spatial` / pose / `vertical` / `cell_height_ft` / `terrain_volumes`，走的是旧网格路径，不经过 `area_cells`。旧网格（`Position::Cell` 且无 `SpatialState`）按 #484 的做法合成一格 `SpatialPose`；纯区域图场景只能表达 Sphere / Emanation，其它形状按半径近似并写一行日志，与 `self_source_area_members` 的尾部一致。

**墙的高度（修订，U-B2-1）。** `AreaShape::Line` 在 `area_cells` 里没有高度轴——只生成原点层的格子，`width_ft` 是墙厚——所以「20 尺高的墙」不能用 `AreaShape::Line` 表达。`ZoneGeometry::Wall` 由 zone 模块自己判定：水平足迹是直线（或圆环：到中心的径向距离落在环厚之内），垂直方向看生物的占用高度是否低于墙底加 `height_ft`。数据侧 `ZoneSpec.height_ft` 只允许出现在 `line` 形状上且必须大于 0，其它形状拒绝（圆柱的高度写在 `width_ft`）。`AreaShape` 的公共枚举与 `area_cells` 的契约都不变（DEC-B2-3、DEC-B2-14）。

### 11.3 数据形状（D-B8）

YAML 示例使用**合成 id**，不拿真实法术名做骨架；真实法术只出现在 §11.1 的矩阵里。

```yaml
- id: test-aura
  name: Test Aura
  tags: [spell]
  activation: action
  cost: {resource: spell-slot-3, amount: 1}
  slot_level: 3
  range: 0
  target: {type: self}
  area: {shape: emanation, radius: 15}
  concentration: true
  duration: {minutes: 10}
  effects: []
  zone:
    area: {shape: emanation, radius: 15}
    follow_caster: true
    tags: [difficult_terrain, speed_halved]
    triggers:
      on_appear:
        - save: {ability: wis, dc: "{spell_dc}", half: true,
                 on_fail: [{damage: {dice: "3d8", type: radiant}}]}
      on_enter:
        - save: {ability: wis, dc: "{spell_dc}", half: true,
                 on_fail: [{damage: {dice: "3d8", type: radiant}}]}
      on_turn_start:
        - save: {ability: wis, dc: "{spell_dc}", half: true,
                 on_fail: [{damage: {dice: "3d8", type: radiant}}]}
    move: null
  spell:
    level: 3
    school: conjuration
    casting_time: {amount: 1, unit: action}
    components: {verbal: true, somatic: true}
    range_text: Self
    duration_text: "Up to 10 minutes"
    upcast: {text: "Damage increases at higher slots.", dice_by_level: {4: "4d8", 5: "5d8"}}
```

约定：

- **触发列表是既有 `Effect` 列表**，不发明第二套结算器；`Save`、`Damage`、`ApplyCondition`、`Check`、`ForcedMove`、`Note` 全部复用。
- **2014/2024 差异全部由数据表达**：`on_appear` 的有无、`on_turn_end` 的有无、`tags`、`move.activation`、`immune` 的默认值，都不写 edition 分支。
- **豁免 DC 定格**：创建 zone 时把 `{spell_dc}` 求值成 `ActiveZone.dc`；触发时 `Save` 的 `dc` 优先使用 `EffectContext.dc_override`（新增字段），没有则按原表达式求值。这样施法者之后被减益/增益不会改变已存在区域的 DC（D-B10）。**豁免 DC 有两个求值点（修订）**：`apply_save_effect` 与 `ApplyCondition.save_ends.dc`（都在 `engine/effects.rs`）——两处都要优先用 `dc_override`，否则经 `save_ends` 施加的条件仍用实时的 `{spell_dc}`。
- **升环骰（区域 vs 瞬时）**：瞬时法术维持 `plan_spell_cast` 的 `replace_main_dice` 的既有语义（只看 `ability.effects`，只替换**第一个**主伤害/治疗）；带 `zone` 的能力必须替换**全部**主伤害/治疗实例（B2a-2 已实现为 `zones::replace_all_main_dice`）：
  1. 扫描 `Ability.effects` 与 `zone.triggers` 的每个触发列表（`on_appear` → `on_enter` → `on_move.effects` → `on_turn_start` → `on_turn_end`）。
  2. 对每个 `Attack.damage[0]`、`Save.on_fail` 中的 `Damage`、`Heal`，若其基础骰表达式等于该能力的“基础主骰”（数据声明的那个，或全部主实例一致的表达式），就把该级 `upcast.dice_by_level` 替换进去；若有多个不同表达式的主实例，数据必须用显式标记（如 `Damage.main: true`）说明哪些随升环增长，`content check` 拒绝未标记且无法判定的情况。
  3. Wall of Fire 是验收样本：出现时、首次进入墙内或回合结束时在墙内、选定一侧 10 尺内回合结束，三处都是 5d8 火焰；升到 5 环后**三处都变成 6d8**，不能只换第一处。
  4. `content check` 对带 `zone` 且带 `upcast` 的能力要求：至少有一个主伤害/治疗实例可被替换；每个声明为主实例的骰都能被同一张 `dice_by_level` 覆盖；否则 error（避免“升环后部分伤害不涨”）。若需要显式标记，给 `DamageEffect` 加 additive `main: bool`（默认按表达式判定）。瞬时法术仍按“主效果恰好一个”的既有规则检查。
- **`on_move` 的每 5 尺**：`on_move` 触发的 `Damage` 需要一个 `per_feet` 口径。建议在 `ZoneTriggers` 上用 `on_move: { per_feet: 5, effects: [...] }`（而不是裸 `Vec<Effect>`），由 `content check` 要求 `per_feet > 0`；见 §11.8 DEC-B2-2。
- **`immune`** 是运行时字段，不写入数据；`cast ... --exempt <name>`（可重复）在创建时解析为战斗者名。若某个法术没有指定能力，`content check` 不给默认值。
- **`side`** 只给 Wall of Fire 一类；`content check` 要求 `side` 只出现在线性/环形几何上。
- **`on_leave` 只接受确定性效果（修订，B2a-2b，DEC-B2-15）**：`triggers.on_leave` 是第六个触发列表，同样是既有 `Effect` 列表，但 `content check` 只放行 `remove_condition` 与 `note`，其余（`save` / `damage` / `attack` / `check` / `heal` 等）报 error。原因：区域也会在 `break_concentration` 里被移除，而它没有 `rng` 参数；这条触发用固定的替身 rng，放行带骰的效果会让 `--seed` 重放失去意义。用例 Z-41。
- **`escape`（修订，B2a-4b，DEC-B2-16）**：`zone.escape: {condition, skill 或 ability 二选一, activation}`，挣脱是数据驱动的检定（2014 用 `ability: str`，2024 用 `skill: athletics`），引擎不加 edition 分支。命令语义见 §11.5。
- **未锚定不加数据字段（修订，DEC-B2-17）**：哪些法术可能未锚定由 DM / 施法者判断，入口是 `cast ... --unanchored`（§11.5），程序不判断区域是否跨在固体之间。
- **`enter_on_moved_into`（修订，2026-12-07，DEC-B2-22）**：`ZoneSpec` 上的布尔，缺省 `false`。它回答的是「**区域原点移到生物身上**，算不算这个生物**进入**了区域」。两版原文在这里不同：2024 的 Moonbeam / Spirit Guardians / Cloudkill 都有「区域（移）入其空间」，2014 的同名法术只有「生物进入或在其回合开始时位于区域内」。数据因此只在 2024 写 `true`，引擎不加 edition 分支。它约束**所有**因原点移动而产生的扫掠：`zone move`（B2a-4b）与跟随型 emanation 被施法者带走（`fire_move` 第 1 段，B2a-4b 起两者共用 `sweep_zone_origin`）。为 `true` 时，对「旧原点下不在、新原点下在」的生物触发 `on_enter`（受 `fired` 约束）；为 `false` 时扫掠只结算 `on_leave`（不再被覆盖的生物），被新盖住的生物要等它自己进入或自己的回合触发。`content check`：`enter_on_moved_into: true` 而 `on_enter` 为空时报 error。用例 Z-52；Z-5 的合成夹具自本修订起写 `enter_on_moved_into: true`。

### 11.4 触发管线（file:function）

| 事件 | 钩子位置 | 触发内容 |
|------|----------|----------|
| 区域创建 + `on_appear` | `engine/abilities.rs::use_resolved_ability` 在 `apply_effects` 之后、`run_ready_triggers` 之前（`use_resolved_ability` 结尾；行号随版本漂移，按函数名定位） | `zones::create_zone`，然后对区域内成员跑 `on_appear`；`Ability.effects` 仍先按既有路径结算 |
| `on_enter` / `on_move`（旧网格移动） | `engine/movement.rs::move_to_at` 每步位置更新之后（`fire_enter_triggers` 调用点旁） | 新函数 `zones::fire_move(state, mover, old, new, rng, log)`，**每步都调**；进入判定只用“旧位置不在、新位置在”，不看格子的区域标签是否变化 |
| `on_enter` / `on_move`（空间移动） | `engine/movement.rs::spatial_move_to_at` 每步位置更新之后 | 同上。**不能**复用 `fire_enter_triggers`（修订）：它只处理 `scene.triggers` 的 `OnEnterArea`，而且空间路径只在格子的区域标签变化时才调它 |
| `on_enter` / `on_move`（强制移动） | `engine/movement.rs::spatial_forced_move` 每步之后 | 同上；强制移动也算“移动”，计入每 5 尺 |
| `on_enter` / `on_move`（旧版强制移动） | `engine/effects.rs::apply_forced_move` 的遗留循环（旧网格与纯区域图） | 每步也调 `zones::fire_move`；位移按格长（网格）或这条边的距离（区域图）计。目标死亡 / 0 HP 或被钩子挪离本步落点后停止后续步（与空间强制移动同一规则） |
| `on_enter`（坠落落地） | `engine/flight.rs` 写入落点格之后 | 调 `zones::fire_move`；落地只触发进入，不计“每 5 尺”。起飞与改高度只改同一格的 z，不调 `fire_move`（DEC-B2-13） |
| `on_move`（每 5 尺） | 与上面各移动循环同一批调用，按**实际位移**（尺）累计 | 每累计满 `per_feet` 结算一次；困难地形让步进成本翻倍，但位移仍按 5 尺计 |
| `on_leave`（修订，B2a-2b，DEC-B2-15） | `engine/zones.rs::fire_move`（移动者「上一步在区域内、这一步不在」；在同一步的 `on_enter` / `on_move` **之前**结算，见下方「触发顺序」）；跟随型 emanation 的扫掠（`fire_move` 第 1 段：按旧原点在区域内、按新原点不在的生物）；`zones::remove_zone` 与 `end_concentration_zones`（区域被移除时的当前成员） | 生物「不再位于区域内」时触发，**不受 `fired` 约束**（同一回合离开两次就触发两次）。只接受不掷骰的效果（`content check` 报 error）：`break_concentration` 没有 `rng` 参数，这条触发用固定的替身 rng，带骰的效果会破坏 `--seed` 重放。`EffectContext` 与其它触发一致（`actor` = 区域来源、`target` = 该生物、`dc_override` = `zone.dc`）。不处理传送等不经过移动入口的位置变化，也不为「同一步里被钩子从落点挪走」补发（与 as-built 注「`on_move` 累计」里的提前返回是同一条规则） |
| `on_turn_start` | `engine/turns.rs::start_turn` 在 `run_owned_triggers(StartOfTurn)` 之后 | `zones::fire_turn_start(state, index, ...)`；只对“当前位于区域内”的生物触发 |
| `on_turn_end` | `engine/turns.rs::end_turn` 在 `run_owned_triggers(EndOfTurn)` 之后、`expire_conditions` 之前 | `zones::fire_turn_end(state, index, ...)` |
| 持续时间到期 | `engine/turns.rs::start_turn`，当前生物是区域来源时 | 对 `source == 当前生物` 的 zone 递减 `remaining_rounds`；到 0 移除并写日志。来源不在场（场景危险区、施法者已离场）时改在跨轮（`state.round` 递增）时递减。**注意（修订）**：这与条件的口径不同——条件的 `Rounds` / `Minutes` 是在被影响者自己的 `end_turn` 递减（DEC-B2-4）。**到 0 的移除（修订，B2a-2b，DEC-B2-18）**：经统一入口 `zones::remove_zone(state, id, reason, log)`——先对当前成员触发 `on_leave`，再移除并写 `ZONE EXPIRED: {id} ({ability}) ({reason})`（`reason` = `duration`），该区域若是其来源当前的专注来源则接着结束该施法者的专注 |
| 专注结束 | `engine/concentration.rs::break_concentration` 在清完条件之后 | `zones::end_concentration_zones(name)`；移除 `concentration && source == name` 的 zone，日志带 `(concentration ended)`。**修订（B2a-2b）**：移除前对当前成员触发 `on_leave`；这个函数不回调 `remove_zone`（它本来就在 `break_concentration` 里，回调会互相递归） |
| 施法者死亡 / 0 HP / 失能 | `engine/concentration.rs::on_death` → `break_concentration` | 同一条清理；非专注 zone 不因施法者死亡提前结束（由持续回合决定） |
| `zone move`（B2a-4b） | `engine/zones.rs::move_zone` + 新 CLI 分支 | 全部校验通过才支付 `ZoneMove.activation`（校验次序见 §11.5；修订：创建当回合不可移动，DEC-B2-21）；移动原点后对「移动前不在、移动后在」的生物触发 `on_enter`（仅当数据的 `enter_on_moved_into: true`，DEC-B2-22），对「移动前在、移动后不在」的生物触发 `on_leave`——与跟随型 emanation 的扫掠共用同一段实现 |
| 困难地形 | 空间路径：`engine/movement.rs::spatial_movement_map` 里每格的 `movement.difficult`（现在是 `cell.difficult && !flying`）；旧网格与纯区域图：`space/grid.rs` 的 `movement_cost` / `zone_edge_cost` | 目标格落在 `DifficultTerrain` zone 内时，步进成本翻倍；飞行不受影响（沿用现有判定） |
| 速度减半 | `engine/spatial.rs::effective_speed_from`（回合开始与突进是它仅有的调用点）+ 移动循环里的进入 / 离开钩子 | 回合开始时位于减速区域内 → 速度减半，与条件造成的减半合并为**一次**；移动中进入 → `speed_left` 减去当前速度的一半（最低 0）并写日志；离开全部减速区域 → 加回。见 DEC-B2-6 |
| 遮蔽 | **延后（修订，DEC-B2-12）**：`obscurement_at` 与 `can_see` 在 `Grid` 场景都只读场景级的 `scene.obscured`，不看格子 | 感知接入之前 `content check` 拒绝遮蔽类标签；随第一个遮蔽类场域法术所在的分包一起实现（B2a-5） |

**as-built 注（2026-12-06，PR #503 第 1 轮修订）。**

- **成员判定。** 移动钩子（`fire_move` 的进入与每 5 尺）与回合钩子（`zone_members_by_id`）在**启用空间查询的网格场景**里统一为「目标足迹 × 目标垂直带」与区域的相交：带主体下标的 `position_in_zone_with_origin` 对 `ZoneGeometry::Area` 用该主体的 `Footprint` 与身高在给定位置 / 高度构造 `SpatialBody`，再与 `area_cells` 的结果做 `area_intersection(...).intersects`；判定「旧位置是否在区域内」时用同一足迹构造旧位置的身体。跟随型 emanation 的扫掠与 `any_speed_halved_at` 自动沿用这一判定，没有第二套实现。`ZoneGeometry::Wall` 两条钩子都只看锚点格与底部高度（已知近似，未在本次统一）；遗留网格按格、纯区域图按半径近似，`position_is_zone_difficult` 与 `difficult_zone_cells`（无主体下标）保持原口径。
- **垂直语义。** `Area` 形状不是「从地面向上无限延伸」：它是 `area_cells` 生成的三维格子（`Sphere` / `Emanation` 以原点为中心向 ±半径展开，`Cylinder` 从原点层向上 `width_ft`），成员判定用目标的身体垂直带（脚部高度到身高）与这些格子相交。因此同一格改变高度可能改变 `Sphere` / `Cylinder` 的成员关系；但起飞与只改高度仍不调 `fire_move`，只有坠落落地触发进入（DEC-B2-13）。
- **`on_move` 累计。** 单次移动命令内累计（`zone_move_accum` 由调用方持有），按「落点在该区域内」的步计位移：网格每步 5 尺，区域图按这条边的 `edge_distance`（不是被困难地形翻倍后的 `cost`）。跨命令不累计。每累计满 `per_feet` 结算一次；若某次结算让移动者死亡 / 0 HP 或被效果挪离落点，立即停止后续结算，**未用完的余数保留在累加器里**（S-b）。若 `on_enter` 结算后移动者已死亡 / 0 HP 或被挪离 `new_pos`，同一步不再结算 `on_move`，也不再处理后续区域或第 3 段速度调整（`was_in` / `now_in` 已过期）。
- **空间路径按剩余预算截停。** `spatial_move_to_at` 的预规划只用一次预算；若本次移动中区域减速（`fire_move` 第 3 段）减少过该移动者的 `speed_left`，之后每一步在应用前检查余额是否付得起 `step.cost_ft`，付不起就停在当前格并写一行日志（含名字与坐标），正常返回 `Ok`；`speed_left` 不会为负。遗留路径维持「超出速度只提示不截停」，这是刻意边界：空间路径已按预算规划，遗留网格 / 区域图沿用 `move_to` 的既有口径（非区域原因造成的超支仍只提示）。
- **无法移动即停。** `move_to_at` 在休眠 / 死亡检查之后、空间分派之前先做一次前置检查：带 `ConditionFlag::SpeedZero` / `ConditionFlag::Incapacitated` 或 `effective_speed <= 0` 时直接 `bail!`，**零副作用**（不改位置、不扣移动、不写移动日志）；两条路径共用这一入口。移动过程中区域钩子跑完（含 `run_enter_reach_triggers` 与被挪走检查）后，若移动者带上这两个标志，完成当前这一步即停止本次移动并写日志。
- **U-B2-2（已用探针实测）。** 遗留网格的点中心瞬时区域（`area_targets` → `space.area_positions`，切比雪夫方块）与区域模板（`area_cells`）的成员集合**不一致**。以半径 10 尺、中心 `(7,5)` 为样本：点中心集合是 5×5 = 25 格；`Sphere` 模板 13 格、`Cylinder` 模板 13 格、`Cube` 模板 4 格（含原点 2×2），`Emanation` 在 xy 视图上与 `Sphere` 同为 13 格。两侧各自口径：瞬时区域沿用 `Space::area_positions` 的半径近似，zone 钩子按 `area_cells` 的形状模板 + 锚点格判定。本次不为了让二者一致而修改任一侧。

**“每回合每个生物至多一次”。** 规则文本的口径是“a creature makes this save only once per turn”。实现用 `ActiveZone.fired[name] = (state.round, state.turn)`：同一 `(round, turn)` 内重复触发直接跳过；下一次任何生物的新回合都会得到新的 `turn` 值。`state.turn` 在 `next_turn` 中先更新再调 `start_turn`（`turns.rs:147`），因此回合开始/结束与移动触发共享同一键。

**触发顺序。** 同一时刻多个 zone：按 `ActiveZone.id` 升序；同一 zone 内按 `on_appear` → `on_enter` → `on_move` → `on_turn_start` → `on_turn_end`；跨区域的同一步里 **`on_leave` 先结算**（修订，B2a-2b）：移动者离开的区域先触发 `on_leave`，然后才是它进入或穿过的区域的 `on_enter` / `on_move`——它这一步结束时已经不在原区域里，原区域带来的条件要先解除（例如被推出束缚区域后直接进入另一个要求 DEX 豁免的区域，那次豁免不再带着束缚的劣势）。`on_leave` 不掷骰，所以不改变骰值序列。这个顺序是契约的一部分，因为每个 `Save` 都会消耗 d20；不稳定会让 `--seed` 重放失败。

**DC 定格。** `ActiveZone.dc` 在创建时由 `score_context(caster)` 的 `spell_dc` 写入（`engine/helpers.rs`）。触发时 `EffectContext` 增加 `dc_override: Option<i32>`；两个豁免 DC 求值点（`apply_save_effect` 与 `ApplyCondition.save_ends.dc`）都优先使用它（修订）。这样同一个区域在施法者被 `bane`/`bless` 影响后仍使用原 DC。

**创建钩子拿得到的数据（修订）。** 插入点在 `use_resolved_ability` 结尾：`apply_effects` 的 match 之后、`fire_ends_on(OwnSpell)` 与 `run_ready_triggers` 之前。那里 `slot_level` 仍可用，但 `effect_source` 已被 move 进各效果分支，需要在构造 `EffectContext` 之前留一份副本，`create_zone` 才能拿到 `cast_level`、DC 与专注标记。被 Counterspell 反制的施法在更早处已经返回，不会走到这里。

**as-built 注（B2a-2b，2026-12-07）。**

- **`on_leave` 的结算。** `zones::fire_on_leave` 用固定的 `seeded_rng(0)` 替身：`on_leave` 只接受 `remove_condition` 与 `note`（`content check` 报 error），本身不掷骰，所以不消耗也不改变 `--seed` 的骰值序列。它不写 `fired`，同一回合离开两次就触发两次。
- **不处理的位置变化。** 传送等不经过移动入口的位置变化不补发 `on_leave`，也不为「同一步里被钩子从落点挪走」补发——与上面「`on_move` 累计」里的提前返回是同一条规则。移动者离开的区域在同一段 `fire_move` 里先于它进入 / 穿过的区域结算（预扫描按 `id` 升序，见「触发顺序」）。
- **`end_concentration_zones` 不回调 `remove_zone`。** 它本来就在 `break_concentration` 里运行，回调会互相递归；它只在自己移除每个区域之前对当前成员触发 `on_leave`，日志仍带 `(concentration ended)`。
- **移除与专注。** `zones::remove_zone` 是持续时间到期、未锚定崩塌与 `zone remove`（B2a-4a）的统一入口：先对当前成员触发 `on_leave`，再移除并写 `ZONE EXPIRED: {id} ({ability}) ({reason})`，随后仅当该区域正是其来源当前的专注来源（`state.concentration[来源名].ability == zone.ability`）时结束该来源的专注。到期集合先收集再逐个移除，因为 `remove_zone` 可能经 `break_concentration` 改动 `state.zones`。
- **触发失败留痕。** `start_turn`、两个到期函数与 `end_concentration_zones` 在区域触发 / 移除返回 `Err` 时写 `ZONE TRIGGER ERROR: {error}`；`start_turn` 仍返回 `bool`，命令本身照常成功。成员判定或某个成员的 `on_leave` 失败不阻止移除：`remove_zone` 记录错误后照常移除、写 `ZONE EXPIRED` 并执行专注规则（`end_concentration_zones` 行为相同）。
- **`remove_condition` 不按来源过滤（已知近似）。** `Effect::RemoveCondition` 的 `from` 只选「谁的条件」（目标 / 自己），不区分施加者：`on_leave` 会移除目标身上同名的全部条件，不管是谁施加的（`engine/effects.rs` → `remove_condition_from`）。Web 数据（B2b-3）要把这一点考虑进去。

**as-built 注（B2a-4a，2026-12-07）。**

- **区域投影。** `engine/zones.rs::ZoneStatus` 同时是 `status --json` 的 `zones[]` 与 `zone list --json` 的元素，结构体的声明顺序与 §11.5 一致；实际 JSON 的键按字母序输出，消费者不要依赖键序。`zone_status(state)` 按 `id` 升序；`zone_status_line` 是 `status` 文本末尾区域行与 `zone list` 文本共用的唯一格式化函数。`origin`：`ZoneOrigin::Caster` 写施法者名；`Fixed` 的 `Position::Cell` 写 `(x,y)`、`Position::Zone` 写区域名。`facing` 只在能保存朝向的形状（cone / line / cube 与 `Wall`）上取 `ZoneOrigin::Fixed.facing`，其余为 `null`；它来自创建时的 `engine/abilities.rs::zone_area_facing`。文本里的标签小写、下划线换空格；JSON 原样保留数据的 snake_case。
- **遮蔽的做法。** `status` 文本逐行过 `PlayerMask::line`，区域行不需要额外代码；`status --json` 的 `zones[].origin` 只在原点是 `Caster` 时与 `combatants[].name` 用同一组 `replacements`（`player.rs::mask_zone_origins`），`Fixed` 原点原样保留。`zone list --json` 是**单独分支**（全局 `--json` 对不少命令静默忽略），按数组输出、没有区域时输出 `[]`；`status --json` 的 `zones` 为空时省略，旧消费者不受影响。
- **`--exempt` 的校验位置。** `cast` 经 `ZoneCastOptions { exempt }` 结构体一路传到 `engine/abilities.rs::use_ability_with_manual_confirmation`；拿到 `resolved` 之后、调用 `use_resolved_ability`（扣槽位 / 动作）之前，`resolve_exempt` 校验：能力没有 `zone` 时报错；每个名字必须能用 `find_index` 解析，否则报错并带上原名；重复名去重后存规范名。`--exempt` 只写进 `zones::create_zone` 的 `ActiveZone.immune`，`Ability.effects` 的瞬时结算照常。`use` 不接受它（传 `ZoneCastOptions::default()`）。`CastRequest.exempt` 带 `#[serde(default)]`，旧的待决反应 JSON 照常解析。

**as-built 注（B2a-2c，2026-12-07）。**

- **helper 与判定。** `engine/abilities.rs` 的私有 `has_automated_effects(ability)` 与 `check_manual_spell_cast` 相邻：`Ability.effects` 或 `zone.triggers` 的 `on_appear` / `on_enter` / `on_move.effects` / `on_turn_start` / `on_turn_end` 里有一个非 `Note` 效果就算「引擎结算了什么」。只看每个列表的顶层元素，不递归进 `on_fail` 之类的嵌套列表；`on_leave` 不计入（只会是 `remove_condition` / `note`）。判定因此是 `plan_has_manual_followup || (spell && !has_automated_effects(ability) && (ability.manual.is_some() || notes_only))`；`spell` 与 `notes_only` 的定义不变。
- **调用点不变。** `use_resolved_ability`（`cast` / `use`）与 `engine/ready.rs::ready_with_manual_confirmation`（`ready --ability`）各自把结果传回，行为自然跟随。长施法的 `engine/concentration.rs::finish_long_cast_with_rng` 的无条件确认未动。
- **受影响的 11 个既有条目。** 真实内容测试（`tests/manual_gate.rs`，Z-50）实测这 11 个「有自动效果 + `manual`」条目（清单见 §11.5）经服务层 `confirm_manual: Some(false)` 与不带旗标的 CLI 都不再要求确认，日志仍写 `MANUAL: …`。只含 `Note` 的 `false-life`、没有自动效果却带 `manual` 的合成条目、升环没有骰表的合成条目仍被拒且零副作用。`prayer-of-healing`（10 分钟）与 `regenerate`（1 分钟）走不到 `cast` 入口，只做数据层断言（非 `Note` 效果 + `manual` 均存在）。

### 11.5 CLI、玩家窗口与重放/续档（D-B11、D-B13）

**命令面（修订，2026-12-07：原 B2a-4 拆成 B2a-4a / B2a-4b，另加内核补丁 B2a-2b，分包见 §11.7）。** 新增：

- `combat-sim zone list [--json]`（B2a-4a）：只读，门分类 `combat-sim:status`。文本一行一个区域，与 `status` 文本末尾的区域行共用同一个格式化函数，按 `id` 排序：

  ```text
  Zone spirit-guardians-3: spirit-guardians (emanation 15 ft) at sera — 8r [speed halved]
  Zone wall-of-fire-1: wall-of-fire (line 60 ft) at (4,2) — 9r [fire] side: near | manual: ...
  ```

  - `id` 是 `next_zone_id` 生成的 `<ability>-<round>`（同一轮冲突时加 `-2`、`-3`……），不是 `zone-7` 这类序号。
  - `origin`：随施法者 → 施法者名；固定原点 → `(x,y)`，区域图场景写区域名；形状带朝向（cone / line / cube，以及任何 `Wall`，修订）时追加 `facing <方向>`，其余形状省略。
  - `shape` 取 `sphere` / `emanation` / `cylinder` / `cube` / `cone` / `line`；`size` 对 `Area` 是 `size_ft`，对 `Wall` 是 `length_ft`。
  - `remaining_rounds` 为 `Some(n)` 时写 `— {n}r`，`None` 时省略这一段。`tags` 非空时写 `[a, b]`（小写、空格代替下划线）；`side` 为 `Some` 时追加 ` side: near|far`；`manual` 非空时追加 ` | manual: {text}`（修订：文本行始终保持**单行**，`manual` 里的换行与连续空白折叠为一个空格；JSON 的 `manual` 原样输出）。
  - `--json` **单独分支**（`--json` 对 `cast` / `use` 不生效；写法沿用 `serde_json::to_string_pretty` 后 `println!`），输出数组，没有区域时输出 `[]`。元素字段固定（修订：结构体的声明顺序如下，实际 JSON 的键按字母序输出——crate 未启用 `preserve_order`，与现有 `status --json` 一致；消费者不要依赖键序）：

    ```json
    {"id": "spirit-guardians-3", "ability": "spirit-guardians", "shape": "emanation",
     "size_ft": 15, "ring": false, "origin": "sera", "facing": null,
     "remaining_rounds": 8, "side": null, "tags": ["speed_halved"],
     "concentration": true, "manual": null}
    ```

  - 不输出 DC（与 `hide_dc` 无关）。`--player` 时 `origin` 是施法者的那个值要过 `PlayerMask`（见下文 `status --json`）。
- `combat-sim zone remove <id>`（B2a-4a）：DM 覆盖，不查回合、不花动作；门分类 `combat-sim:state-write`，经 `run_state_command` 持锁落盘。经 `zones::remove_zone` 移除，日志 `ZONE EXPIRED: {id} ({ability}) (removed)`；未知 `id` 报 `unknown zone \`{id}\`; run \`zone list\``，退出 1，零副作用。该区域若是其来源的专注来源，专注一并结束（DEC-B2-18）。
- `combat-sim zone move <id> <x,y|creature|zone> [--force]`（B2a-4b）：`<id>` 取自 `zone list`；目的地复用 `resolve_area_center`（`engine/ready.rs`），接受 `x,y`、**场景**区域名、生物名——区域 `id` 与场景区域名是两个命名空间。执行者是区域的 `source`。**全部校验通过才支付动作**，任何一步失败都零副作用，次序固定：`id` 存在 → 不是 `follow_caster` 区域（它随施法者移动）→ 能力的 `zone.move` 存在 → `source` 能解析为可行动的生物（`ensure_can_act`；没有来源时提示改用 `zone remove`）→ **不是创建当回合**（修订，DEC-B2-21：`state.round == zone.created_round` 时拒绝，报 `` `{id}` was created this round; move it on a later turn of {source} ``；两版 Moonbeam 原文都是「施放之后的回合」，`--force` **不**放行这一条）→ 目的地与当前原点不同 → 距离 ≤ `max_ft`（`state.space().distance`：网格是切比雪夫步数 × 格长，区域图是图距离；超出时两个数都报出来）→ 回合门（不是 `source` 的回合时，无 `--force` 拒绝，文案沿用 `force_or_deny`；`--force` **只**放行这一条并写 WARNING）→ 支付 `ZoneMove.activation`。然后原点改为 `Fixed { position: 目的地, facing: 不变 }`，日志 `ZONE MOVED: {id} ({ability}) to {label} ({n} ft)`；对「移动前在、移动后不在」的生物触发 `on_leave`；数据的 `enter_on_moved_into` 为 `true` 时，再对「移动前不在、移动后在」的生物触发 `on_enter`（修订，DEC-B2-22；为 `false` 时被新盖住的生物不触发）。这一段与跟随型 emanation 的扫掠共用同一个实现。不引发借机攻击、不打断专注。
- `combat-sim cast ... --exempt <name>`（可重复；B2a-4a）：写入 `ActiveZone.immune`。贯通点比初稿的「五处」多（修订）：`cli.rs::Command::Cast` → `cli/game.rs` 的请求映射 → `service/combat.rs::CastRequest`（含 `to_command_json`）→ `run_cast` 构造的 `UseOptions` → `engine.rs::UseOptions`（生产代码的完整字面量有两处：`service/combat.rs` 与 `cli/game.rs::Command::Use` 分支，后者传空）→ `engine/abilities.rs::use_ability_with_manual_confirmation` → `CastParams` → `use_resolved_ability` → `zones::create_zone`；外加 `tests/service_api.rs` 的请求 JSON 等价测试。`CastRequest` 的新字段必须 `#[serde(default)]`：待决反应的 JSON 用 serde 反序列化 `CastRequest`，旧的待决文件没有这个字段。校验在**扣槽位之前**：能力没有 `zone` 时报错；每个名字必须解析为遭遇中的战斗者；重复名字去重。`--exempt` 只影响区域，不影响 `Ability.effects` 的瞬时结算；`use` 命令不接受它。负例见 Z-43。
- `combat-sim zone escape <id> <creature> [--force]`（B2a-4b）：数据是 `ZoneSpec.escape`（§11.3）。校验全部通过才支付动作：`id` 存在且能力的 `zone.escape` 存在 → 生物带有 `escape.condition`（**不要求**它仍是区域成员）→ `ensure_can_act` → `zone.dc` 有记录 → 回合门（同 `zone move`）→ 支付 `escape.activation`。结算不是「对抗任意 DC 的检定」公开入口（没有这样的入口：`apply_check_effect` 是 `pub(super)`，`engine::check` 只返回 `Result<()>`），而是在 `engine/zones.rs` 内构造 `Effect::Check`（`who: Actor`、`dc` 为占位、`on_success: [RemoveCondition]`、`on_fail: []`）配 `EffectContext { actor: 生物, target: 生物, dc_override: zone.dc }` 交给 `apply_effects`；`apply_check_effect` 优先用 `dc_override`。日志沿用既有 `Check` 格式（`{name} Athletics check: ... vs DC .. PASS`）。成功不写 `fired`；失败时动作已消耗；`--seed` 重放逐字一致。
- `combat-sim cast ... --unanchored`（B2a-4b）：DM / 施法者声明该区域没有锚定在固体之间、也没有铺在地面 / 墙 / 顶上。只对带 `zone` 的能力接受，否则报错。`create_zone` 写 `anchored = !unanchored`；未锚定时 `remaining_rounds = Some(1)`（覆盖持续时间），创建日志追加 `(unanchored: collapses at the start of {caster}'s next turn)`，到期日志带 `(collapsed: not anchored)`。

新命令都要在 `cli/locks.rs::gate_entry`（穷尽 `match`）归类：`zone list` 归 `combat-sim:status`，其余归 `combat-sim:state-write`，不新增 advancement-lock 登记行。

**`status` 文本。** `engine/status.rs::status_lines` 在角色行之后追加与 `zone list` 同款的区域行（同一个格式化函数），照常逐行过 `mask.line`，文本模式不需要额外的遮蔽代码：

```text
Zone spirit-guardians-3: spirit-guardians (emanation 15 ft) at sera — 8r [speed halved]
Zone wall-of-fire-1: wall-of-fire (line 60 ft) at (4,2) — 9r [fire] side: near
```

**`status --json`（B2a-4a）。** `service/status.rs::StatusOutput` 加 `#[serde(skip_serializing_if = "Vec::is_empty")] zones: Vec<ZoneStatus>`，元素形状同 `zone list --json`：

```json
"zones": [
  {"id": "spirit-guardians-3", "ability": "spirit-guardians", "shape": "emanation",
   "size_ft": 15, "ring": false, "origin": "sera", "facing": null,
   "remaining_rounds": 8, "side": null, "tags": ["speed_halved"],
   "concentration": true, "manual": null}
]
```

`zones` 为空时省略，旧 JSON 消费者不受影响。`tests/service_api.rs::player_projection_and_response_fields_are_explicit` 把顶层键限制为白名单，要同步加入 `zones`。**`--player`（修订）**：`player.rs::mask_status_json` 只替换 `active` 与 `combatants[].name`，新增的 `zones[].origin` 是施法者名时不会被它覆盖，要显式过一遍 `PlayerMask`。用例 Z-19、Z-45。

**玩家窗口。** 区域不引入 `pending_command`，不使用 schema 2。玩家自己的区域施法仍是普通 `cast`；进入区域、回合开始/结束的豁免由引擎自动掷骰并写日志。若某条子句无法自动化（变形、伪装、燃烧），`manual` 字段随 `status` 展示，DM 用 `Note` 结算。

**手动结算闸门（修订，2026-12-07，DEC-B2-20，内核补丁 B2a-2c）。** `cast` / `use` / `ready --ability` 在法术「需要手动结算」时要求 `--confirm-manual`。既有的判定是 `engine/abilities.rs::check_manual_spell_cast`：`plan_has_manual_followup`（升环没有骰表），或者 `manual` 有值，或者 `effects` 非空且全是 `Note`。后两条只看 `Ability.effects`，有两处与区域数据不符：

1. 区域法术的自动化部分全在 `zone.triggers`，`effects` 按设计留空或只放 `Note`——按既有判定会被当成「只有 Note」。
2. `manual` 有值就要求确认，哪怕法术的主要效果已经全自动。已用真实 2024 内容实测：`cast <who> fireball <目标>` 不带 `--confirm-manual` 被拒（`` `Fireball` needs manual settlement ``），因为该条目同时带有 `manual` 文本；玩家文档 `LetsPlay/docs/spellcasting.md` 的示例 `cast Lila fireball "Guard 1"` 因此与实际行为不符。

修订后的口径：**法术只在引擎什么也不结算时才要求确认**。令「有自动效果」= `Ability.effects` 里有一个非 `Note` 的效果，或者 `zone.triggers` 的 `on_appear` / `on_enter` / `on_move.effects` / `on_turn_start` / `on_turn_end` 里有一个非 `Note` 的效果（`on_leave` 只可能是 `remove_condition` / `note`，不计入）。于是：

| 法术形态 | 是否要求 `--confirm-manual` |
|----------|------------------------------|
| 升环没有骰表（`plan_has_manual_followup`） | 要求（不变） |
| 没有自动效果，`effects` 非空且全是 `Note` | 要求（不变） |
| 没有自动效果，`manual` 有值 | 要求（不变） |
| 有自动效果（瞬时或区域触发），`manual` 有值 | **不要求**（修订）；施放时照常写 `MANUAL: …` 日志，区域把它带进 `ActiveZone.manual` 随 `status` 展示 |
| 有自动效果，`effects` 另含 `Note` | 不要求（不变） |

- 这不是新增开关：数据不需要为区域法术写任何额外字段，B2b 五个法术照设计保留一段自拟的 `manual` 短句（只写确实没有自动化的子句），施放时不再需要 `--confirm-manual`。
- 既有内容里「有自动效果 + `manual`」的条目共 11 个，修订后都不再要求确认：2014 `sanctuary`、`heal`、`mass-cure-wounds`、`mass-heal`、`prayer-of-healing`、`regenerate`；2024 `sanctuary`、`burning-hands`、`fireball`、`lightning-bolt`、`thunderwave`。它们都至少有一个自动结算的效果，`MANUAL: …` 日志照常提示 DM 处理剩余子句。B2a-2c 用真实内容测试把这 11 个逐个钉住，并在 PR 说明与更新说明里列出。
- 只含 `Note` 的法术（如 `false-life`）与没有自动效果的手动法术行为不变；53-EU 的闸门场景用的就是 `false-life`，不受影响。
- 库调用与待决命令（`manual_confirmation` 为 `None`）本来就不经过这道闸门，不变。`MANUAL CONFIRMED:` 只在确实要求确认时输出。
- 范围：只改 `check_manual_spell_cast`（`use_resolved_ability` 与 `engine/ready.rs` 的准备动作两处调用）。长施法的 `long-cast finish` 另有一道**无条件**的确认（`engine/concentration.rs::finish_long_cast_with_rng`，D-11），不在本修订范围内，保持不变。
- **测试口径**：闸门只在 `manual_confirmation` 为 `Some(..)` 时求值，CLI 不带旗标时传的是 `Some(false)`。所以 Z-50 的断言必须走会传 `Some(false)` 的路径（CLI 进程，或服务层请求里显式写 `confirm_manual: Some(false)`）；传 `None` 的库调用不经过闸门，不能作为证据。

**重放与续档。** 区域只在 `*.state.json`；`zone id`、`fired`、`remaining_rounds`、`origin` 全部随状态持久化。重新加载后 `space_cache` 重建，`origin` 为 `Caster(name)` 时按名字惰性解析；为 `Fixed` 时直接用坐标。触发顺序固定 + `--seed` 可复现。`party sync` 不同步区域（D-B13）：队伍状态只写角色卡与资源，区域属于遭遇。

**旧二进制兼容（D-B14 的事实修正）。** `EncounterState` 有 `#[serde(flatten)] extra: BTreeMap<String, serde_json::Value>`（`state.rs`，`EncounterState.extra`），没有 `deny_unknown_fields`。因此**旧二进制读到带 `zones` 的新状态不会拒绝**：`zones` 会落进 `extra`，被原样保留但在旧引擎里完全不生效（不触发、不倒计时、`status` 不显示）。这与 D-B14 的“拒绝”前提不一致，必须在 §11.8 DEC-B2-10 与更新说明里如实写出；在此之前不要把 `zones` 描述成“旧二进制会拒绝”。

### 11.6 合成场景矩阵（后续直接转成契约测试）

全部合成内容；每个场景同时跑 `5e-srd` 与 `5.5e-srd`（2014/2024），除非注明。

| ID | 场景 | 期望 |
|----|------|------|
| Z-1 | 施放 `test-aura`（emanation 15，跟随施法者） | 创建 1 个 zone；`on_appear` 对区域内其他生物触发；施法者不在区域内；状态写入 `zones` |
| Z-2 | 敌人移动到 zone 内 | `on_enter` 触发一次；离开再进入同一回合不再触发（`fired`） |
| Z-3 | 敌人在 zone 内开始回合 | `on_turn_start` 触发一次；同一回合内再移动不重复 |
| Z-4 | 敌人在 zone 内结束回合 | `on_turn_end` 触发一次（2024 数据）；2014 数据为空时不触发 |
| Z-5 | 施法者移动，emanation 跟随 | 区域原点更新；新进入者触发 `on_enter`，离开者不再受影响。修订（DEC-B2-22）：扫入触发 `on_enter` 的前提是数据的 `enter_on_moved_into: true`，合成夹具 `test-follow-aura` 自第三次修订起带该字段；不带时被扫入的生物不触发，见 Z-52 |
| Z-6 | `zone move` 60 尺内 | 支付 `ZoneMove.activation`；区域移到目标点；被扫过的生物触发“区域移入其空间”（修订：仅当 `enter_on_moved_into: true`，DEC-B2-22） |
| Z-7 | `zone move` 超过 `max_ft` | 拒绝；零消耗；区域不动 |
| Z-8 | 持续时间 1 分钟，施法者回合推进 10 轮 | 第 10 个施法者回合开始时移除；写 `ZONE EXPIRED` 日志 |
| Z-9 | 施法者专注被打断 | 该施法者的专注 zone 全部移除；非专注 zone 保留 |
| Z-10 | 施法者死亡 / 0 HP | `on_death` → `break_concentration` → 专注 zone 移除 |
| Z-11 | 施法者被 `bane` 影响后，区域仍存在 | 触发豁免仍用创建时定格的 `ActiveZone.dc`，不随当前 `spell_dc` 变化 |
| Z-12 | 目标在 `DifficultTerrain` zone 内移动 | 步进成本翻倍；飞行不受影响；日志显示困难地形 |
| Z-13 | 目标在 `SpeedHalved` zone 内开始回合 | `effective_speed` 返回一半；剩余移动截到新上限 |
| Z-14 | 目标在 `LightlyObscured` zone 内 | **延后到 B2a-5（修订）**：`obscurement_at` 与 `can_see` 在 `Grid` 场景要先改为看格子；接入之前 `content check` 拒绝遮蔽标签 |
| Z-15 | 纯区域图场景（`SceneMode::Zones`）创建 sphere | 按半径近似；写 `zone scene cannot express ...` 日志；成员判定仍可复现 |
| Z-16 | 旧网格（`Position::Cell`，无 `SpatialState`）创建 cube/cone | 合成一格 pose；按模板取成员；结果与 #484 的瞬时区域一致 |
| Z-17 | 载入没有 `zones` 的旧状态 | 正常加载；`zones` 为空；行为逐字与今天一致 |
| Z-18 | 新状态被旧二进制读取（人工验证） | 不拒绝；`zones` 落在 `extra`、被忽略、写入后原样保留；不得宣称“拒绝”（DEC-B2-10）。已用 `v1.9.1` 发布包验证 |
| Z-19 | `status` 文本与 `status --json` | 文本行与 JSON 的 id/形状/剩余回合/标签一致；空时省略 |
| Z-20 | 同一 `--seed` 重放同一命令 | 触发顺序、骰值、日志逐字一致 |
| Z-21 | Web：进入/开始回合、挣脱、未锚定 | DEX 豁免失败被束缚；`zone escape` 成功后移除；未锚定在施法者下回合开始消失。**修订（2026-12-07）**：本行的真实 Web 数据断言属于 B2b-3；入口本身（挣脱、未锚定）在 B2a-4b 用合成数据覆盖，见 Z-47、Z-48 |
| Z-22 | Spike Growth：每移动 5 尺 | 按实际位移结算整数个 5 尺；`on_enter` 不重复收“每 5 尺” |
| Z-23 | Wall of Fire：出现、选定侧、另一侧；基础 4 环 vs 升环 5 环 | `on_appear` 全员 DEX；选定侧在 `on_turn_end` 受伤；另一侧不受伤；**升环断言：三处伤害实例（出现、墙内/首次进入、选定侧 10 尺内回合结束）都从 5d8 变为 6d8** |
| Z-24 | Moonbeam：2014 vs 2024 触发差异 | 2024 多 `on_appear` 与 `on_turn_end`；2014 没有；两版数据不同、引擎同一条路径 |
| Z-25 | 区域内同时有 `immune` 生物 | 该生物不触发任何 `Save`/`Damage`；日志不出现其名字。`immune` 由 `cast --exempt` 写入（B2a-4a，负例见 Z-43） |
| Z-26 | 速度 60 的生物在移动中途进入并穿过 `SpeedHalved` 区域（修订，DEC-B2-6） | 进入时 `speed_left` 减去 30（最低 0）并写日志；离开全部减速区域时加回 30；回合开始就在区域内时 `effective_speed` 为 30；条件减半与区域减半合计只减半一次 |
| Z-27 | 生物坠落到区域内（修订，DEC-B2-13） | 落地后触发一次 `on_enter`；不计 `on_move`；起飞 / 改高度不触发 |
| Z-28 | 飞行生物位于 `Wall` 区域上方（修订，U-B2-1） | 占用高度低于 `height_ft` → 在区域内；高于 `height_ft` → 不在区域内；`content check` 拒绝没有 `height_ft` 的 `line`，也拒绝带 `height_ft` 的其它形状 |
| Z-29 | 遗留网格（无 `cell_height_ft` / 无 pose）场景：进入 `on_enter` 一次、同回合再进入不重复、下回合重新触发；区域内 3 格花费 30 尺并写困难地形提示；场景困难地形与区域困难地形重叠的格子只花 10 尺（不是 15） | 与空间路径同一触发口径；困难地形提示行 `moves through difficult terrain (+N ft)` 只在遗留路径出现 |
| Z-30 | 纯区域图（`SceneMode::Zones`）固定原点 sphere：从半径外区域移动进原点区域 | `on_enter` 一次；区域困难地形让这条边花费翻倍；`on_move` 按边距离结算（15 尺 = 3 次），不按翻倍后的花费 |
| Z-31 | 遗留网格 cube 的成员（Z-16 修订） | 场景不带 `cell_height_ft`；`zone_members_by_id` 走遗留分支，合成一格 pose，按模板取成员 |
| Z-32 | 旧版强制移动（`apply_forced_move` 遗留循环）推进 / 推过区域 | 旧网格与区域图都会触发 `on_enter`；`on_move` 按格长或边距离每 5 尺结算；目标死亡 / 0 HP 或被挪走后停止后续步 |
| Z-33 | 空间路径进入 `SpeedHalved` 区域后按剩余预算截停（Z-26 细化） | 速度 60 穿过半径 20 尺减速球：进入先扣 30，之后只能再走 10 尺，停在最后付得起的格子；`speed_left` 为 0 且不为负；写停止日志 |
| Z-34 | 区域 `on_enter` 使移动者 `SpeedZero` / `Incapacitated`；以及移动开始前已带 `SpeedZero` / `Incapacitated` 或速度为 0 | 移动中：完成进入该步后立即停止；旧网格与空间路径各一例。出发前：`move` 直接 `bail!`，位置、`speed_left` 与日志均不变（零副作用）；旧网格与空间各一例 |
| Z-35 | 巨型生物移动使身体压入固定球体 | 启用空间查询的网格场景里，移动钩子按足迹 × 垂直带判定，`on_enter` 触发一次（与回合钩子一致） |
| Z-36 | 悬停生物位于球心正上方、仍在球体高度范围内（含 z=4 与 `cell_height_ft: 15` / z=10 两个回归） | 回合钩子判定在区域内（`on_turn_start` 触发）；落地时移动钩子认定「本来就在区域内」，不再触发 `on_enter`。z=10、半径 10 的球体中心上方正是旧高度带口径会误判 `was_in = false` 的位置 |
| Z-37 | 空间强制移动 / `on_move` 连续结算遇到致死或挪离 | 区域 `on_enter` 把被推者打到 0 HP 后停止后续强制步；一次 15 尺区域移动的致死 `on_move` 结算后停止余下次数（余数保留） |
| Z-38 | `follow_caster: true` 配 cube / cone / line | `content check` 报 error（`ZoneOrigin::Caster` 不保存朝向）；sphere / emanation / cylinder 通过 |
| Z-39 | 专注区域持续时间到期（修订，B2a-2b，DEC-B2-18） | 到期那一轮：`state.concentration` 不再含该施法者、`concentrating` 条件消失，日志依次出现 `ZONE EXPIRED: {id} ({ability}) (duration)` 与 `{caster}'s concentration ends`；到期前的每一轮都不结束专注；非专注区域到期不影响专注；来源不在场的区域到期时没有专注可结束 |
| Z-40 | `on_leave`（修订，B2a-2b，DEC-B2-15） | 带 `on_leave: [remove_condition]` 的区域，五种离开途径下该生物的条件都消失：自己走出、被强制推出、跟随型 emanation 被施法者带走、区域到期、专注被打断。同一回合离开两次触发两次（不受 `fired` 约束）；一直留在区域内的生物不触发；同一步里离开 A、进入 B 时，日志里 A 的 `on_leave` 先于 B 的 `on_enter` |
| Z-41 | `on_leave` 只接受确定性效果（修订） | `content check` 对 `on_leave` 里的 `save` / `damage` / `check` 报 error；`remove_condition` 与 `note` 通过；不带 `on_leave` 的旧内容照常加载 |
| Z-42 | 触发失败留痕（修订，B2a-2b） | `start_turn` 不返回错误：`on_turn_start` 结算失败时，日志出现 `ZONE TRIGGER ERROR: ...`，命令本身照常成功；同一次调用里排在后面的区域不再触发（既有 `?` 提前返回不变） |
| Z-43 | `cast --exempt` 的负例（B2a-4a） | 能力没有 `zone` 时报错；名字解析不到战斗者时报错；都在扣槽位之前失败且零副作用；重复名字只存一次；`--exempt` 不影响 `Ability.effects` 的瞬时结算；旧的待决反应 JSON（没有该字段）照常解析 |
| Z-44 | `zone remove`（B2a-4a） | 未知 `id` 退出 1、零副作用、提示运行 `zone list`；移除写 `(removed)` 日志，当前成员的 `on_leave` 生效；专注区域被移除时该施法者的专注结束，非专注区域被移除不影响专注 |
| Z-45 | `zone list` 与 `status` 的投影（B2a-4a） | 文本行、`zone list --json`、`status --json` 的 `zones` 三处的 `id` / 形状 / 剩余回合 / 标签一致，排序相同；没有区域时文本无区域行、JSON 省略 `zones`、`zone list --json` 输出 `[]`；`--player` 下 `zones[].origin` 的施法者名与 `combatants[].name` 被替换成同一个化名；输出里没有 DC |
| Z-46 | `zone move` 的校验次序（B2a-4b） | 随施法者区域、不可移动区域、没有来源、目的地与原点相同、超距、非本回合且无 `--force`、动作不足——逐项拒绝且零副作用（位置、动作、日志都不变）；全部通过才支付动作并移动原点；`--force` 只放行回合门并写 WARNING |
| Z-47 | `cast --unanchored`（B2a-4b，DEC-B2-17） | `remaining_rounds` 变为 1、`anchored` 为 `false`，创建日志带 `(unanchored: ...)`；施法者下回合开始时移除，日志带 `(collapsed: not anchored)`；对没有 `zone` 的能力报错且零副作用；不加 `--unanchored` 时 `anchored` 仍为 `true` |
| Z-48 | `zone escape`（B2a-4b，DEC-B2-16） | 合成区域 `escape: {condition, skill 或 ability, activation}`：检定成功移除条件、失败保留，两次都支付动作；生物没有该条件、区域没有 `escape`、区域没有 DC 时拒绝且零副作用；`content check` 要求 `skill` 与 `ability` 恰好一个；同一 `--seed` 重放逐字一致 |
| Z-49 | AI 同分时优先安全格（B2a-4b，DEC-B2-19） | 候选终点的主分数相同时取区域威胁小的格；没有安全格时仍选原来的最优格；没有区域时既有 AI 用例逐字不变 |
| Z-50 | 手动结算闸门只看「引擎是否结算了什么」（修订，2026-12-07，B2a-2c，DEC-B2-20） | 合成法术：`effects: []` + 区域触发里有豁免 + `manual` 有值 → `cast` / `use` 不带 `--confirm-manual` 成功，日志有 `MANUAL:`、没有 `MANUAL CONFIRMED:`，`ActiveZone.manual` 带该文本；`effects` 只含 `Note` 的区域法术同理。反例不变：`effects` 只含 `Note` 且没有区域、`effects: []` + `manual` 且没有区域、升环没有骰表，三者不带旗标仍被拒且零副作用；带上旗标照常成功并输出 `MANUAL CONFIRMED:`。真实内容：§11.5 列出的 11 个「有自动效果 + `manual`」条目两版逐个施放，不带旗标成功；`false-life` 仍被拒。断言走 CLI 进程或服务层的 `confirm_manual: Some(false)`（传 `None` 不经过闸门） |
| Z-51 | `zone move` 在创建当回合被拒（修订，B2a-4b，DEC-B2-21） | 施放 `zone.move` 区域的同一回合内 `zone move` → 非零退出、状态文件字节不变、输出里没有 `ZONE MOVED`，文案含 `was created this round`；带 `--force` 同样被拒；下一轮来源的回合里成功 |
| Z-52 | `enter_on_moved_into`（修订，B2a-4b，DEC-B2-22） | 同一个带 `on_enter` / `on_leave` 的区域两种数据各跑一遍：字段缺省时，`zone move` 把区域移到生物身上、以及施法者带着 emanation 压到生物身上，都不触发 `on_enter`（该生物在自己的回合开始 / 结束时照常触发），离开覆盖的生物照常触发 `on_leave`；字段为 `true` 时两种扫掠都触发 `on_enter` 一次，同回合再扫不重复（`fired`）。`content check` 对 `enter_on_moved_into: true` 而 `on_enter` 为空报 error；不带该字段的旧内容照常加载 |

### 11.7 实现分包（B2a 内核 → B2b 数据 → AI 最小项）与门禁

**实现进度（2026-12-07 更新）**：B2a-1（`ActiveZone` / `ZoneSpec` / `ZoneGeometry`、`EncounterState.zones` + 手写 `PartialEq`、旧状态兼容与 `content check` 规则）、B2a-2（`create_zone`、`on_appear`、`on_turn_start` / `on_turn_end`、持续时间到期、专注清理与 `dc_override` 两个求值点）、B2a-3（`on_enter` / `on_move` 移动与强制移动钩子、坠落落地、困难地形、速度减半与墙体高度判定，PR #503）、B2a-2b（统一移除入口 `zones::remove_zone`、`on_leave` 触发、触发失败留痕）、B2a-4a（`zone list` / `zone remove`、`status` 文本 / JSON 区域投影与 `cast --exempt`）与 B2a-2c（手动结算闸门只看「引擎是否结算了什么」）已完成。B2a-4b、B2a-5 与 B2b 待实现。

| 任务 | 单一目标 | 依赖 | 主要允许路径 | 关键正负用例 |
|------|----------|------|--------------|--------------|
| B2a-1 | `ActiveZone` / `ZoneSpec` / `ZoneGeometry` / `zones` 字段 + 手写 `PartialEq` + 旧状态兼容 + `content check` 规则 | 无 | `state.rs`、`content/{schema,check}.rs`、`tools/combat-sim/tests/`（新测试文件） | Z-17；旧状态 round-trip 字节不变；带值 round-trip 且参与 `PartialEq`；非法几何 / `follow_caster` / `height_ft` / 遮蔽标签各一例 error |
| B2a-2 | 创建与静态触发：`create_zone`、`on_appear`、`on_turn_start` / `on_turn_end`、持续时间、专注清理、DC 定格（两个求值点） | B2a-1 | `engine/{abilities,effects,turns,concentration}.rs`、`engine/zones.rs` | Z-1、Z-3、Z-4、Z-8、Z-9、Z-10、Z-11、Z-20、Z-24（合成数据）、Z-25 |
| B2a-3 | 移动钩子：`on_enter` / `on_move`、坠落落地、困难地形、速度减半 | B2a-2 | `engine/{movement,flight,spatial}.rs`、`space/`、`engine/zones.rs` | Z-2、Z-5、Z-12、Z-13、Z-15、Z-16、Z-22、Z-26、Z-27、Z-28；第 1 轮评审修订补 Z-29–Z-38 |
| B2a-2b（修订，2026-12-07） | 内核补丁：统一移除入口 `zones::remove_zone`（区域结束即结束专注）、`on_leave` 触发、触发失败留痕 | B2a-3 | `engine/{zones,turns,concentration}.rs`、`content/{schema,check}.rs`、`tools/combat-sim/tests/` | Z-39、Z-40、Z-41、Z-42 |
| B2a-2c（修订，2026-12-07，第三次修订） | 内核补丁：手动结算闸门只看「引擎是否结算了什么」——有自动效果（瞬时或区域触发）的法术带 `manual` / `Note` 时不再要求 `--confirm-manual`（DEC-B2-20） | B2a-2 | `engine/abilities.rs`（`check_manual_spell_cast`）、`tools/combat-sim/tests/`、`LetsPlay/docs/spellcasting.md` | Z-50 |
| B2a-4a（修订，原 B2a-4 前半） | `zone list` / `zone remove`、`status` 文本 / JSON 投影、`cast --exempt`（贯通服务层） | B2a-2b | `cli.rs`、`cli/{game,locks}.rs`、`service/{combat,status}.rs`、`engine.rs`、`engine/{abilities,zones,status}.rs`、`player.rs`、`tools/combat-sim/tests/`、`LetsPlay/docs/combat.md` | Z-19、Z-25、Z-43、Z-44、Z-45 |
| B2a-4b（修订，原 B2a-4 后半） | `zone move`、`zone escape` + `ZoneSpec.escape`、`cast --unanchored`、AI 最小项；第三次修订并入 `ZoneSpec.enter_on_moved_into`（扫掠是否触发 `on_enter`）与「创建当回合不可移动」 | B2a-4a | 上述路径 + `content/{schema,check}.rs`、`ai.rs`、`LetsPlay/docs/{combat,combat-actions}.md` | Z-5（夹具）、Z-6、Z-7、Z-46、Z-47、Z-48、Z-49、Z-51、Z-52 |
| B2a-5（修订，随 Web 一起做） | 区域遮蔽接入 `obscurement_at` 与 `can_see` 的 `Grid` 分支，并解除 `content check` 对遮蔽标签的拒绝 | B2a-2 | `engine/senses.rs`、`content/check.rs` | Z-14 |
| B2b-1 | Moonbeam 两版数据 + 形状/触发差异 | B2a-2、B2a-4b（`zone move` / `enter_on_moved_into`）、B2a-2c | `LetsPlay/Rules/combat/{2014,2024}/spells.yaml`、`2014/srd/srd-spells.yaml`（只删占位，见下方「2014 的数据位置」）、`tests/{spell_data,real_content,combat_spells}.rs`、`LetsPlay/docs/spellcasting.md` | Z-24；两版 `content check` |
| B2b-2 | Spirit Guardians 两版数据 + 指定免疫/减速 | B2a-4a（`cast --exempt`）、B2a-4b（`enter_on_moved_into`）、B2a-2c | 同上 | Z-1/Q-13；`immune` 与 `speed_halved` |
| B2b-3 | Web 两版数据 + 挣脱 + 锚定 + 轻度遮蔽 | B2a-4b（`zone escape` / `cast --unanchored`）、B2a-5、B2a-2c | 同上 + `engine/senses.rs` + `LetsPlay/docs/spellcasting.md` | Z-14、Z-21；未锚定与挣脱 |
| B2b-4 | Spike Growth 两版数据 + 每 5 尺 | B2a-2、B2a-2c | 同上 | Z-22；每 5 尺整数倍 |
| B2b-5 | Wall of Fire 两版数据 + 选定侧/环形 | B2a-2、B2a-5、B2a-2c（墙的摆放与选侧另见后续设计修订） | 同上 | Z-23；直墙与环形墙 |

**AI 最小项（D-B12，刻意边界；修订 2026-12-07，归 B2a-4b，DEC-B2-19）：** 分两步。先在 `engine/zones.rs` 暴露 `zone_threat_at(state, position, mover) -> u32`：覆盖该位置、且对该生物不免疫的「有害」区域个数（有害 = 任一触发列表含 `damage` / `save` / `apply_condition` / `forced_move`，或带 `speed_halved` / `difficult_terrain` 标签）——`is_immune` 与 `zone_members_by_id` 现在都是私有的，没有现成的「危险格」helper。然后只改两处比较：`ai.rs::advance` 的候选终点评分循环（`best: Option<(f64, i32, Position)>`，现在是严格的 `score > value`）在分数相等时取威胁小的格；`ai.rs::move_toward_zone` 的选点键从 `(cost, Position)` 改为 `(cost, threat, Position)`。也就是**只在同分时生效**：若存在同等或更优的安全格，就不把移动结束在有害区域。更大的战术利用（把敌人推入、用区域封锁撤退路线）留给 Phase D。没有区域时威胁恒为 0，同分仍取先出现的候选，所以既有 AI 用例（`tests/ai.rs`、`ai_tactics.rs`、`ai_quality.rs`、`ai_search.rs`、`ai_search_perf.rs`）逐字不变且全部不动；本阶段不新增 AI 依赖。

**分包之间的窗口（修订）。** B2a-2 合并之后、B2a-3 合并之前，带 `zone` 的数据不会因移动触发；B2a-4a 之前没有 `zone` 命令与 `status` 投影；B2a-4b 之前没有 `zone escape` 与 `cast --unanchored`。所以 B2a-4b 合并之前**不得有真实数据使用 `zone`**（B2b 排在 B2a-4b 之后），B2a-2b / B2a-4a / B2a-4b 只用合成内容的集成测试。同理，B2a-5 之前 `content check` 拒绝遮蔽标签，避免出现“显示为遮蔽但判定不生效”的半实现。

**2014 的数据位置（修订，2026-12-07，第三次修订）。** `LetsPlay/Rules/combat/2014/srd/srd-spells.yaml` 是 `combat-sim content import-srd` 的生成物（文件头写明「Regenerate rather than hand-edit；同 id 的手写条目在 `monsters/` 与 `spells.yaml`，优先」）。手写条目在同目录上层的 `LetsPlay/Rules/combat/2014/spells.yaml`。两处**不能有同一个 id**，原因是两种存档模式的加载次序相反（`content/loader.rs`，已实测）：

- SRD 模式（`5e-srd` / `5.5e-srd`，`expand_layers`）按名字顺序递归加载 `<edition>/`，`spells.yaml` 排在 `srd/` 之前，所以生成文件里的条目**后加载、覆盖**手写条目。实测：同一个 id 两处各写一条、`manual` 文本不同，`cast` 输出的是生成文件那一条。
- FULL 模式（`full_layers`）先加载 `<edition>/srd/` 与 `srd-*` 覆盖层，再加载完整 pack，最后加载其余手写文件，手写条目覆盖前者。

所以 B2b 的 2014 结构化条目（`moonbeam`、`spirit-guardians`、`spike-growth`、`wall-of-fire`、`web` 的改写）分两步：写进 **`LetsPlay/Rules/combat/2014/spells.yaml`**，并从生成文件里**删除同 id 的旧占位条目**。先例是 B1-3（`dispel-magic`：手写新增、生成文件删除 25 行）；现状是两处没有任何共享 id（手写 48 条、生成 271 条，合计 319 条）。2024 没有这个问题：SRD 基层是 `2024/srd/` 下的 pack 与 `2024/monsters/srd-spatial.yaml`，手写法术只在 `2024/spells.yaml` 一处（现有 51 条，已含 `moonbeam`、`spirit-guardians`、`web`）。生成文件里的条目没有 `spell` 块，2014 手写条目要自己带完整的 `spell` 块（与 2024 条目同一写法）。

**`srd_2024_area_overlays_match_the_pack`（修订，B2b 的固定要求）。** `tools/combat-sim/tests/real_content.rs` 把 2024 的 `burning-hands`、`fireball`、`lightning-bolt`、`moonbeam`、`spirit-guardians`、`thunderwave` 与 `srd-5.2.1-spells.pack.json` 的条目加冻结的 `area` 逐字段比较，已知差异逐项断言后才归一化。B2b-1 / B2b-2 改 `moonbeam` / `spirit-guardians` 时要沿用同一手法：先断言新形状（`area.width_ft`、`target`、`duration`、`effects`、`zone` 的触发集合与 `move`、`todo` 为空、`manual` 文本），再把这些字段从两边归一化；**不得**为了通过比较把这些字段直接清掉。

**门禁：** 与 §10.6 相同（fmt/clippy/test、两版 `content check`、`check-leaks`、`check-letsplay`）；`STATE_SCHEMA_VERSION` 保持 1；不新增 crate；不改主存档 schema；不改 `LetsPlay/AGENTS.md`。B2a 不得把 `zones` 写进 `party-state.yaml` 或任何非 `*.state.json` 文件。

### 11.8 需要决定的项（实现前必须落定）

| ID | 问题 | 选项 | 建议 | 未定前的实现边界 |
|----|------|------|------|------------------|
| DEC-B2-1 | `ZoneTriggers` 是否只用四个触发点 | A：四个（appear/enter/turn_start/turn_end）；B：加 `on_move` | B。Spike Growth 的“每 5 尺”无法用四者表达；不加就会把该法术退回 manual，违背 B2b 范围 | 先做 A，Spike Growth 暂缓 |
| DEC-B2-2 | `on_move` 的口径 | A：`{ per_feet: 5, effects: [...] }`；B：每个 5 尺格都触发 `on_enter`；C：按 `speed_left` 差值结算 | A。B 会把“进入”与“每 5 尺”混为一谈；C 无法处理传送/强制移动 | 只实现 A |
| DEC-B2-3 | 环形墙几何与墙的高度（修订） | A：`ZoneGeometry::Wall { ring, height_ft }` 在 zone 模块内实现直线 / 圆环足迹与高度判定；B：新增 `AreaShape::Ring` 并给 `AreaShape` 加高度；C：用 `Line` 近似 | A。B 改公共几何契约；C 会把 20 尺直径的环画成 60 尺直墙。核对后确认 `AreaShape::Line` 没有高度轴，所以高度也只能在 zone 模块内处理 | 直墙与环形墙都按 A 实现 |
| DEC-B2-4 | 持续时间在施法者回合的哪个阶段递减 | A：`start_turn`；B：`end_turn`；C：施放回合也算 1 轮 | A。施放回合算第 0 轮，施法者第 10 次回合开始时到期，正好是 1 分钟；C 会让 1 分钟只持续 9 个完整回合。**修正**：这与条件的口径**不一致**——条件在被影响者自己的 `end_turn` 递减；区域按施法者回合计时更贴规则，不追求与条件一致。来源不在场时改在跨轮时递减 | 只实现 A |
| DEC-B2-5 | “每回合至多一次”的键 | A：`(round, turn)`；B：每轮清空 `fired`；C：按 `applied_round` | A。B 会变成每轮一次；C 会被条件刷新干扰 | 只实现 A |
| DEC-B2-6 | 速度减半在回合中途进入时如何生效（修订） | A：进入时把 `speed_left` 减去当前速度的一半（最低 0），离开全部减速区域时加回；B：只在下回合开始生效 | A，并写日志；B 会让“进入即减速”失效。核对后确认移动路径只消费回合开始写好的 `speed_left`（`effective_speed` 只在回合开始与突进时调用），所以回合开始的减半并入 `effective_speed_from` 现有的 `halved`（条件与区域合计只减半一次），中途进入 / 离开由移动钩子显式改 `speed_left`。已知近似：被强制移出后同回合再主动移动时，加回的量可能偏多 | 只实现 A |
| DEC-B2-7 | Wall of Fire 的“选定侧”如何表达 | A：`ActiveZone.side` + 施法参数 `--side near 或 far`；B：用朝向推导；C：manual | A。朝向不足以表达“墙的哪一侧”；C 会让最常见伤害无法结算 | 只做 `on_appear`，持续侧伤 manual |
| DEC-B2-8 | Web 的挣脱/燃烧 | A：`zone escape` + 燃烧 `Note`；B：把燃烧做成 zone 触发器 | A（B2b 最小项）。燃烧需要火焰伤害/格子交互，超出本阶段 | 挣脱做 A；燃烧 manual |
| DEC-B2-9 | Moonbeam 的变形劣势/恢复 | A：`Note` + DM；B：新增 `Save.disadvantage_when` + 维护 `shapechanged` 标记 | A（B2b 最小项）。B 是新的条件/状态，另立契约 | 只做豁免与伤害；变形 manual |
| DEC-B2-10 | 旧二进制读到 `zones` 的真实行为 | A：如实写“保留在 `extra`、忽略、不拒绝”；B：新增 `state_features` 标记 + 旧二进制仍忽略；C：升 `STATE_SCHEMA_VERSION` 让旧二进制拒绝 | A 必须先写进更新说明。C 违背本阶段“schema 保持 1”的边界；B 可后续加 | 文档按 A 写，不得写“拒绝” |
| DEC-B2-11 | Spirit Guardians 的“指定不受影响”入口 | A：`cast --exempt`；B：DM 手动 `condition`；C：不做 | A。规则明确要求施放时指定；不做会让友军误伤 | 只实现 A |
| DEC-B2-12 | 区域是否参与 `can_see` 的遮蔽（修订） | A：是；B：只显示标签、不影响判定 | A，但**不并入内核分包**：核对后确认 `obscurement_at` 与 `can_see` 在 `Grid` 场景都只读场景级的 `scene.obscured`，接入要同时改这两处。五个法术里只有 Web 产生轻度遮蔽，所以接入随 Web 所在的 B2b-3 一起做（B2a-5），不阻塞 B2a-1 → B2a-4 | B2a-5 之前 `content check` 拒绝遮蔽标签（不做 B，避免显示与判定不一致） |
| DEC-B2-13 | 不经过移动入口的位置变化（修订） | A：坠落落地触发 `on_enter`，起飞 / 改高度不触发；B：都触发；C：都不触发 | A。落地改变了水平位置，应当算“进入”；垂直语义按 `area_cells` 的三维格子与目标垂直带相交判定，不是「区域从地面向上无限延伸」，所以同格改高度**可能**改变 `Sphere` / `Cylinder` 的成员关系，但起飞 / 改高度仍不进 `fire_move`（as-built 注见 §11.4）。落地不计“每 5 尺” | 只实现 A |
| DEC-B2-14 | `on_enter` 的判定口径（修订） | A：每个移动步都调 `zones::fire_move`，按“旧位置不在、新位置在”判定；B：复用 `fire_enter_triggers` | A。核对后确认 `fire_enter_triggers` 只处理 `scene.triggers`，且空间路径只在格子的区域标签变化时才调它 | 只实现 A |
| DEC-B2-15 | Web 的「直到离开或挣脱」怎么在离开时解除（修订，2026-12-07，B2a-2b） | A：新增第六个触发 `ZoneTriggers.on_leave`，生物不再位于区域内时触发；B：每次查询条件时现场判断「是否还在某个来源区域内」；C：靠条件自身的到期 | A。C 没有可用的时长（离开时间不可知）；B 要改所有条件读取点，且离开后无法追溯。A 只加一个触发列表。边界：不受 `fired` 约束；**只接受确定性效果**（`remove_condition` / `note`），因为区域也会在没有 `rng` 的 `break_concentration` 里被移除；不处理传送等不经过移动入口的位置变化 | 只实现 A；`content check` 拒绝带骰的 `on_leave` |
| DEC-B2-16 | 挣脱动作的数据形状（修订，2026-12-07，B2a-4b） | A：`ZoneSpec.escape: {condition, skill 或 ability, activation}`，引擎通用结算；B：每个法术写一条独立的 `Check` 能力；C：manual | A。2014 是 STR 检定、2024 是 STR (Athletics)，差异全部在数据里，引擎不加 edition 分支；B 要复制区域 DC 定格的逻辑；C 让最常见的束缚解除无法自动化 | 只实现 A；B2a-4b 之前真实数据不得使用 `escape` |
| DEC-B2-17 | 未锚定的 Web 由谁判断（修订，2026-12-07，B2a-4b） | A：`cast ... --unanchored`，由 DM / 施法者声明；B：程序根据场景几何判断是否跨在两个固体之间；C：数据字段 | A。B 需要场景里有可判定的墙体几何，现在没有；C 对同一个法术每次施放都可能不同，不是数据能表达的。口径同 `--force`：声明由人负责，程序只执行后果（`remaining_rounds = 1`） | 只实现 A；不加数据字段 |
| DEC-B2-18 | 专注区域因持续时间到期而消失后，施法者是否还专注（修订，2026-12-07，B2a-2b） | A：区域结束时结束该来源的专注（统一入口 `zones::remove_zone`）；B：维持现状，由 DM 手动结束专注 | A。已在 `main` 实测：到期后 `state.concentration` 条目与 `concentrating` 条件都还在，没有任何路径替它结束。读取这张表的几处都会被误导：`concentration_damage_check` 让施法者继续做专注豁免，`status` 继续显示在专注，失能时 `engine/conditions.rs` 还会为它触发一次 `break_concentration`。适用范围：持续时间到期、未锚定崩塌、`zone remove`；非专注区域结束不影响专注 | 只实现 A；`end_concentration_zones` 不回调 `remove_zone` |
| DEC-B2-19 | AI 是否规避有害区域（修订，2026-12-07，B2a-4b） | A：只在候选分数相同时优先威胁小的格；B：把威胁作为扣分并入主分数；C：不做 | A。B 在有区域时会改变所有移动决策的排序，等于换了一套默认策略；C 会让 AI 每回合自己走进区域。A 在没有区域时逐字不变 | 只实现 A；战术利用留给 Phase D |
| DEC-B2-20 | 已经自动化的法术带 `manual`（未自动化子句的提示文本）时，是否还要求 `--confirm-manual`（修订，2026-12-07，第三次修订，B2a-2c） | A：法术只在「引擎什么也不结算」时才要求确认；B：保持现状，B2b 五个法术每次施放都带 `--confirm-manual`；C：B2b 数据不写 `manual`，未自动化子句只进玩家文档 | A。这道闸门的目的是不让玩家把动作和法术位花在程序不会结算的法术上；主要效果全自动的法术不属于这种情况。B 的报错文案「needs manual settlement」与事实不符，还让五个「已自动化」的场域法术每次施放多一个旗标；C 会让 `status` 看不到剩余子句（`ActiveZone.manual` 取自 `Ability.manual`）。A 还顺带修正了一个既有缺陷：真实 2024 内容的 `fireball`、`lightning-bolt`、`thunderwave`、`burning-hands` 因为带着 `manual` 文本，不带 `--confirm-manual` 会被拒，与玩家文档的示例不符。影响面：既有内容里「有自动效果 + `manual`」的 11 个条目（清单见 §11.5）不再要求确认；只含 `Note` 的法术、没有自动效果的手动法术、升环无骰表的法术行为不变 | 只实现 A；11 个受影响的既有条目由真实内容测试逐个钉住，并在 PR 说明与更新说明里列出（所有者知悉） |
| DEC-B2-21 | `zone move` 在区域创建的那个回合能否使用（修订，2026-12-07，第三次修订，B2a-4b） | A：创建当回合一律拒绝；B：不做限制；C：数据字段逐法术声明 | A。两版 Moonbeam 的原文都是「施放**之后**的回合」（2014「On each of your turns after you cast this spell」；2024「on later turns」），它是 B2b 里唯一手动移动的区域。`ActiveZone.created_round` 已持久化，回合门又保证是来源的回合，所以 `state.round == created_round` 就等于「施放当回合」，不需要新字段。B 会把「同一回合施放再移动」当成合法；C 目前没有需要它的数据。`--force` 不放行（它是规则约束，不是回合门）。B3c 的 Cloudkill 是自动移动，不走 `zone move`；届时若有「当回合可移」的法术再按 C 扩展 | 只实现 A；Z-51 |
| DEC-B2-22 | 区域原点移到生物身上，算不算这个生物「进入」区域（修订，2026-12-07，第三次修订，B2a-4b） | A：数据字段 `ZoneSpec.enter_on_moved_into`（缺省 `false`），两种扫掠（`zone move`、跟随型 emanation 被带走）共用；B：一律算进入（B2a-2 对 emanation 的现有做法，B2a-4b 草案对 `zone move` 的做法）；C：一律不算 | A。原文两版不同：2024 的 Moonbeam / Spirit Guardians / Cloudkill 都有「区域（移）入其空间」，2014 的同名法术只有「生物进入或在其回合开始时位于区域内」。B 会让 2014 数据多结算一次豁免——Spirit Guardians 尤其明显：施法者一走到敌人身边就触发一次，敌人回合开始又触发一次；C 会让 2024 数据少结算。A 把差异留在数据里，引擎不加 edition 分支。只约束 `on_enter`：`on_leave`（离开覆盖）不受影响；生物自己走进区域不受影响 | 只实现 A；Z-52；Z-5 的合成夹具补 `enter_on_moved_into: true`；`content check` 对「为 `true` 而 `on_enter` 为空」报 error |

### 11.9 未验证假设

| ID | 假设 / 未知 | 怎么验证 | 影响 |
|----|-------------|----------|------|
| U-B2-1 | `space::area_cells` 能表达 40 尺高圆柱与 20 尺高墙 | **已核对，部分不成立（修订）**：Cylinder 可以（`size_ft` 是半径、`width_ft` 是高度，从原点层向上）；`AreaShape::Line` 没有高度轴，`AreaSpecV1` 也没有 `height` 字段。结论见「墙的高度」与 DEC-B2-3 | 矩阵第 2 行；Z-16、Z-28 |
| U-B2-2 | 旧网格合成 pose 与 #484 的瞬时区域完全一致 | **已实测，不成立（2026-12-06）**：点中心瞬时区域（`area_targets` → `space.area_positions`）是切比雪夫方块，radius 10 → 25 格；区域模板（`area_cells`）radius 10 → `Sphere` / `Cylinder` 13 格、`Cube` 4 格。两侧口径不同，本次不改任一侧，详见 §11.4 as-built 注 | Z-16 |
| U-B2-3 | `effective_speed` 在所有移动入口都被使用 | **已核对，不成立（修订）**：它只在回合开始（`turns.rs`）与突进（`effects.rs`）被调用；移动路径只消费回合开始写好的 `speed_left`，没有路径直接读 `base_speed`。结论见 DEC-B2-6 | DEC-B2-6 |
| U-B2-4 | `obscurement_at` 的所有调用者都接受 zone 遮蔽 | **已核对，不成立（修订）**：`obscurement_at` 与 `can_see` 在 `Grid` 场景都只读 `scene.obscured`。结论见 DEC-B2-12（延后到 B2a-5）。设计引用的 `combat_senses.rs` 是 `tests/` 下的测试文件，不在 `src` | DEC-B2-12 |
| U-B2-5 | 触发顺序固定后 `--seed` 可复现 | 合成 Z-20，跑两次比较日志与状态 | 契约测试 |
| U-B2-6 | 旧二进制确实不拒绝未知顶层字段 | **已实测（修订）**：已发布的 `v1.9.1` `combat-sim` 读取带顶层 `zones` 的状态不报错（`schema_version` 为 5 的状态同样能读）；它随后写入时 `zones` 被**原样保留**在顶层（`extra` 的 flatten 回写），只是完全不生效。所以降级期间区域会原地冻结，升级后原样恢复 | DEC-B2-10、Z-18 |
| U-B2-7 | `break_concentration` 不会误删同一施法者的第二个专注 zone | 同一施法者不应有两个专注来源；**B2a-2 已加断言**（修订，2026-12-07 核对）：`zones::create_zone` 开头的 `debug_assert!`，只在 debug 构建生效，发布构建不会因它中断（B1-1 没有加，见 §10.8 U-B1-5） | Z-9 |
| U-B2-8 | Moonbeam/Spirit Guardians 的 2014/2024 触发差异 | **已用官方 SRD 5.1 / 5.2.1 PDF 复核（修订）**：两版都是「一回合内首次进入，或在其回合开始时位于区域内」；2024 另有「区域移入其空间」与「回合结束时位于区域内」。初稿把 `a turn` 误读成「其回合」，矩阵已修正 | 矩阵 11.1.1/11.1.2 |
| U-B2-9 | `on_leave` 可以复用任意 `Effect` | **已核对，不成立（修订，2026-12-07）**：区域也会在 `engine/concentration.rs::break_concentration` 里被移除，它的签名是 `(state, actor, log)`，没有 `rng`，十来个调用点都拿不到 rng。所以 `on_leave` 只接受不掷骰的效果，用固定的替身 rng 结算；带骰的效果由 `content check` 拒绝 | DEC-B2-15、Z-41 |
| U-B2-10 | `--exempt` 只是 `cast` 的一个选项 | **已核对，不成立（修订，2026-12-07）**：`cast` 走服务层，至少 9 处生产代码要贯通（清单见 §11.5），`CastRequest` 的新字段还必须 `#[serde(default)]`，否则旧的待决反应 JSON 解析失败。修订记录 #18 | DEC-B2-11、Z-43 |
| U-B2-11 | B2b 法术写上 `manual`（未自动化子句）只是给 `status` 提供展示文本，不影响施放 | **已实测，不成立（修订，2026-12-07）**：`check_manual_spell_cast` 对任何带 `manual` 的法术要求 `--confirm-manual`，与效果是否自动化无关。`cast` / `use` 不带旗标时传入的是 `Some(false)`（clap `SetTrue` + `Option<bool>`），闸门因此生效；真实 2024 内容的 `fireball` 不带旗标被拒。结论见 DEC-B2-20 | DEC-B2-20、Z-50 |
| U-B2-12 | 2014 的结构化条目可以写进 `2014/srd/srd-spells.yaml`，或与生成文件里的占位条目并存 | **已实测，不成立（修订，2026-12-07）**：该文件是 `import-srd` 的生成物；SRD 模式按名字顺序递归加载 `<edition>/`，生成文件排在手写 `spells.yaml` 之后，同一个 id 两处并存时**生成文件那一条生效**（实测 `cast` 输出的是生成条目的 `manual`）；FULL 模式则相反。所以手写新增的同时必须删除占位，见 §11.7「2014 的数据位置」 | B2b-1..5 |

### 11.10 修订记录（2026-12-06，按 `main` `cb62b77` 核对）

B1-1 合并后，对本节引用的代码事实做了只读核对（不跑 cargo、不改代码）。下表是原设计与代码不符的 16 处，以及对应的修订；带「修订」标记的段落已按此更新。

| # | 原设计的说法 | 代码事实 | 修订 |
|---|---|---|---|
| 1 | U-B2-1：`area_cells` 能表达 40 尺高圆柱与 20 尺高墙 | Cylinder 可以（`width_ft` 是高度）；`AreaShape::Line` 没有高度轴，`AreaSpecV1` 也没有 `height` 字段 | `ZoneGeometry::Wall { ring, height_ft }` 由 zone 模块判定；`ZoneSpec.height_ft` 只用于 `line` |
| 2 | U-B2-3：`effective_speed` 在所有移动入口都被使用 | 只在回合开始与突进时调用；移动路径只消费 `speed_left` | 回合开始的减半并入 `effective_speed_from`；中途进入 / 离开由移动钩子改 `speed_left`（DEC-B2-6） |
| 3 | U-B2-4 / DEC-B2-12：`can_see` 自动继承区域遮蔽 | `Grid` 场景下 `obscurement_at` 与 `can_see` 都只读 `scene.obscured` | 延后到 B2a-5；此前 `content check` 拒绝遮蔽标签 |
| 4 | `on_enter` 复用 `fire_enter_triggers` | 它只处理 `scene.triggers` 的 `OnEnterArea`；空间路径只在格子的区域标签变化时才调 | 新函数 `zones::fire_move`，每个移动步都调（DEC-B2-14） |
| 5 | 没有考虑不经过移动入口的位置变化 | `fly` 只改 z；坠落落地直接改格子，都不调进入触发 | 落地触发 `on_enter`；起飞 / 改高度不触发（DEC-B2-13） |
| 6 | DEC-B2-4：区域在施法者回合计时「与条件一致」 | 条件的 `Rounds` / `Minutes` 在被影响者自己的 `end_turn` 递减 | 保留施法者回合计时，删掉「与条件一致」；来源不在场时跨轮递减 |
| 7 | `dc_override` 只加在 `apply_save_effect` | `ApplyCondition.save_ends.dc` 是第二个求值点 | 两处都优先用 `dc_override` |
| 8 | 带 `zone` 的能力把 `effects` 留空 | `is_self_source_area` 要求 `effects` 非空且不全是 `Note` | `on_appear` 的成员由 zone 钩子自己算 |
| 9 | `zone list --json` 自然可用 | `--json` 对 `cast` / `use` 不生效 | `zone list --json` 单独分支 |
| 10 | 新增 `zones` 后 round-trip 测试自然覆盖 | `EncounterState` 的 `PartialEq` 是手写的 | `zones` 加入 `PartialEq`，并在 B2a-1 的用例里断言 |
| 11 | `STATE_SCHEMA_VERSION` 保持 1 | 带 `pending_command` / `casting` / `registration` 的状态期望 2–5 | 表述改为「普通状态保持 1」；测试按需写版本 |
| 12 | 「`Grid` 场景直接调 `area_cells`」 | 空间查询按需启用，没有空间状态的 `Grid` 走旧路径 | 三种场景模式分别说明，旧网格合成一格 pose |
| 13 | — | `no_content_names` 也扫 `src` 内的单元测试 | `engine/zones.rs` 的单元测试只用合成 id |
| 14 | `party sync` 不会带走 `zones`（D-B13） | 已确认：`PartyState` 只有 `version` / `members` / `completed_casts` | 无需改动 |
| 15 | `--exempt` 只是 `cast` 的一个选项 | `cast` 走服务层：`CastRequest` / `to_command_json` / `UseOptions` / 请求映射 | 五处贯通 |
| 16 | AI 最小项改 `move_for_action` | 候选终点评分在 `advance` 的评分循环与 `move_toward_zone` | 改这两处 |

另外：U-B2-6 由推断变为实测（已发布的 `v1.9.1` 二进制读取带 `zones` 的状态不拒绝，写入后原样保留）；U-B2-7 建议的断言改由 B2a-2 承担（B1-1 没有加，见 §10.8 U-B1-5）。

分包由 B2a-1 / 2 / 3 改为 **B2a-1 → B2a-4**，另加 B2a-5（遮蔽，随 Web 所在的 B2b-3 一起做）。

**第二次修订（2026-12-07，B2a-3 合并后按 `main` `9441ef90` 核对）。** 对 §11.5（CLI）与 §11.7（分包）引用的代码事实做了只读核对。原 B2a-4 同时覆盖 CLI、服务层、引擎与 AI，评审面过大，拆成 **B2a-4a**（投影与免疫）与 **B2a-4b**（移动、挣脱、未锚定、AI），并在它之前插入内核补丁 **B2a-2b**。下表是原设计与代码不符或已漂移的 13 处；带「修订」标记的段落已按此更新。

| # | 原设计的说法 | 代码事实 | 修订 |
|---|---|---|---|
| 17 | `status` 示例里的 `zone-7` / `zone-9` | `next_zone_id` 生成 `<ability>-<round>`，同一轮冲突时加 `-2` | 示例改用真实形态（§11.5） |
| 18 | `--exempt` 五处贯通 | 至少 9 处生产代码 + `tests/service_api.rs` 的请求 JSON 等价测试；待决反应的 JSON 用 serde 反序列化 `CastRequest` | 字段必须 `#[serde(default)]`；逐处清单见 §11.5 |
| 19 | `zones` 数组不会被既有遮蔽逻辑覆盖，来源名字要显式处理 | 核对确认：`player.rs::mask_status_json`（不在 `service/status.rs`）只替换 `active` 与 `combatants[].name`；文本模式对每行统一 `mask.line` | JSON 的 `zones[].origin` 显式遮蔽；文本无需额外代码 |
| 20 | `combat-sim zone move <id> <x,y\|creature\|zone>` | `resolve_area_center`（`engine/ready.rs`）只解析 `x,y`、**场景**区域、生物名；`ActiveZone.id` 要另从 `state.zones` 查 | `<id>` 与目的地是两个命名空间（§11.5） |
| 21 | `zone escape` 复用 `CheckEffect` | 没有公开的「对抗任意 DC 的检定 → 成败 → 应用效果」入口：`apply_check_effect` 是 `pub(super)`，`engine::check` 只返回 `Result<()>`；它优先用 `dc_override` | 在 `engine/zones.rs` 内构造 `Effect::Check` + `dc_override` 结算（§11.5）；数据形状 `ZoneSpec.escape`（DEC-B2-16） |
| 22 | Web 未锚定时 `remaining_rounds: 1`，但没有入口 | `create_zone` 把 `anchored` 写死 `true`，`ZoneSpec` 没有相关字段 | 施法入口 `cast ... --unanchored`（DEC-B2-17） |
| 23 | AI 最小项是候选终点评分上的「威胁惩罚」 | `move_toward_zone` 只有 `(cost, Position)`；`advance` 的比较是严格的 `score > value`，没有容差；没有「危险格」helper，`is_immune` / `zone_members_by_id` 都是私有的 | 先暴露 `zones::zone_threat_at`，再把两处比较改成同分优先（DEC-B2-19） |
| 24 | 新增 `Command::Zone` | `cli/locks.rs::gate_entry` 是穷尽 `match`，新命令必须归类 | `zone list` → `combat-sim:status`；其余 → `combat-sim:state-write`，不新增 advancement-lock 登记行 |
| 25 | `status --json` 加 `zones` | `tests/service_api.rs::player_projection_and_response_fields_are_explicit` 把顶层键限制为白名单 | 同步把 `zones` 加入白名单 |
| 26 | 行号引用：`StatusOutput`（`:75`）、`status_lines`（`:14`）、创建钩子（`abilities.rs:1023`）、`replace_main_dice`（`abilities.rs:378`）、`extra`（`state.rs:99`） | 全部已漂移（创建钩子现在在 `abilities.rs:1098`，`replace_main_dice` 在 `:436`） | 改为按函数名定位 |
| 27 | B2a-4 的允许路径 | `zone move` 要改 `engine/zones.rs`；`escape` 要改 `content/{schema,check}.rs`；`--exempt` 要改 `engine.rs`、`engine/abilities.rs`、`player.rs`、`cli/locks.rs` | §11.7 的允许路径补全 |
| 28 | 专注区域到期后专注随之结束（隐含） | 已在 `main` 实测：`expire_caster_zones` 只删区域，`state.concentration` 条目与 `concentrating` 条件都还在 | 内核补丁 B2a-2b：统一入口 `zones::remove_zone`（DEC-B2-18） |
| 29 | `on_leave` 可以用任意 `Effect`（未考虑） | `break_concentration(state, actor, log)` 没有 `rng` 参数 | `on_leave` 只接受确定性效果（DEC-B2-15、U-B2-9） |

分包自 2026-12-07 起为 **B2a-1 → B2a-2 → B2a-3 → B2a-2b → B2a-4a → B2a-4b → B2b**，B2a-5 随 B2b-3；矩阵行从 **Z-39** 起续编（Z-29–Z-38 已被 B2a-3 的第 1 轮评审修订占用）。

**规则矩阵复核（同日）。** §10.1 的 16 行与 §11.1 的 41 行共 57 行对照官方 SRD 5.1 / 5.2.1 PDF：52 行确认、5 行修正——Moonbeam 的进入 / 回合触发（2014「a turn」被误读成「其回合」；2024 数据列漏了「区域移入其空间」）与变形条款（2014 针对 Shapechanger 类型，2024 针对处于变形状态的生物）；Spirit Guardians 的进入 / 回合触发（2024 没有 `on_turn_start`）与「你能看见」（2024 删去）；Spike Growth 的伪装（2014 原文是必须检定）。随包 SRD 文本的全量审计另见 §12.6。

**第三次修订（2026-12-07，B2a-2b 合并后按 `main` `b65022b` 核对，为 B2b 的真实数据做准备）。** 核对范围是 §11.5（CLI 与玩家窗口）、§11.7（分包）与数据加载次序，以及对照官方 SRD 5.1 / 5.2.1 的 Moonbeam、Spirit Guardians、Cloudkill 条目。新增内核补丁 **B2a-2c**（排在 B2a-4a 之后、B2a-4b 之前），并给 B2a-4b 并入两项。下表是原设计与代码不符、遗漏或未写明的 8 处。

| # | 原设计的说法 | 代码事实 | 修订 |
|---|---|---|---|
| 30 | B2b 法术保留 `manual`（未自动化子句）只是为了随 `status` 展示 | `check_manual_spell_cast` 对任何带 `manual` 的法术要求 `--confirm-manual`，`notes_only` 也只看 `Ability.effects`；真实 2024 内容的 `fireball` 不带旗标被拒 | DEC-B2-20、B2a-2c；§11.5 新增「手动结算闸门」；Z-50 |
| 31 | `zone move` 只受回合门与 `max_ft` 约束 | 两版 Moonbeam 原文都是「施放之后的回合」才能移动 | 创建当回合拒绝（DEC-B2-21）；Z-51 |
| 32 | 跟随型 emanation 被带走、`zone move` 移到生物身上，一律触发 `on_enter` | 2014 的 Moonbeam / Spirit Guardians / Cloudkill 没有「区域移入其空间」的条款，2024 才有 | `ZoneSpec.enter_on_moved_into`（DEC-B2-22）；Z-52；Z-5 的合成夹具补该字段 |
| 33 | B2b 的 2014 数据写在 `2014/srd/srd-spells.yaml` | 它是 `import-srd` 的生成物；SRD 模式下它排在手写 `spells.yaml` 之后加载，同 id 时它覆盖手写条目（实测） | 2014 条目写进 `2014/spells.yaml` 并删除生成文件里的占位（§11.7「2014 的数据位置」）；U-B2-12 |
| 34 | （调研笔记）2014 没有 `web` 条目，B2b-3 需要新增 | `2014/spells.yaml` 已有 `web`（与 2024 同形的瞬时豁免 + 束缚，带 `todo`） | B2b-3 是改写两版既有条目，不是新增 |
| 35 | （设计未写明）B2b 改 2024 条目只需更新 `spell_data.rs` 的期望 | `tests/real_content.rs::srd_2024_area_overlays_match_the_pack` 把 `moonbeam`、`spirit-guardians` 与 pack 逐字段比较 | B2b 改这两个条目时先断言新形状再归一化（§11.7） |
| 36 | §11.5：只有 cone / line 显示 `facing` | `create_zone` 给 cone / line / cube 与 `Wall` 的 `ZoneOrigin::Fixed.facing` 都保存朝向（`engine/abilities.rs::zone_area_facing` 覆盖 cone / line / cube）；cube 的朝向决定它的格子集合 | 投影与文本行对 cone / line / cube 与 `Wall` 都显示 `facing`（B2a-4a 的 as-built 注） |
| 37 | （设计未写明）区域行的单行保证与 JSON 键序 | B2a-4a 评审实测：`manual` 带换行时 `status` / `zone list` 的文本行被拆成两行；`serde_json` 未启用 `preserve_order`，实际键序是字母序 | §11.5 写明文本行始终单行（`manual` 折叠空白）、JSON 键不保证声明顺序 |

分包自第三次修订起为 **B2a-1 → B2a-2 → B2a-3 → B2a-2b → B2a-4a → B2a-2c → B2a-4b → B2b**；B2a-2c 不必早于 B2a-4b，但必须先于任何 B2b 数据合并。矩阵行 **Z-50–Z-52** 由第三次修订占用，后续从 Z-53 起续编。

## 12. Batch 2 候选清单与分类（设计，未实现）

> 状态：**设计，未实现。** 本节只给候选、分类、两版差异与 SRD 出处；不写数据、不改测试。分类口径：**S** = 现有 `Effect` 可完整表达；**X** = 需要本阶段一个小扩展（新字段/新表达式变量/新触发口径）；**Z** = 持续区域，归入 B2a/B2b 之后的区域批次；**M3** = 继续手动裁定（`--confirm-manual`），按路线图边界不变。
> **文本可信度口径（2026-12-06 更新）：** 随包 `manual` 字段不是全部逐字原文。原先标「待用官方 SRD 5.1 / 5.2.1 PDF 复核」的 15 行已全部对照官方 PDF，结果写在各行与 §12.6：12 行的差异说法确认、3 行修正（`hold-monster`、`black-tentacles`、`insect-plague`），分类 14 行确认、1 行修正（`hold-monster` 由 X 降为 S）。其余标「Master 抽查」或「pack 对照」的行，随包文本经全量审计与官方原文一致，但差异说法本身没有逐行复核，入批前仍按 §12.4 的「实现前文本复核」处理。随包文本的全量审计结论见 §12.6，勘误跟踪 #495。
> 数量上限：首批（B3a + B3b）不超过 20 个；区域类（Z）不与首批混在同一 PR，等 B2a/B2b 内核稳定后单开。所有候选都只来自随包 SRD（CC-BY-4.0），不引入非 SRD 数据。

### 12.1 结构化候选（S / X）

| 法术 | 环 | 2014 vs 2024 差异（以 `manual` 为准） | 分类 | 用到的效果 | SRD 出处 | 差异依据 |
|------|----|--------------------------------------|------|------------|----------|----------|
| `cone-of-cold` | 5 | 机制相同：60 尺锥、CON 豁免、8d8 冷冻半伤；升环 6 环起 +1d8 | S | `Save` + `Damage`；`self` + `area: cone` | SRD 5.1/5.2.1「Cone of Cold」 | Master 抽查 |
| `flame-strike` | 5 | 2014 4d6 火焰 + 4d6 光耀；2024 5d6 + 5d6；2014 升环只加其中一种，2024 两种都加 | X | `Save` + 两个 `Damage`；`target: zone` + cylinder | SRD 5.1/5.2.1「Flame Strike」 | Master 抽查 |
| `hold-monster` | 5 | 两版都在**目标自己回合结束**时重复豁免（原先的「2014 每轮 / 2024 每回合」是随包转述造成的假差异）。真实差异：2014 对不死生物无效、升环的额外目标须彼此 30 尺内；2024 两者都没有 | S（修订：由 X 降级） | `Save` + `ApplyCondition(paralyzed)` + `save_ends`（`end_of_turn`，两版相同）；不死免疫与 30 尺聚簇只在 2014 数据里用 `Note` 表达（DEC-B3-1、DEC-B3-2） | SRD 5.1 p154 / 5.2.1 p140「Hold Monster」 | 官方 PDF 已复核 |
| `greater-invisibility` | 4 | 文本几乎相同：触及、1 分钟、专注、隐形；2024 直接给 Invisible 条件 | S | `ApplyCondition(invisible)` + `duration` + `concentration` | SRD 5.1/5.2.1「Greater Invisibility」 | pack 对照（措辞差异，机械同） |
| `protection-from-energy` | 3 | 机制相同：触及、1 小时、选一种伤害类型给抗性 | S | `Choice` + `ApplyCondition`（带 `ModifierEffect::Resistance` 的辅助条件） | SRD 5.1/5.2.1「Protection from Energy」 | pack 对照 |
| `beacon-of-hope` | 3 | 机制相同：30 尺内任意数量、1 分钟、WIS/死亡豁免优势、治疗取满 | X | `ApplyCondition` + 辅助条件的 `modifiers`；死亡豁免优势与“治疗取满”超出既有 `ModifierApplies`，需要一个小扩展 | SRD 5.1/5.2.1「Beacon of Hope」 | pack 对照 |
| `fear` | 3 | 文本几乎相同：30 尺锥、WIS 豁免、Frightened、Dash 远离；结束回合时无视线可再豁免 | X | `Save` + `ApplyCondition(frightened)`；`self` + `area: cone`；重复豁免用 `save_ends` 近似 | SRD 5.1/5.2.1「Fear」 | pack 对照 |
| `hypnotic-pattern` | 3 | 机制相同：30 尺立方、看见者 WIS 豁免、Charmed + Incapacitated + Speed 0、受伤结束 | X | `target: zone` + `area: cube` + `Save` + 两个 `ApplyCondition`；`ends_on: DamageTaken` | SRD 5.1/5.2.1「Hypnotic Pattern」 | pack 对照 |
| `blight` | 4 | 2014 植物生物豁免带劣势且受最大伤害；2024 植物生物自动失败（仍掷伤害）；升环相同。2014 对不死与构装无效，2024 取消该限制（修订补充） | X | `Save` + `Damage`；植物条款用 `Note` 或 `Save.auto_fail_when` 小扩展——「取最大」与「自动失败」不可互推，两版数据必须分开（DEC-B3-3） | SRD 5.1 p122 / 5.2.1 p113「Blight」 | 官方 PDF 已复核 |
| `slow` | 3 | 2014 施法延迟：d20 11+ 推迟到下一回合；2024 有姿势成分时 25% 失败。2024 另把「每回合最多一次近战 / 远程攻击」改写为「采取攻击动作时只能攻击一次」（修订补充） | X | `Save` + `ApplyCondition` + AC/速度/反应/攻击的 `modifiers`；施法干扰用 `Note` | SRD 5.1 p180 / 5.2.1 p163「Slow」 | 官方 PDF 已复核 |
| `stoneskin` | 4 | 2014 抗非魔法钝击/穿刺/斩击；2024 抗钝击/穿刺/斩击（不再限定非魔法）。学派由防护改为变化（修订补充） | X | `ApplyCondition` + `ModifierEffect::Resistance`；需要 `ModifierFilter.magical` | SRD 5.1 p183 / 5.2.1 p165「Stoneskin」 | 官方 PDF 已复核 |
| `death-ward` | 4 | 机制相同：8 小时、首次降到 0 改为 1、即刻死亡效果被抵消 | X | 需要新的“避免倒地”效果或状态；B3 单独立项 | SRD 5.1/5.2.1「Death Ward」 | pack 对照 |
| `mass-cure-wounds` | 5 | 2014 3d8+mod；2024 5d8+mod；都是 30 尺半径、至多 6 个生物。学派由塑能改为防护；2014 对不死与构装无效，2024 取消该限制（修订补充；随包 2014 学派 tag 误作 conjuration，勘误见 #495） | X | `target: creature, count: 6` + `Heal`；半径分组用 `target: zone` 近似或新 `target` 口径 | SRD 5.1 p162 / 5.2.1 p147「Mass Cure Wounds」 | 官方 PDF 已复核 |
| `greater-restoration` | 5 | 2014 可减一级力竭或结束列举效果；2024 同样列举，措辞更新 | X | `Choice` + `RemoveCondition`；力竭减一级需要新的 `exhaustion_delta` | SRD 5.1/5.2.1「Greater Restoration」 | pack 对照 |
| `remove-curse` | 3 | 机制相同：触及、结束一个生物/对象上的诅咒；魔法物品只断同调 | X | `RemoveCondition`（若诅咒被建模为条件）；否则 M3 | SRD 5.1/5.2.1「Remove Curse」 | pack 对照 |
| `vampiric-touch` | 3 | 2014 每回合用 action 再次攻击；2024 用 Magic action，可换目标 | X | `Attack` + 治疗“伤害的一半”；需要 `{damage_dealt}` 表达式变量或新 `HealFromDamage` | SRD 5.1 p189 / 5.2.1 p171「Vampiric Touch」 | 官方 PDF 已复核 |

**S/X 的取舍**：`cone-of-cold`、`greater-invisibility`、`protection-from-energy` 是最稳的首批；`hold-monster` 复核后只需要既有的 `save_ends`，可以并入首批（2014 的两条子句记 `Note`）；`fear`、`hypnotic-pattern`、`blight`、`slow` 依赖“视线/植物/施法干扰”的近似，必须用 `Note` 明确未自动化部分；`flame-strike`、`mass-cure-wounds`、`vampiric-touch`、`stoneskin`、`death-ward`、`greater-restoration`、`remove-curse`、`beacon-of-hope` 各需要一个小扩展，适合放在第二批。原先「标 `待 PDF 复核` 的行不进入数据实现」的门槛已对 15 行全部完成（§12.6），这些行现在按各自的分类进入对应批次。

### 12.2 持续区域候选（Z，B2b 之外）

| 法术 | 环 | 两版差异（摘要） | 区域标签/触发 | SRD 出处 | 差异依据 |
|------|----|------------------|----------------|----------|----------|
| `stinking-cloud` | 3 | 2014 只影响完全在云内的生物，免疫毒素或不需要呼吸者自动成功，并给出风速消散轮数；2024 改为在球内开始回合者 CON 豁免，失败获得 Poisoned（不能动作 / 附赠）直到当前回合结束，取消自动成功与风速表（修订补充） | `HeavilyObscured`；`on_turn_start` | SRD 5.1 p182 / 5.2.1 p165「Stinking Cloud」 | 官方 PDF 已复核 |
| `sleet-storm` | 3 | 2014 半径 40、高 20；2024 半径 20、高 40。2014 的「维持专注」是一条独立的 CON 豁免；2024 把失去专注并入失败的 DEX 豁免——机制不同，数据里要分开（修订） | `DifficultTerrain` + `HeavilyObscured`；`on_enter` + `on_turn_start`；2014 的专注豁免先记 `Note`（DEC-B3-5） | SRD 5.1 p180 / 5.2.1 p163「Sleet Storm」 | 官方 PDF 已复核 |
| `plant-growth` | 3 | 2014 半径 100、瞬时；2024 同样，另分 8 小时 enrichment | `DifficultTerrain`（4 尺/1 尺）；无专注、无豁免 | SRD 5.1/5.2.1「Plant Growth」 | pack 对照 |
| `black-tentacles` | 4 | 豁免属性由 2014 的 **DEX** 改为 2024 的 **STR**；挣脱由「力量或敏捷任选」改为 STR (Athletics)；2024 删掉「已在区域内开始回合再受 3d6」，加「每回合一次」与「回合结束时」触发（修订：原说法漏了最关键的豁免属性变更） | `DifficultTerrain`；2014 `on_enter` + `on_turn_start`（含 3d6）；2024 `on_enter` + `on_turn_end`，每回合一次 | SRD 5.1 p121 / 5.2.1 p113「Black Tentacles」 | 官方 PDF 已复核 |
| `cloudkill` | 5 | 2014 进入/开始回合 CON；2024 出现/区域移入/进入/结束回合，每回合一次；两版都每施法者回合移动 10 尺 | `HeavilyObscured`；`on_appear` + `on_enter` + `on_turn_end`；`zone move` 每回合自动 10 尺 | SRD 5.1 p125 / 5.2.1 p116「Cloudkill」 | 官方 PDF 已复核 |
| `insect-plague` | 5 | 2014 20 尺球、CON、4d10 穿刺半伤；2024 伤害与升环相同，只加「每回合一次」，材料改为一只蝗虫。**两版的球体都不移动**（修订：原「区域移动」无原文依据） | `HeavilyObscured`；`on_appear` + `on_enter` + `on_turn_end`；无 `zone move` | SRD 5.1 p157 / 5.2.1 p143「Insect Plague」 | 官方 PDF 已复核 |
| `ice-storm` | 4 | 2014 2d8 钝击 + 4d6 冷冻；2024 2d10 钝击 + 4d6 冷冻；都是 20 尺半径、40 尺高圆柱；冰雹使地面困难地形到你的下回合结束。升环骰由每环 +1d8 改为 +1d10（修订补充，两版 `dice_by_level` 必须分开写） | `DifficultTerrain`；`on_appear`；瞬时法术，用一个剩余 1 回合的地形 zone 表达 | SRD 5.1 p155 / 5.2.1 p141「Ice Storm」 | 官方 PDF 已复核 |
| `guardian-of-faith` | 4 | 2014 8 小时，敌对生物一回合内首次移动到 10 尺内 DEX 豁免；2024 敌人移动或在其回合开始位于 10 尺内都触发，并明示守卫不可被伤害 | `on_enter` + `on_turn_start`；无专注、8 小时 | SRD 5.1 p150 / 5.2.1 p137「Guardian of Faith」 | 官方 PDF 已复核 |
| `wind-wall` | 3 | 2014 3d8 钝击；2024 4d8 钝击；都是 50 尺长、15 尺高、1 尺厚 | `on_appear` + `on_enter` + `on_turn_start` | SRD 5.1 p192 / 5.2.1 p174「Wind Wall」 | 官方 PDF 已复核 |
| `wall-of-force` | 5 | 2014 十块 10 尺面板或半球/球；2024 同样；不可被 Dispel Magic 驱散 | 阻挡几何，不做伤害；`Opaque` 否（隐形） | SRD 5.1/5.2.1「Wall of Force」 | pack 对照 |
| `wall-of-stone` | 5 | 2014 石墙面板，可被破坏；2024 同样 | 阻挡几何 + 结构 HP；比 B2b 范围大，单列 | SRD 5.1/5.2.1「Wall of Stone」 | pack 对照 |
| `antilife-shell` | 5 | 2014 以你为中心 10 尺半径、随你移动；2024 10 尺 Emanation。两版机械一致，只有术语差异 | 阻挡几何；`Opaque` 否；`follow_caster: true` | SRD 5.1 p116 / 5.2.1 p109「Antilife Shell」 | 官方 PDF 已复核 |

**Z 的取舍**：`stinking-cloud`、`sleet-storm`、`black-tentacles`、`cloudkill`、`insect-plague`、`ice-storm`、`guardian-of-faith` 与 B2b 内核高度同构，优先；`plant-growth` 是瞬时区域，不需要专注，适合作为“无专注 zone”的第一个样本；`wall-of-force`/`wall-of-stone`/`antilife-shell` 需要阻挡几何与结构 HP，放在 Z 的最后或单列。

### 12.3 继续 M3 的候选（手动裁定）

按路线图 Phase B 第 4 条的边界，以下类型**不进入**本阶段结构化，继续 `--confirm-manual`：

- **召唤/创造**：`conjure-animals`、`conjure-minor-elementals`、`conjure-woodland-beings`、`conjure-elemental`、`animate-dead`、`animate-objects`、`phantom-steed`、`tiny-hut`、`faithful-hound`、`arcane-hand`、`creation`。
- **变形/替换 statblock**：`polymorph`、`gaseous-form`、`shapechange`（本批次外）、`giant-insect`。
- **幻术/叙事**：`major-image`、`hallucinatory-terrain`、`mislead`、`seeming`、`dream`、`phantasmal-killer`。
- **传送/位面**：`misty-step`（已在手写层）、`dimension-door`、`teleportation-circle`、`plane-shift`（本批次外）、`tree-stride`、`passwall`、`meld-into-stone`。
- **复活/生死**：`revivify`（已在手写层）、`raise-dead`、`reincarnate`。
- **占卜/社交/知识**：`clairvoyance`、`arcane-eye`、`scrying`、`commune`、`commune-with-nature`、`contact-other-plane`、`legend-lore`、`locate-creature`、`sending`、`speak-with-dead`、`speak-with-plants`、`tongues`、`detect-*`（已在手写层）。
- **支配/记忆**：`dominate-beast`、`dominate-person`、`compulsion`、`confusion`、`modify-memory`、`geas`、`bestow-curse`（多选项，先 M3）、`banishment`、`planar-binding`、`magic-circle`、`hallow`、`nondetection`、`private-sanctum`、`secret-chest`、`fabricate`、`stone-shape`、`control-water`、`awaken`、`contingency`（本批次外）。
- **移动/环境能力**：`fly`、`blink`、`water-breathing`、`water-walk`、`freedom-of-movement`（移动规则标志，单列）、`fire-shield`（反击触发，单列）、`wind-wall` 之外的墙类若未列入 Z。

**理由**：这些法术需要新的实体模板、替换 statblock、幻术真伪、传送合法性、复活流程或跨场景记忆；按路线图“复杂叙事、召唤生物、变形、大型幻术、传送与复活类法术继续保持 M3”的边界，不塞进 Batch 2。

### 12.4 分批建议与每个 PR 的要求

| 批次 | 内容 | 数量 | 前置 | 备注 |
|------|------|------|------|------|
| B3a | S 类中风险最低的 3 个：`cone-of-cold`、`greater-invisibility`、`protection-from-energy` | 3 | B1/B2 不阻塞 | 纯数据 + 契约测试；两版同形或差异只在骰表 |
| B3b | S/X 的 13 个：`fear`、`hypnotic-pattern`、`blight`、`slow`、`hold-monster`、`flame-strike`、`mass-cure-wounds`、`vampiric-touch`、`stoneskin`、`greater-restoration`、`remove-curse`、`death-ward`、`beacon-of-hope` | 13 | B3a | 每个都必须写明哪条子句仍 manual；`death-ward`/`vampiric-touch`/`beacon-of-hope` 若小扩展未批准则退回 M3；**`hold-monster` 已用官方 PDF 复核：两版都是目标自己回合结束重复豁免，不需要 `SaveEndsAt` 扩展，可提前并入 B3a；2014 的不死免疫与 30 尺聚簇用 `Note`** |
| B3c | Z 类第一批 7 个：`stinking-cloud`、`sleet-storm`、`black-tentacles`、`cloudkill`、`insect-plague`、`ice-storm`、`guardian-of-faith` | 7 | B2a/B2b 合并且稳定 | 与 B2b 同内核；不改变 B2a 契约 |
| B3d | Z 类第二批：`plant-growth`、`wind-wall`、`wall-of-force`、`wall-of-stone`、`antilife-shell` | 5 | B3c | 阻挡几何/结构 HP 单独立项 |

首批（B3a + B3b）共 16 个，低于 20 的上限。每个 PR 的固定要求：

- **`content check`**：两版各跑一次；新增条目必须有 `spell` 块；升环骰必须落在主伤害/治疗；2014/2024 差异必须能在数据里逐字看出，不能靠引擎分支。
- **契约测试**：每个法术至少 2 个正例（基础施放、升环/多目标）和 2 个负例（非法目标、缺槽、材料、同回合）；持续区域另加 Z 场景的触发/生命周期用例。
- **实现前文本复核**：每个法术的两版 `manual` 全文必须对照官方 SRD 5.1 / 5.2.1 PDF；差异必须能逐字指出（条目名 + 句子），否则该行不得进入数据，退回 `待 PDF 复核` 或 M3。§12.1/§12.2 的 `差异依据` 列是入口条件，不是可选备注。
- **不弱化测试**：不删断言、不加 `#[ignore]`、不改既有期望来迁就新数据。
- **文档**：玩家文档 `LetsPlay/docs/spellcasting.md` 在实现 PR 里更新；本设计文档只在契约变化时更新。
- **版本与章程**：改变规则支持或行为时，同一 PR 更新 `docs/PROJECT-CHARTER.md` 的 Decision Log；版本号按 `docs/versioning.md`，本任务不改。

### 12.5 与路线图 Phase B 第 1、4 条的对应

| 路线图要求 | 本节 | 可核对形式 |
|------------|------|------------|
| 补齐高频 L3–L5 战斗/控制/治疗/防护 | §12.1（S/X）、§12.2（Z） | 每个候选有环级、两版差异、效果与出处 |
| 严格区分 2014/2024 文本差异 | §12.1/§12.2 的“两版差异”列 | 差异只进数据；引擎零 edition 分支 |
| 清理被手写层覆盖的旧条目 | §10.3 第 4 条（`dispel-magic`） | 旧占位删除；`content check` 无重复警告 |
| 复杂叙事/召唤/变形/幻术/传送/复活保持 M3 | §12.3 | 分类清单；不进入首批 |
| 文档与校验 | §12.4 | 每 PR 的 `content check` 与契约测试要求 |

### 12.6 官方 PDF 复核结果与随包文本审计（2026-12-06）

**来源。** 官方 SRD 5.1（OGL 版 PDF，403 页）与官方 SRD 5.2.1（CC-BY-4.0，364 页）。本节只做简短转述并标页码，不抄原文；PDF 不入库。社区转写本（open5e 等）不是逐字原文——`hold-monster` 与随包文本同错、`mass-cure-wounds` 学派误标——只能旁证。

**15 行复核结果。** §12.1 与 §12.2 原先标「待 PDF 复核」的 15 行：

| 结论 | 行数 | 行 |
|------|------|----|
| 差异说法与分类确认（若干行补写了漏掉的次要差异，见各行的「修订补充」） | 12 | `blight`、`slow`、`stoneskin`、`mass-cure-wounds`、`vampiric-touch`、`stinking-cloud`、`sleet-storm`、`cloudkill`、`ice-storm`、`guardian-of-faith`、`wind-wall`、`antilife-shell` |
| 需修正 | 3 | `hold-monster`（版本差异是随包转述造成的假差异；分类由 X 降为 S）、`black-tentacles`（漏了豁免属性 DEX → STR）、`insect-plague`（「区域移动」无原文依据） |

**随包文本审计。** 两版 SRD 法术 pack 共 658 条逐条对照官方 PDF：

| 版本 | 条目 | 正文逐字一致 | 轻微 | 实质性 | 元数据 |
|------|------|--------------|------|--------|--------|
| 2014 | 319 | 266 | 42 | 11 | 3 |
| 2024 | 339 | 330 | 0 | 9 | 1 |

- 随包 `manual` 文本不能当两版差异的依据；实质性出入（如 `fire-shield`、`polymorph`、`true-polymorph`、`heroism` 与 2024 的 9 条表格缺损）由 #495 统一勘误。
- 「随包两版文本一致、但官方两版其实有机械差异」的条目：0 条。
- 怪物、物品等其它 pack 的文本不在这次审计范围内。

**待裁定点（DEC-B3）。** 以下是复核中暴露的实现口径问题；默认做法已定，实现时如要偏离须先更新本节。

| ID | 问题 | 默认做法 |
|----|------|----------|
| DEC-B3-1 | `hold-monster` 2014 对不死生物无效 | 只在 2014 数据里写 `Note`；不做「对某类生物无效」的通用扩展 |
| DEC-B3-2 | `hold-monster` 2014 升环的额外目标须彼此 30 尺内 | `Note`，明示未自动校验 |
| DEC-B3-3 | `blight` 2014「取最大伤害」与 2024「自动失败」不可互推 | 两版数据分开写；表达式若支持取最大则 2014 用表达式，否则 `Note` |
| DEC-B3-4 | `blight`、`mass-cure-wounds` 的不死 / 构装免疫只在 2014 存在 | 2014 数据写 `Note`，两版不共用目标过滤 |
| DEC-B3-5 | `sleet-storm` 2014 的维持专注是独立豁免 | 先记 `Note`；「区域内专注者额外豁免」若要自动化另立契约 |
| DEC-B3-6 | `black-tentacles` 2014 挣脱可任选力量或敏捷 | 用 `Choice` 给两个 `Check`（力量 / 敏捷） |
| DEC-B3-7 | `stoneskin` 2014 的抗性只对非魔法攻击 | 需要 `ModifierFilter.magical` 小扩展；2024 不需要 |
| DEC-B3-8 | `stinking-cloud` 2014「完全在云内」与风速消散表 | 「完全在云内」按格子成员判定近似；风速表记 `Note` |
| DEC-B3-9 | `cloudkill` 的移动方向与「下沉」 | 平面网格上按「远离施法者」移动；地形高差记 `Note` |
| DEC-B3-10 | `insect-plague` / `cloudkill` 2024 的「每回合一次」 | 由区域内核的 `fired` 提供（§11.2），不需要新开关 |
| DEC-B3-11 | `ice-storm` 升环骰型两版不同 | 两版各写各的 `dice_by_level` |
| DEC-B3-12 | `antilife-shell` 2024 的 Emanation 是否等同 2014 的「随你移动」 | 等同：`follow_caster: true` |
| DEC-B3-13 | `guardian-of-faith` 的守卫是否可被攻击 | 守卫不是生物，只做触发器；两版行为不分叉 |

## 13. 参考

- 协作契约：[../AGENTS.md](../AGENTS.md)
- 设计目标：[PLAN.md](PLAN.md)
- 项目章程：[PROJECT-CHARTER.md](PROJECT-CHARTER.md)
- 版本规则：[versioning.md](versioning.md)
- 变更日志：[../CHANGELOG.md](../CHANGELOG.md)
- 引擎施法：[../tools/combat-sim/src/engine.rs](../tools/combat-sim/src/engine.rs)
- 引擎 CLI：[../tools/combat-sim/src/cli.rs](../tools/combat-sim/src/cli.rs)
- 内容 schema：[../tools/combat-sim/src/content/schema.rs](../tools/combat-sim/src/content/schema.rs)
- 内容加载：[../tools/combat-sim/src/content/loader.rs](../tools/combat-sim/src/content/loader.rs)
- 状态与能力查找：[../tools/combat-sim/src/state.rs](../tools/combat-sim/src/state.rs)
- SRD 转换：[../tools/combat-sim/src/srd.rs](../tools/combat-sim/src/srd.rs)
- SRD pack 导入：[../tools/combat-sim/src/srd_pack.rs](../tools/combat-sim/src/srd_pack.rs)
- 现有 Ready 设计（专注/预付参考）：[../tools/combat-sim/docs/COMBAT-READY.md](../tools/combat-sim/docs/COMBAT-READY.md)
- `talkdnd` 建卡：[../tools/talkdnd/src/chargen.rs](../tools/talkdnd/src/chargen.rs)
- `talkdnd` 职业数据：[../tools/talkdnd/src/classdata.rs](../tools/talkdnd/src/classdata.rs)
- `talkdnd` 角色卡：[../tools/talkdnd/src/charsheet.rs](../tools/talkdnd/src/charsheet.rs)
- `talkdnd` 升级重算：[../tools/talkdnd/src/progress.rs](../tools/talkdnd/src/progress.rs)
- `talkdnd` 存档迁移：[../tools/talkdnd/src/migrate.rs](../tools/talkdnd/src/migrate.rs)
- `talkdnd` 知识 API（SRD 索引边界）：[../tools/talkdnd/src/knowledge.rs](../tools/talkdnd/src/knowledge.rs)
- 2014 法术数据：[../LetsPlay/Rules/combat/2014/spells.yaml](../LetsPlay/Rules/combat/2014/spells.yaml)
- 2024 法术数据：[../LetsPlay/Rules/combat/2024/spells.yaml](../LetsPlay/Rules/combat/2024/spells.yaml)
- 2014 职业/法术 SRD pack：[../LetsPlay/Rules/combat/2014/srd/srd-5.1-classes.pack.json](../LetsPlay/Rules/combat/2014/srd/srd-5.1-classes.pack.json)、[../LetsPlay/Rules/combat/2014/srd/srd-5.1-spells.pack.json](../LetsPlay/Rules/combat/2014/srd/srd-5.1-spells.pack.json)
- 2024 职业/法术 SRD pack：[../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-classes.pack.json](../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-classes.pack.json)、[../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json](../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json)
- DM 战斗参考：[../LetsPlay/docs/combat.md](../LetsPlay/docs/combat.md)
- 角色数据参考：[../LetsPlay/docs/character-data.md](../LetsPlay/docs/character-data.md)
- 建卡参考：[../LetsPlay/docs/chargen.md](../LetsPlay/docs/chargen.md)
- 存档布局：[../LetsPlay/docs/layout.md](../LetsPlay/docs/layout.md)
