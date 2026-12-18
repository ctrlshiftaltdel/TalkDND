# 法术元数据（v1.6 T1 / TASK-0122，T4 / TASK-0126 补结算）

> 状态：T1 已实现——`Ability` 的可选 `spell` 元数据块、SRD 导入填充与 `content check` 规则。
> T4（TASK-0126）已实现施法结算，见本文 §7：`cast`/`use` 的 `--slot` 扣槽与升环骰表、戏法成长、契约槽/Mystic Arcanum、材料声明与分钟/小时拒绝。
> T5（TASK-0127）已补数据与文档：手写 `spells.yaml` 的 17（2014）/18（2024）个法术带完整 `spell` 元数据与结构化效果，玩家/DM 文档见 `LetsPlay/docs/spellcasting.md`；tracked SRD pack 整体仍未重新生成（见 §3）。
> 2026-12-05（Batch 1）：两版手写 `spells.yaml` 进一步扩充至 51（2014）/ 54（2024）个 L0–3 法术（含两版 Counterspell 与高频战斗法术，并在 `2014/srd/srd-spells.yaml` 移除被覆盖的同名条目）。
> TASK-0170（#335）在两版随包 SRD 包里各补了 Counterspell、Dispel Magic 两个样本的只读 `spell_catalog` 元数据（见 §3.1），不接入自动反制/解除结算，也不改变原有扣槽路径。
> 设计权威是 `docs/SPELLCASTING.md` §2 与 §5（本文是其操作说明，不另立规则）。
> **当前状态提示（2026-12-18）**：`#373` 已为两版 tracked SRD pack 的全部法术（319 / 339 条）补齐只读 `spell_catalog`，且 Batch 1–3 与 Wave B6–B15 已将结构化法术扩充至 138（2014）/ 139（2024）个；下文 §3 / §3.1 / §5 中“仅有 2 条样本”的描述仅保留为 T1–T5 / TASK-0170 历史快照，最新边界见 `docs/SPELLCASTING.md` 与 `LetsPlay/docs/spellcasting.md`。

## 1. 模型：`Ability` + 可选 `spell` / `spell_catalog` 块

法术在 combat-sim 中仍然是普通的 `Ability`（`tools/combat-sim/src/content/schema.rs`）。法术**不**有独立类型、独立 id 空间或第二套执行器；v1.6 采用的是在 `Ability` 上加一个可选嵌套块：

```yaml
id: fireball
activation: action
cost: {resource: spell-slot-3, amount: 1}
slot_level: 3
spell:
  level: 3
  school: evocation
  casting_time: {amount: 1, unit: action}
  components: {verbal: true, somatic: true}
  ritual: false
  range_text: "150 feet"
  duration_text: Instantaneous
  upcast:
    text: "...using a higher-level slot..."
    dice_by_level: {4: 9d6, 5: 10d6}
```

要点：

- `spell: Option<SpellMeta>`，`#[serde(default, skip_serializing_if = "Option::is_none")]`。没有 `spell` 的旧 YAML、旧 pack、旧角色卡按 `None` 原样加载，序列化不出现空 `spell` 字段；执行路径（`use`/`cast`/`resolve_ability`）只读这个块。
- `spell_catalog: Option<SpellMeta>`：可选、只读的目录元数据，结构与 `spell` 完全相同。**引擎从不读取它**——它不触发施法计划、不改扣费、不改退出码，只供目录查询与校验；`content check` 用与 `spell` 同一套规则校验它。两个块可同时出现，但内容必须一致，不一致是 error。读取器接受不带该字段的旧 pack；旧二进制遇到该字段同样失败关闭。
- `Ability` 的既有字段继续承担执行语义：`activation`（动作经济）、`cost`/`slot_level`（法术位成本与基础环级）、`range`（引擎距离，Touch=5、Self=0）、`concentration`、`effects`、`manual`。`spell` 与 `spell_catalog` 块只存描述性元数据，不复制执行字段。
- 所有 `SpellMeta` 字段都有 serde 默认值；可选字段（`school`、`range_text`、`duration_text`、`upcast`、`cantrip_scaling`、`classes`）省略时不出现在序列化输出里。`components.material` 缺省时整个 `material` 键省略。
- 新结构体带 `deny_unknown_fields`：旧二进制读含 `spell` 或 `spell_catalog` 的新 pack 会直接报错（失败关闭）。pack 与二进制同版本发布；FULL pack 由玩家本机构建。

