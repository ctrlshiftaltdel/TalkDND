# SPELLCASTING §6 任务拆分归档（v1.6 任务书）

> 本文件是 `docs/SPELLCASTING.md` 原 §6.2–6.4 的原文，于 2026-12-07 原样搬出（只搬运，不改写）。
> 原因：主文档已接近 300 KiB 的检漏上限（`tools/talkdnd-dev/src/leaks.rs::PROSE_BYTE_LIMIT`），
> 而 T1–T5 的任务书已随 v1.6 交付，历史价值大于日常参考价值。
> 当前的分包与门禁以 `docs/SPELLCASTING.md` §11.7 与 `docs/PROJECT-CHARTER.md` 为准。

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
