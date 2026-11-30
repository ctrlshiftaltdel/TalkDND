# DM Harness 设计（候选路径）

> 本文件是 [#351](https://github.com/ctrlshiftaltdel/TalkDND/issues/351) P0 的候选设计路径。目前只包含 [#358](https://github.com/ctrlshiftaltdel/TalkDND/issues/358) 交付的「现有 CLI 自动化设置与审计」章节：它只记录现状与实测证据，不决定 UI、Harness 权限、工具协议、认证或持久化。后续章节由后续任务按需补充。

## 现有 CLI 自动化设置与审计

本节盘点现有 `talkdnd` CLI 的自动化开关（#218，TASK-0111）如何解析、拒绝与留痕，供下游 DM Harness 在已批准的玩家控制边界上接线时对照。审阅对象是本分支合并最新 main 之后的代码：`talkdnd` 源码（`tools/talkdnd/src/settings.rs`、`tools/talkdnd/src/migrate.rs`、`tools/talkdnd/src/save.rs`、`tools/talkdnd/src/start.rs`、`tools/talkdnd/src/lib.rs`、`tools/talkdnd/src/main.rs`）、门注册表（`tools/advancement-lock/src/lib.rs`）、CLI 合成回归（`tools/talkdnd/tests/automation.rs`）与两份现有文档（[LetsPlay 的自动化参考](../LetsPlay/docs/automation.md)、[工具侧 AUTOMATION.md](../tools/talkdnd/docs/AUTOMATION.md)）。相对最初规划基线 `3aaf02eb`，main 期间合入的成长协议与本任务无关：`tools/talkdnd/src/settings.rs`、`save.rs`、`start.rs`、`main.rs`、`tools/talkdnd/tests/automation.rs`、`tools/advancement-lock/src/lib.rs` 与 `tools/combat-sim/src/fsutil.rs` 自基线起未变；有变化的是新增 `advancement_*.rs`、`migrate.rs` 的 `admission_verdict` 可见性（`fn` → `pub(crate)`）、`progress.rs` 的 `spell_ability` 可见性，以及 `lib.rs` 里新增的成长命令分派（`Cli::parse_from` 仍在 `lib.rs:1250-1251`）。节内所有行号都在交付 head 上逐条复核。

证据口径：拒绝路径、优先级与隐私断言来自现有合成回归（fixture 无真实存档、秘密或书籍文本），并在本机（Windows `x86_64-pc-windows-msvc`，rustc 1.100.1）对交付 head 实跑了定向用例 `cargo test --manifest-path tools/talkdnd/Cargo.toml --test automation`；同 head CI 提供 Linux / macOS / Windows 三平台的完整 `cargo test` 结果，其中 `cfg(unix)` 的只读目录用例**只在 Linux 与 macOS 运行并实测通过，Windows 未运行**（Windows 上是 9 个用例而不是 10 个）。每个具体命令、退出码与 CI 运行链接记在 PR #359 的证据矩阵里；本节不声称未实测的退出码或未实测的失败终态。

### 六类固定设置与三个级别

自动化开关是每存档一份的设置，存放在 `Saves/<slot>/save-meta.yaml` 的 `settings.automation` 块（on-disk `version: 1`），没有第二份设置文件。它只决定"何时提示、询问或代结算"，不改变规则、骰子、战斗 AI 默认策略或存档结构语义；所有骰子仍由程序掷出并写入 `rolls.log`。

三个级别是固定枚举（`migrate.rs:226-261`）：`manual`（手动：不主动做，玩家明确要求才做）、`assisted`（辅助：主动推进但把玩家留在环里，先问/先警告）、`auto`（自动：直接做完并照常记日志）。其他取值被 `Level::parse` 拒绝。

六个固定类别、默认值与玩家自有标记（`AUTOMATION_CATEGORIES`，`migrate.rs:293-336`）：

| 类别 | 中文名 | 默认 | 玩家自有（禁 auto） | 管什么 |
|------|--------|------|--------------------|--------|
| `resolution` | 结算 | `auto` | 否 | 检定、伤害、HP/资源记账等没有玩家选择的结算 |
| `combat` | 战斗流程 | `auto` | 否 | 先攻、怪物回合、条件与移动等战斗流程 |
| `npc` | NPC 对话 | `assisted` | 否 | NPC 的台词、语气与临场反应，DM 演绎后可被玩家打断 |
| `player_choice` | 玩家选择 | `assisted` | 是 | 属于玩家角色的决定与选项，只能询问或手动，不能自动代做 |
| `reaction` | 玩家反应 | `assisted` | 是 | 护盾术、幸运、激励、借机攻击等玩家反应，只能询问或手动 |
| `near_limit` | 接近上限 | `assisted` | 否 | HP 见底、法术位/资源将尽、力竭或负重接近上限时先警告 |

默认值遵循章程自动化原则：无选择的结算自动、玩家选择先问、接近上限先警告。`player_choice` 与 `reaction` 的 `player_owned: true` 是数据模型的一部分，`auto` 在写入与加载两侧都被拒绝（见下文「拒绝与失败关闭行为」）。

来源如何展示：`settings automation show` 逐类别写 `- <name>（<中文名>）：<level> — 来源：<存档默认 | 场景 <id> | 遭遇 <id>>`（`settings.rs:151-157` 的 `Source::describe` 与 `settings.rs:252-322` 的 `automation_lines`）；无上下文时另列出存档默认的六类、全部场景/遭遇覆盖及各类别的说明注记。裸 `settings` 与 `talkdnd start` 摘要各输出一行确定性摘要（`automation_digest`，`settings.rs:231-247`）：当前场景的逐类生效值、覆盖数量与查看来源的提示。骰子显示 `settings.dice_display` 是独立的旧开关，默认开，行为保持不变（`settings.rs:33-89`）。

### 三层优先级与缺失回退（同一合成存档）

一个存档有三层：存档默认（`automation.default`）、场景覆盖（`automation.scenes`，按场景 id）、遭遇覆盖（`automation.encounters`，按遭遇 id）；覆盖只写被改的类别，其余继承上一层。生效顺序是**遭遇 > 场景 > 存档默认**（`settings.rs:179-227` 的 `resolve`；`show` 输出首行也标明该顺序）。

以下例子来自 CLI 合成回归 `precedence_is_encounter_then_scene_then_save_default`（`tests/automation.rs:165-329`）使用的同一个合成存档：`Saves/2030-02-01-01`，经由 `combat/campaign.yaml` 挂冒险 `test-adventure`（场景 `crypt-entry`、遭遇 `goblin-ambush` 且声明链接场景 `crypt-entry`，fixture 见 `tests/automation.rs:55-75`）：

1. 设置 `npc=manual`（场景 `crypt-entry`）、`combat=assisted`（遭遇 `goblin-ambush`）、`near_limit=auto`（场景 `crypt-entry`）。
2. `show --encounter goblin-ambush` 逐类给出：`combat` 取遭遇覆盖 `assisted`（来源：遭遇 goblin-ambush）；`npc` 无遭遇覆盖，回落到遭遇链接的场景覆盖 `manual`（来源：场景 crypt-entry）；`resolution` 两层都未覆盖，回落存档默认 `auto`（来源：存档默认）。回归逐行断言这三条。
3. 缺失回退（向下兼容地剥层）：`reset npc --scene crypt-entry` 删除场景覆盖后，`npc` 显示回落到存档默认 `assisted`（回归断言 `manual → 未覆盖` 与回落值）；`reset all --encounter goblin-ambush` 清空遭遇覆盖后，`combat` 回落到存档默认 `auto`。
4. 场景层的取法：展示某个遭遇时，场景层 id 取遭遇声明的链接场景；只有遭遇未声明链接时才用显式传入的 `--scene`（`settings.rs:176-185` 与 `settings.rs:279-281`）。`show` 允许同时传 `--scene` 与 `--encounter`（遭遇链接优先）；`set`/`reset` 则拒绝两者同用。
5. 存档默认缺某类别时，`default_level` 依次回退到类别章程默认（`migrate.rs:392-398`）；`fill_defaults` 在 set/reset 写入前与迁移步骤中把缺的类别补成章程默认（`migrate.rs:384-390`、`migrate.rs:1244`）。整个 `default` 映射为空则加载拒绝（`migrate.rs:449-453`）。无 `save-meta.yaml` 时 `settings::get` 回落到全默认（`settings.rs:25-31`），而 `automation_lines` 显式报错。

单元测试 `precedence_and_player_owned_levels`（`settings.rs:962-993`）以纯数据复核同一条优先链与玩家自有禁 auto 的 `check()` 拒绝。

### 拒绝与失败关闭行为

错误分两类，不能合并成"统一退出码"：

- **参数解析错误**：由 clap 在 `Cli::parse_from`（`lib.rs:1250-1251`）处拒绝，发生在任何应用代码之前，报错文本与退出码都来自 clap，不走 `main.rs` 的路径。
- **应用错误**：`talkdnd::run` 返回 `Err` 后由 `main.rs:5-8` 打印 `error: {e:#}` 到 stderr，并以退出码 1 结束。表格里的"退出 1"都指这条路径。

回归 `illegal_values_and_unknown_ids_are_rejected_without_writing`（`tests/automation.rs:442-575`）对每条拒绝路径只断言**非零**退出与报错文本，最后断言 `save-meta.yaml` 与最新会话日志逐字节不变（`tests/automation.rs:568-573`）。它没有记录精确退出码；除下文明确标注实测的条目外，本节不声称任何具体退出码。

| 输入 | 程序行为 | 写盘终态 | 证据 |
|------|----------|----------|------|
| `set player_choice auto` / `set reaction auto` | 应用错误，退出 1："`<category>` 不能设为 auto：玩家选择/反应绝不能自动代做（可用 assisted 或 manual）；存档未改动" | 写前拒绝 | `settings.rs:448-453`；回归 `tests/automation.rs:477-494` |
| `set <未知类别> …` | 应用错误，退出 1：列出六个合法类别名 | 写前拒绝 | `settings.rs:437-446`；回归 `tests/automation.rs:449-461` |
| `set npc sometimes`（未知级别） | 应用错误，退出 1："自动化级别只能是 manual、assisted、auto" | 写前拒绝 | `migrate.rs:253-260`；回归 `tests/automation.rs:463-475` |
| `set … --scene no-such-scene` / `--encounter no-such-encounter`（未知作用域） | 应用错误，退出 1："未知场景/遭遇 id …；已知…；存档未改动"，并列出已知 id | 写前拒绝 | `settings.rs:393-425`；回归 `tests/automation.rs:495-525` |
| `--scene` 与 `--encounter` 同时给 `set`/`reset` | 应用错误，退出 1："一次只覆盖一个层级" | 写前拒绝 | `settings.rs:360-363`；回归 `tests/automation.rs:527-543` |
| `--reason` **缺失** | clap 参数解析错误：`reason` 是必填参数（`settings.rs:122-123`、`settings.rs:138-139`），在应用代码之前被拒绝，不进入 `main.rs` 的退出码 1 路径 | 写前拒绝（应用代码未运行） | 回归 `tests/automation.rs:558-560` 只断言非零且输出含 `--reason`；本机 Windows 实测本次交付 head 的二进制：stderr 为 clap 的 `error: the following required arguments were not provided: --reason <REASON>`，退出码 2（命令与环境见 PR 证据矩阵） |
| `--reason` 为空、全空白、超长或含控制字符 | 应用错误，退出 1（非空、≤200 字符、无控制字符） | 写前拒绝 | `settings.rs:376-388`；回归 `tests/automation.rs:545-557` |
| `reset <未知类别>` | 应用错误，退出 1（类别只能是六类之一或 `all`） | 写前拒绝 | `settings.rs:532-541`；回归 `tests/automation.rs:561-566` |
| `set`/`reset` 值与现状相同 | 提示"未改动、未记日志"，不写设置、不记审计行 | 短路**之前**已执行 `migrate::ensure`：旧 schema 存档可能已被迁移（含备份与迁移日志行），因此"未改动"只描述该设置值 | `settings.rs:481-486`、`settings.rs:606-618`（短路点）与 `settings.rs:459`、`settings.rs:546`（ensure 在前） |
| 写入失败（unix 目录只读） | 应用错误；失败点在 `write_meta` 的原子写（在只读目录里建不了临时文件），尚未进入日志追加 | **仅在这个已测场景里** meta 与会话日志逐字节不变，修复权限后同一命令成功 | `tests/automation.rs:728-775`（`cfg(unix)`）；Linux 与 macOS 的 CI 作业实测通过，Windows 未运行该用例。不能推广成"任何写入失败都不改动任何文件"——见下文 `migrate::ensure` 的边界 |
| meta 写成后日志追加失败 | 应用错误：`log_line` 里的 `save::append` 出错并向上返回 | **meta 已持久化、不回滚**；日志终态无法由错误返回判定：可能一个字节都没写、可能留下部分字节、也可能正文已写齐但缺结尾换行 | 按代码审阅 `settings.rs:513-518`、`settings.rs:651-659`、`save.rs:226-239`、`save.rs:266-293`（`append` 分三段写：分隔换行 `save.rs:278-286`、正文 `save.rs:288`、结尾换行 `save.rs:289-291`，无回滚）；无回归覆盖 |

三种写盘终态必须分开读：

1. **写前拒绝**（上表前八行）：校验在 `migrate::ensure` 之前完成（`settings.rs:437-456`、`settings.rs:530-544`），任何写入都未发生，所以"拒绝不落盘、不记日志"的逐字节断言（`tests/automation.rs:568-573`）成立。
2. **已实测的 Unix 只读目录失败**：只读目录让 `write_meta` 在同目录建临时文件时就失败（`combat-sim/src/fsutil.rs:15-46`，失败时删临时文件、目标文件不动），日志追加还没轮到。覆盖范围是 **Linux 与 macOS 的 CI 作业实测通过，Windows 未运行该用例**。在这个场景里 meta 与会话日志确实逐字节不变；但"meta 写失败就不改动任何文件"只能限定于此，因为 `migrate::ensure` 在这条路径之前已运行，旧 schema 存档可能已被迁移并写了备份与迁移日志行（见上表"值与现状相同"行的同一边界）。这是"写 meta 失败"，不是"日志追加失败"。
3. **meta 写成后日志追加失败**：`migrate::write_meta` 成功之后 `log_line` 才调 `save::append`（`settings.rs:513-518`），已经落盘的 `save-meta.yaml` 不会撤回，也不会回滚成旧值——新级别已经生效，命令却以错误退出。日志侧**终态未知**：`append` 依次写分隔换行、正文、结尾换行（`save.rs:278-291`），任一步失败都没有回滚，所以可能什么都没写、可能只写了部分字节、也可能正文写齐但缺结尾换行；下一次追加会先补分隔换行，把残行接在后面而不是删掉它。这条路径没有回归覆盖，结论来自代码审阅，错误返回不能当作"日志零写入"的保证，下游也不能把它当作"整份存档未动"。

另有一条与失败无关但影响读日志的条件：`log_line` 只在 `save::latest_log` 找到最新会话日志时才追加（`settings.rs:651-659`、`save.rs:242-255`），没有会话日志时命令照常成功、只是不写审计行。

作用域 id 的语法约束由 `check_id` 统一强制：1–80 个字母/数字/`-`/`_`/`.`，拒绝 `.`、`..` 与控制字符（`migrate.rs:457-467`）。

手改配置在加载时失败关闭（回归 `hand_edited_automation_fails_closed`，`tests/automation.rs:578-626`）：未知类别、未知级别、`automation` 块下未知字段、`settings` 下未知字段、重复的 YAML 键，都会让任何加载该存档的命令以非零退出拒绝——`Settings` 与 `Automation` 都带 `deny_unknown_fields`（`migrate.rs:140`、`migrate.rs:350`），`migrate::load` 每次读取都重跑 `automation.check()`（`migrate.rs:593-596`），重复键在反序列化层被拒绝而非静默后者胜（`migrate.rs:487-493`）。`automation.version` 非 1 与存档 schema 比当前二进制新同样拒绝并提示更新 talkdnd（`migrate.rs:405-410`、`migrate.rs:585-592`；回归 `tests/automation.rs:713-726`）。空覆盖映射、非法 id 字符也在 `check()` 拒绝（`migrate.rs:414-423`）。把文件改回原样后存档恢复可用（`tests/automation.rs:623-624`）。写入侧再设一道防线：任何程序化写 `save-meta.yaml` 前都重跑 `check()`（`meta_bytes`，`migrate.rs:641-649`）。

`show` 的两条分支在代码里存在、但 CLI 回归没有覆盖，本节把源码预期写清、实测状态保持未知：

- **未知 `--scene`/`--encounter`**：`automation_lines` 先 `check_id` 再比对已知 id，未知时返回与 `set` 相同的"未知场景/遭遇 id …；存档未改动"错误（`settings.rs:267-277`）。源码预期是应用错误、退出 1、不写任何文件；实际退出码与终态未实测。
- **同时传 `--scene` 与 `--encounter`**：`show` 不走 `scope()` 的单作用域互斥校验（那条校验只服务 `set`/`reset`，`settings.rs:360-363`）；`automation_lines` 接受两者，场景层优先取遭遇声明的链接场景，只有遭遇没有链接时才用显式 `--scene`（`settings.rs:279-281`）。源码预期是成功并给出以遭遇为准的生效表；实际输出与退出码未实测。

### 元数据只读与合成隐私扫描

设置命令只从三类来源收集已知场景/遭遇 id（`settings.rs:791-831`）：`progress.yaml` 的当前场景 label（合法 id 时直接收录，`show`/`start` 摘要还会经内容名映射回 id，`settings.rs:723-731`）；存档 `combat/*.state.json`（只读 `scene.id` 与 `encounter_name` 两个字段，`settings.rs:734-747`）；存档清单 `combat/campaign.yaml` 指向的冒险 `combat/` 目录（只读 `scenes[].id/name`、`encounters[].id/scene` 与单条目文件的 `id/name/scene` 和 `members/zones/mode/light` 的存在性，`settings.rs:749-789`）。所有内容承载字段用 `IgnoredAny` 消费且从不保留为通用值树（`settings.rs:749-752`）。

这条保障由合成隐私回归 `metadata_scanning_never_leaks_state_or_adventure_content`（`tests/automation.rs:358-439`）证明：fixture 在冒险文件与合成战斗状态里埋入 `TOP-SECRET-*` 哨兵字段（场景描述、冒险日志/备注、状态场景名/备注、状态日志、DM 备注、战斗者备注），然后断言 `show`（场景与遭遇）、`set`、裸 `settings` 摘要、最新会话日志与持久化后的 `save-meta.yaml` 全部不含哨兵串。审计行只含类别、级别、作用域 id、旧值/新值与 DM 提供的 reason。

注意范围：以上是该工具对**自身输出、会话日志与持久化文件**的保障。未来 Web/Harness 玩家投影的可见性过滤是另一层，不在本节结论之内，须由后续任务单独取证（见 Issue #358 的 `unverified_assumptions`）。

### 接线：settings → save-meta → 会话日志 → start 摘要

- **读取（只读）**：`settings`、`settings dice`、`settings automation show` 经 `settings::lines` / `automation_lines` 读 `migrate::load` 并打印。门注册表把这些入口分类为 `talkdnd:settings-read`（ReadOnly，声明写目标 none；`tools/advancement-lock/src/lib.rs:927-936`）。
- **写入的五段**（`set` 在 `settings.rs:427-520`，`reset` 在 `settings.rs:522-649`，两段结构相同）：
  1. **写前校验**：类别 → 级别（`Level::parse`）→ 玩家自有禁 `auto` → `--reason` → 作用域互斥与 id 语法 → 已知 id（`settings.rs:437-456`、`settings.rs:530-544`）。任何一条不过就退出，尚未写盘。
  2. **迁移**：`migrate::ensure`（旧存档先走迁移链；它有备份与迁移日志，属于 `ensure` 自己的写入，`settings.rs:459`、`settings.rs:546`）。
  3. **构造与复检**：`fill_defaults` → 改值 → `automation.check()`（`settings.rs:463-512`）。
  4. **原子写 meta**：`migrate::write_meta` 写 `save-meta.yaml`（`settings.rs:513`、`settings.rs:620`；`migrate.rs:655-662`）。
  5. **追加审计行**：`log_line` 把 `- [HH:MM] 自动化 …（旧值 → 新值）（reason）` 追加到最新 `Sessions/*.md`（`settings.rs:651-659`；底层 `save::append`，`save.rs:266-293`）。
  第 1 段失败即"写前拒绝"；第 4 段失败即上文的 Unix 只读目录实测（Linux / macOS 实测，Windows 未运行）；第 5 段失败发生在 meta 已写成之后，不回滚 meta，日志则可能是 0 字节、部分字节或正文已写但缺结尾换行——错误返回判定不了它写到哪一步。
- **成长协议（SAVE 锁）**：门注册表把 `talkdnd:settings-automation-write` 分类为 `AdoptedWrite`，声明写目标 `save-meta.yaml, Sessions/*.md`，并写明"takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable"（`tools/advancement-lock/src/lib.rs:917-926`）。启用成长协议的存档上，`write_meta` 在未持有 SAVE 锁时拒绝并写明"未写入任何目标文件"（`migrate.rs:655-662`），日志追加同样被 SAVE 门校验（`save.rs:226-239` 的 `require_save_for_log_append`，由 `save.rs:267` 调用）。没有协议文件的存档保持既有行为，不自动初始化（`settings.rs:109`、`settings.rs:127` 的命令文档）。
- **start 摘要**：`talkdnd start` 的 digest 用 `automation_digest` 写一行 `- 自动化：…`（`start.rs:592`），随整个 digest 落盘 `digest.md`（`start.rs:800`）。回归 `start_digest_shows_the_effective_automation_summary`（`tests/automation.rs:778-806`）断言 stdout 与 `digest.md` 都含当前场景的生效值（含来源）、覆盖计数与查看来源的提示。
- **迁移与回滚**：自动化块随 schema 9 引入；8→9 迁移步骤把六个章程默认显式写入、保留既有局部值、整份备份到 `Saves/_backups/`、追加迁移记录与会话日志行；备份即文档化回滚（`migrate.rs:1241-1251`、`migrate.rs:1297-1304`；回归 `migration_8_to_current_backs_up_logs_and_keeps_old_saves_equivalent`，`tests/automation.rs:629-710`，其中还断言迁移前后无自动化块的行为等价）。当前代码的 `CURRENT_SCHEMA` 是 11、迁移链落在 `CHAIN_SCHEMA`=10，新档直接从 10 起步（`migrate.rs:55`、`migrate.rs:949`）。工具侧文档 `tools/talkdnd/docs/AUTOMATION.md` 的迁移叙述仍写 "`CURRENT_SCHEMA` is 9"，数字滞后于代码（机制描述未变），引用时以代码为准；改正该文件属于本节**范围外**，本任务不改它。

### 程序校验的与仍靠纪律的

程序已校验（机器强制）：类别/级别枚举；`player_choice`/`reaction` 禁 `auto`（写入与加载两侧）；作用域 id 的语法与已知性；`set`/`reset` 单作用域；`--reason` 必填（参数解析层）与内容非空、≤200 字符、无控制字符（应用层）；`automation.version` 与存档 schema 门；重复键与未知字段拒绝；写前拒绝在任意平台都不落盘；Unix 只读目录这个已测场景里 meta 写失败不改动 meta 与会话日志；成长协议存档的 SAVE 锁纪律。

注意"拒绝或失败不写 meta、不记日志"只对写前拒绝和**已测的** meta 写失败成立；即使 meta 写失败，也要先看 `migrate::ensure` 是否已经迁移旧档（那一层有自己的备份与迁移日志）。meta 写成之后的日志追加失败会留下已更新的 `save-meta.yaml`，日志侧则可能是 0 字节、部分字节或正文已写但缺结尾换行（见「拒绝与失败关闭行为」的三种终态），下游不能把非零退出统一当作"整份存档未动"或"日志未写"。

仍由 DM/调用方遵守（程序不管）：`assisted` 的执行语义——先问玩家角色、接近上限先警告、NPC 照常演绎但可被打断；`manual` 等玩家开口；`near_limit` 提醒的时机与措辞；reason 内容本身不写秘密或存档正文（程序只限长度与控制字符）；自动化值只改变"何时提示、询问或代结算"，不改变规则、骰子或战斗 AI。这些边界写在 [LetsPlay 的自动化参考](../LetsPlay/docs/automation.md)（「边界」节）与工具侧 AUTOMATION.md（"The program never rolls a player's choice or spends a player's reaction for them"）：设置是给主持人的指令板，不是程序可执行的行为流。

### 下游 Harness 复用前需补的证据

- **手动/辅助选择、等待、明确拒绝、结果未知**：现有工具没有 `player_choice`/`near_limit` 的"请求—应答"台账——没有记录"已询问且正在等待玩家"的状态、没有"玩家明确拒绝"的事件、没有"结果未知"的载体。combat-sim 的反应待决（`take`/`pass`）是战斗内的另一套机制，不属于 settings。Harness 若要把这些控制点类型化，每一点都需要单独取证；现有设置的存在不自动构成这些能力或权限。
- **未实测保持未知**：本节结论只覆盖既有回归与本次实测到的路径。仍未实测的有：`show` 未知 id 与 `show` 双作用域两条 CLI 分支（只写源码预期）、meta 写成后日志追加失败的终态（只有代码审阅，无回归；日志可能 0 字节、部分字节或正文已写缺结尾换行）、`migrate::ensure` 自身失败的终态（未取证）、没有最新会话日志时审计行缺失的组合，以及 **Windows 上的写入失败路径**（只读目录用例是 `cfg(unix)`，只在 Linux 与 macOS 运行并实测通过，Windows 从未运行该用例）。这些不能按"预期行为"计入通过。
- **可见性**：设置数据与审计行的未来玩家可见性（Web 投影显示什么、隐藏什么）是独立决定，本节不做。