## 2. 字段定义

| 字段 | 类型 | 含义 |
|------|------|------|
| `level` | `u8` | 0 = 戏法，1–9 = 有环法术 |
| `school` | `Option<SpellSchool>` | 八大学派（abjuration/conjuration/divination/enchantment/evocation/illusion/necromancy/transmutation）；未知学派省略 |
| `casting_time` | `CastingTime { amount: Option<u32>, unit }` | `unit` ∈ action / bonus_action / reaction / minute / hour / special；`amount` 为数字部分（`special` 无数字） |
| `components` | `SpellComponents { verbal, somatic, material }` | V/S 布尔；`material: MaterialComponent { text, cost_gp?, consumed }` |
| `ritual` | `bool` | 是否可仪式施法（资格判定属 talkdnd/版本规则，不在引擎里） |
| `range_text` | `Option<String>` | 展示用范围文本（`Touch`、`Self (60-foot cone)`、`Sight`） |
| `duration_text` | `Option<String>` | 展示用持续时间文本（`Instantaneous`、`Up to 1 minute`） |
| `upcast` | `Option<UpcastSpec>` | 升环表：`text`（展示）+ `dice_by_level: BTreeMap<u8, String>`（槽位环级 → 主伤害/治疗骰） |
| `cantrip_scaling` | `Option<CantripScaling>` | 戏法成长表：`text` + `dice_by_character_level: BTreeMap<u8, String>`（角色等级 5/11/17） |
| `classes` | `Vec<String>` | 收录该法术的职业 id 列表；空 = 未按职业收录 |

约定：

- 分钟/小时施法时间写在 `casting_time`（`unit: minute` / `hour`），而 `activation` 仍按旧规则映射（bonus/reaction，其余一律 `action`）。分钟/小时法术的 `activation: action` 只是目录值，不是战斗动作；战斗内施法是否拒绝长施法是所有者决策 D-11，T4 之前不强制。
- `upcast`/`cantrip_scaling` 的骰子表达式做了与 effect 骰一致的规范化：去空格、`MOD` 写成 `{spell_mod}`。T4 施法结算将直接按 `slot_level` / 角色等级查表替换主伤害/治疗骰。
- `dice_by_level` 的 key 应覆盖 `[level, 9]`；`cantrip_scaling` 的 key 覆盖成长等级（5/11/17）。表缺环时 T4 按失败关闭处理，不猜。

## 3. SRD 导入来源

导入链：上游 5e-database JSON → `srd_pack::import_spells` → `srd.rs::spell` → pack 的 `abilities` 列表（pack id `srd-<ver>-spells`）。

`srd.rs::spell` 在上游字段存在时填充 `spell` 块：

| 上游字段 | 写入 |
|----------|------|
| `level` | `spell.level` |
| `school.index` | `spell.school`（仅当是八大学派之一，否则省略） |
| `casting_time` | `spell.casting_time`（分钟/小时映射到对应 unit；旧 `activation` 映射不变） |
| `components` + `material` | `spell.components`（V/S 布尔；`material` 文本进 `material.text`，价格/消耗待 T5 数据任务补） |
| `ritual` | `spell.ritual` |
| `range` / `duration` | `range_text` / `duration_text`（同时保留旧 `manual` 文本与数值 `range`） |
| `higher_level` | `upcast.text`；骰表取 `damage.damage_at_slot_level`（否则 `heal_at_slot_level`） |
| `damage.damage_at_character_level`（仅 level 0） | `cantrip_scaling.dice_by_character_level` |

缺失字段保持默认/省略，导入不 panic。`import_spells` 的输出形状不变（仍是 pack 的 `abilities`；旧字段与 `manual` 不变），条目 id、排序、去重与覆盖顺序都不变。带 `spell` 的 pack 重新生成后 `content_hash` 会变化——这是预期的，不要为保持 hash 而省略字段。导入器只写 `spell`（结算元数据）；`spell_catalog` 是手工数据载体，用于“有目录、无结算”的样本（§3.1），不是整体重新生成的默认输出。

**tracked pack 仍未整体重新生成**：仓库里的 `LetsPlay/Rules/combat/<edition>/srd/srd-*.pack.json` 里，除 TASK-0170（#335）的两条 `spell_catalog` 样本（见 §3.1）外没有 `spell` 或 `spell_catalog` 块；`content check` 对其余带 `spell` tag 的条目仍给 legacy warning，不阻止运行。手写 `spells.yaml` 覆盖层自 T5（TASK-0127）起为全部 17（2014）/18（2024）个法术补齐 `spell` 元数据：数值对照 SRD 文本与 5e-database JSON，职业表反向取自 `tools/talkdnd/data/classes-<edition>.yaml`（D-2 唯一来源）。升环若不是主伤害/治疗骰表（多发魔矢、多目标、2014 睡眠 HP 池）或主效果未结构化（moonbeam、spirit guardians 的持续区域），刻意**不写** `upcast` 块——只有文本没有骰表的 `upcast` 块会让高环 `cast` 失败关闭；这些升环留在 manual（`UPCAST NOT MODELED`）。

### 3.1 Counterspell / Dispel Magic 随包样本（TASK-0170 / #335）

两版 spells pack 里只有这两个 id 带 `spell_catalog` 块（2014：`srd-5.1-spells` 2/319；2024：`srd-5.2.1-spells` 2/339），两个 id 的 `spell` 块都为空；其余条目、id、排序与其他字段不变。取值逐版对照公开 SRD：5.1 的法术条目与其职业法术表、5.2.1 条目的内联职业行；职业 id 与 `classes-<edition>.yaml` 一致（2014 Dispel Magic 7 个职业，2024 多一个 Ranger；Counterspell 两版都是 Sorcerer/Warlock/Wizard）。

| 字段 | 2014 Counterspell | 2024 Counterspell | 2014 Dispel Magic | 2024 Dispel Magic |
|---|---|---|---|---|
| `casting_time` | 1 reaction | 1 reaction | 1 action | 1 action |
| `components` | S | S | V, S | V, S |
| `range_text` | 60 feet | 60 feet | 120 feet | 120 feet |
| `duration_text` | Instantaneous | Instantaneous | Instantaneous | Instantaneous |

三条约定：

- **不写 `upcast`**：两个法术的升环条款（2014 两版都有、2024 Dispel Magic 有、2024 Counterspell 无）不是主伤害/治疗骰表，写上只有 `text` 的 `upcast` 会让高环 `cast` 按 D-6 失败关闭；文本已经在 `manual` 里。
- **机器结算覆盖为 0**：四个样本的 `effects` 仍是单条 note、`ai.role: none`，`cast` 走既有人工确认，反制/解除的结果由 DM 裁定，本次不新增任何自动化。
- **目录元数据不进入结算**：`spell_catalog` 不被引擎读取，所以两版的公开施法入口都与加元数据之前完全一致——基础环扣 `spell-slot-3` 并要求 `--confirm-manual`；`--slot 4` 只设上下文、仍扣 `spell-slot-3`；`--slot 2` 不被拒绝；日志中没有 `UPCAST NOT MODELED`。

**2014 运行时仍是手写覆盖层**：`2014/srd/srd-spells.yaml` 在 pack 之后加载并按 id 覆盖，所以 2014 层解析到的是旧 YAML 条目（`spell` 与 `spell_catalog` 都为空、保持 legacy warning）；pack-only 库（`--lib` 指向含 pack 的目录）才显示 `spell_catalog`。2024 没有这层覆盖，运行时条目直接带 `spell_catalog`，但 `spell` 仍为空，因此走旧施法路径。这是既有的分层优先级，本次不改变。

## 4. `content check` 规则

`content check`（`tools/combat-sim/src/content/check.rs`）对**带 `spell` 或 `spell_catalog` 块**的 ability 启用同一套法术检查；两个块都不存在的旧内容不产生 error，只有下面第一条 warning。两个块同时存在时，内容必须一致；不一致单独报 error。错误等级：

| 检查 | 等级 |
|------|------|
| 有 `spell` tag（精确等于 `spell`）但 `spell` 与 `spell_catalog` 都不存在（旧数据缺口，不阻止运行） | warning |
| `spell` 与 `spell_catalog` 同时存在且内容不一致 | **error** |
| 块内 `level` 与 `slot_level` 不一致（cantrip 期望无 `slot_level` 或为 0） | **error** |
| 有环法术的 `cost.resource` ≠ `spell-slot-{level}`，或缺失 `cost`（契约/特殊资源由角色卡 `AbilityRef.cost` 运行时覆盖表达，数据定义侧不豁免） | **error** |
| 块内 `upcast.dice_by_level` 的 key < `level` 或 > 9 | **error** |
| 块内 `components.material` 有 `cost_gp` 或 `consumed` 但 `text` 为空 | **error** |
| 块内 `cantrip_scaling.dice_by_character_level` 的 key 为 0（key 必须 ≥ 1；设计未定义上限，不猜） | **error** |
| 块内 `cantrip_scaling` 存在但未覆盖角色等级 5/11/17（缺哪个列哪个） | warning |
| 块内 `school` 与学派 tag 不一致（有学派 tag 且与 `school` 不同） | warning |
| 块内 `ritual` 与 `ritual` tag 不一致（两个方向都算） | warning |

tag 是旧兼容层，不承担语义，所以不一致只给 warning；字段与执行语义相关，不一致是 error。没有 `spell` tag 的普通能力完全不受这些检查影响；`cantrip_scaling` 不存在时不报覆盖缺口。两个块内容相同时只校验一次，避免重复告警。

## 5. 与旧内容的关系

- **旧 pack / 旧 YAML**：无 `spell` 与 `spell_catalog` 字段 → 均为 `None`，加载、校验、执行与 v1.5 完全一致。
- **旧二进制读新 pack**：`deny_unknown_fields` 拒绝 `spell` 或 `spell_catalog`——失败关闭，发布说明需写明 pack 与二进制同版本。
- **`content show` / `content list`**：`show` 直接输出 ability JSON，带 `spell` 或 `spell_catalog` 的条目会包含对应块；为 `None` 时不出现。
- **T4 结算（TASK-0126）**：带 `spell` 块的能力在 `cast`/`use` 时按 §7 结算；只有 `spell_catalog` 或两个块都没有的能力行为逐字节不变。tracked pack 里只有 §3.1 的两条 `spell_catalog` 样本，没有 `spell` 块，继续走旧路径。

## 6. 测试位置

- `tools/combat-sim/tests/srd.rs`：导入映射（完整法术、分钟/小时、戏法成长、未知学派、缺失字段、旧字段不变、反序列化）。
- `tools/combat-sim/tests/srd_pack.rs`：pack 导入后 `abilities` 形状、元数据字段与加载往返；两版 `spell_catalog` 样本的字段、覆盖集合、`spell` 为空的精确断言，以及 2014 手写覆盖层 / 2024 pack 的运行时来源。
- `tools/combat-sim/tests/content.rs`：serde 分层（旧 YAML 往返、部分字段默认值、完整往返）与 `content check` 错误/警告矩阵；`spell_catalog` 单独校验、两个块相等时通过、不一致时报错。
- `tools/combat-sim/tests/spell_data.rs`（T5）：两版手写 17/18 法术的元数据全字段、升环/戏法骰表、覆盖矩阵结构化样本（attack/save half/auto damage/heal/condition/forced move）与 2014/2024 数据差异；配套调整 `real_content.rs` 的 2024 面积覆盖测试——手写层自 T5 起有意与 pack 分叉，测试保留 pack 条目叠加冻结 `AreaSpec` 后的整 `Ability` 相等断言，只对 `spell` 元数据（断言存在，全字段由 `spell_data.rs` 覆盖）、四个一次性 AoE 的结构化 Save（豁免属性/`{spell_dc}`/成功减半/`on_fail` 首项 SRD 伤害骰与类型/Thunderwave 另推离 10 尺/无多余效果）与 Moonbeam/Spirit Guardians 的持续区域 `todo`（逐字断言）先单独精确断言再两侧归一化，其余字段仍逐项比较（pack 条目仍须可解析且 id 一致）。
- `tools/combat-sim/tests/combat_spells.rs`（T4）：合成内容的施法结算矩阵（扣槽、升环骰、契约槽、arcanum、戏法成长、材料、分钟/小时、旧行为回归、Ready 预付）。
- `tools/combat-sim/tests/cli.rs`（T4 追加）：真实二进制端到端（`cast --slot`/`--material`/`--ignore-components`、分钟拒绝、旧 `--slot` 语义）。

## 7. 施法结算（T4 / TASK-0126）

`combat-sim cast <谁> <法术> [目标...] [--slot N] [--material TEXT] [--ignore-components]` 与 `use` 是唯一施法入口：两条命令都进入 `engine::use_ability` → `use_resolved_ability`，AI 与嵌套效果也走同一执行器。所有新检查只作用于带 `spell` 块的能力；只有 `spell_catalog` 或没有 `spell` 块的能力（含旧 `--slot` 语义：只设上下文、不换扣费资源）逐字节不变。校验全部发生在任何状态修改之前，失败不消耗动作或资源、不保存 state。

| 规则 | 行为 |
|------|------|
| `--slot N` | 校验 `N ≥ spell.level` 且 `N ≤ 9`（戏法拒绝）；扣费资源覆盖为 `spell-slot-N`（覆盖 `Ability.cost`/`AbilityRef.cost`）；`{slot_level}` 上下文 = N |
| `upcast.dice_by_level` | 表中有 N → 只替换主伤害/治疗骰：`Attack.damage[0]`、`Save.on_fail` 第一个 `Damage`、或 `Heal`；表缺 N 且 N > 基础环 → 失败关闭；无 `upcast` 块且 N > 基础环 → 允许但记 `UPCAST NOT MODELED` |
| `cantrip_scaling` | 戏法无槽：按施法者 `creature.level` 取不超过它的最大键；无表或等级低于首键 → 基础骰 |
| 契约施法者 | ref 成本被 `spells sync` 覆盖为 `spell-slot-L`（L ≠ 基础环）→ 按 L 扣 1 槽、`{slot_level}` = L、骰表按 L 选；`--slot` 拒绝 |
| Mystic Arcanum | ref 成本为 `arcanum-N` → 消耗 `arcanum-N`、不扣法术位、`{slot_level}` = N、不加骰；`--slot` 拒绝 |
| 材料（D-3/D-4） | `material.cost_gp` 或 `consumed` 时必须给非空 `--material`，否则失败；`--material` 只原样声明（不匹配文本、不查库存）并写 `MATERIAL DECLARED`；`consumed` 另写 `MATERIAL CONSUMED`；`--ignore-components` 是 DM 越权，成功但写 `COMPONENTS IGNORED` |
| `casting_time`（D-11） | `minute`/`hour` 在战斗内失败关闭拒绝，错误指向战斗外手动/仪式流程；`action`/`bonus_action`/`reaction` 不变 |
| 专注/Ready | `--slot`/升环不改变 `begin_concentration` 与打断检定；Ready 仍按 setup 预付（含 ref 成本覆盖），触发时不重复校验 |

组件声明日志行（施放成功后出现）：`MATERIAL DECLARED: <文本>`、`MATERIAL CONSUMED: <文本>`、`COMPONENTS IGNORED: `<法术>` ...`、`UPCAST NOT MODELED: ...`。`use` 命令与 `cast` 接受同一组新参数（`--material`、`--ignore-components`），因为两者共用执行器。

## 8. Counterspell 自动结算（CS-1..CS-4 已交付）

> 设计权威是 [`docs/SPELLCASTING.md` §9](../../../docs/SPELLCASTING.md)（`DEC-A..G` 均已按推荐方案 A 落定并实现）。

### 8.1 运行时状态

| 版本 | 运行时条目来源 | `spell` | `spell_catalog` | 结算 |
|------|----------------|---------|-----------------|------|
| 2014 | `2014/spells.yaml` 手写覆盖层（`id: counterspell`，`on_spell_cast` + `interrupt_spell`） | 有 | 空 | 自动结算（≤3 环或 ≤ 反制槽自动成功，否则施法属性检定 DC 10+环级；不退目标槽） |
| 2024 | `2024/spells.yaml` 手写覆盖层（`id: counterspell`，`source_has_any_component` + `interrupt_spell`） | 有 | 空 | 自动结算（须目标含 V/S/M 成分；目标 CON 豁免 DC `{spell_dc}`；失败则退目标槽并清除同回合用槽标记） |

### 8.2 契约要求引擎新增的三样东西

只有三项，其余全部复用既有结构（`Ability` / `Trigger` / `Predicate` / `Effect` / `spend_cost` / `spend_reaction` / 反应窗口）：

1. `TriggerWhen::OnSpellCast`（`on_spell_cast`）：新增事件值。现有 `TriggerWhen`（`src/content/schema.rs:2093`）只有防御型事件，`try_defensive_reaction`（`src/engine/triggers.rs:92`）把事件主体当作持有者；`on_spell_cast` 的持有者是**旁观者**，必须在 `use_resolved_ability`（`src/engine/abilities.rs:417`）的扣费之后、`record_spell_turn` / `begin_concentration` / `apply_effects` 之前单独开一个钩子。
2. `Predicate::SourceHasAnyComponent`（`source_has_any_component`）：只给 2024 数据用（被反制法术必须有 V/S/M 成分）。
3. `Effect::InterruptSpell(InterruptSpellEffect)`：`auto_max_level` / `scale_with_slot` / `check` / `save` / `cancel{refund_slot, waste_action, clear_turn_marker}`。规则差异全部由这两份数据表达，引擎不写 edition 分支。

数据形状（两版各一段，完整字段见设计文档 §9.3）：

```yaml
# 2014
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
```

```yaml
# 2024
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

### 8.3 与既有机制的关系

| 机制 | 契约用法 | 位置 |
|------|----------|------|
| 反应经济 | 每轮一次；`take` 才 `spend_reaction`，`pass` 零成本 | `src/state.rs:681`、`src/engine/attack.rs:1281` |
| PC 待确认 | 沿用 `reaction <id> take` / `reaction <id> pass`；一次只开一个窗口，链式按 LIFO 重放 | `src/reactions.rs:16`、`src/engine/movement.rs:824` |
| 重复 / 过期确认 | 窗口不匹配 → `pending reaction no longer matches …; state unchanged`，状态零变化 | `src/reactions.rs:128` |
| 原骰复用 | 判定骰在 `take` 之后才投，进 `rolls`；重放按前缀复现，不重掷 | `src/reactions.rs` 的 `ReplayDice` |
| 同回合限制 | 反制本身也过 `check_spell_turn`；2024 退款要撤掉本回合的槽记录 | `src/engine/abilities.rs:19`、`:74`、`:587` |
| Ready / 长施法 | 都产生同一施法事件；退款语义见设计文档 DEC-C / DEC-B | `src/engine/ready.rs`、`src/long_cast.rs` |

### 8.4 交付顺序

`CS-1`（事件 + 钩子 + 效果，合成内容）→ `CS-2`（两版真实数据与内容回归）/ `CS-3`（PC 窗口、重放、链）→ `CS-4`（Ready / 长施法 / 旧状态兼容）。四个任务各自带正负用例，路径不重叠；每个改变行为的 PR 同 PR 更新 `docs/PROJECT-CHARTER.md`。冻结的逐条规则矩阵、S-1..S-18 场景与 DEC/U 清单只在设计文档 §9，本文不重复。
