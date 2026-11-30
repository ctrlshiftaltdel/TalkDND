# CLI 最终版 · 典型跑团可玩性审计（2026-12-01）

> 任务：[#406](https://github.com/ctrlshiftaltdel/TalkDND/issues/406)（CLI 最终版 · 典型跑团可玩性审计与缺口排序）
> 本报告是**定案材料**：只审计、不批准发布、不改变规则含义或现有存档，不在本单建立任何实现范围。任务状态只在 Issue 载体。
> 设计目标权威：[`docs/PLAN.md`](../PLAN.md)；所有者的 CLI 优先决定见 #183 的「2026-12-01 · 所有者决定：CLI 最终版优先」与 #351。

## 0. 结论摘要

- **能玩的骨架已经成立**：干净游玩目录开局、两版 SRD 建卡、探索/时间/场景记账、社交检定与线索台账、战斗回合、施法扣槽、护盾与准备动作的玩家反应确认、XP/升级数值、检查点快照与跨进程续档，均在本机实测通过，且 `check` 完整性审计保持 OK。
- **2024 规则有一条实测的结算错误**：擒抱（grapple）与推撞（shove）在 `resolution: save` 下把目标豁免的结果当成攻击者成败，**豁免通过反而被擒抱/击倒，豁免失败反而无事**。这是当前 5.5e 两个规则集（5.5e SRD / 5.5e FULL）的战斗正确性问题，必须列发布阻断项。
- **成长与法术是两条能力缺口**：Windows 没有受保护的成长提交通道（本机实测 `submit` 退出 1、`recover` 为 `in_doubt`；跨平台证据见 #334：Linux 准入通过、Windows/macOS 走 refusal path），现有政策同时保留手改角色卡 + `integrity accept --reason` 作为受审计回退；随包 SRD 法术 **0/319（2014）与 0/339（2024）** 带 `spell` 结构化元数据，只有手写层 17/19 个法术可机器结算，`content check` 因此有 315/347 条告警。
- **90% 体验口径可按“体验单元”测量，但不能按规则条目数推算**：本报告给出 53 个必测单元、11 条轴、拟议权重、单一通过判定与不可加权掩盖的阻断项；当前不给官方百分比，因为阻断项与未测项未清，权重也待所有者复核。

## 1. 基线与取证环境

| 项 | 值 |
| --- | --- |
| 规划/代码基线 | 合并后的审计 head `363c4c58a78d51a5264a97284d9d555fda15e5e5`（普通合并 `origin/main` @ `c7e44a76a8d57fff804b38f2ebf2a72315c7abbc`）；首轮取证基线为 `c1abd03d96779133dc1693cd93269bcc2be91eb7`（#371/#405） |
| 基线差异 | `git diff --stat c1abd03d..HEAD -- tools LetsPlay` 为空：主线新增内容只涉及 `docs/PLAN.md`、`docs/PROJECT-CHARTER.md` 与 #372 事务 RFC 文档，未改源码、测试或规则数据；关键结论在新 head 上复验（§2.4、§5） |
| 任务分支 | `task/406-cli-final-playability-audit` |
| Worktree | `.worktrees/task-406-cli-final-playability-audit` |
| 运行平台 | Windows 10.0.26100 x64；Git Bash；Rust 工具链经 `~/.cargo/bin` |
| 程序来源 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- install-local`（见 §5，`fetch-binary` 在本机网络下下载制品失败） |
| 合成游玩目录 | `git archive HEAD LetsPlay` 导出的**仅跟踪文件**到临时目录（118 个文件），再放入 `talkdnd.exe`、`combat-sim.exe` |
| 合成存档 | `2026-12-01-01`（5e SRD，Fighter 1→2 级，人类，Yier）；`2026-12-01-02`（5.5e SRD，Wizard 1 级，精灵，Lila）；`2026-12-01-03`（5e FULL，用于失败关闭取证）；`2026-12-01-04`（旧值 `2014` 迁移） |
| 数据边界 | 只用 SRD 与合成 fixture；没有复制任何规则书正文、冒险书正文、真实存档或 DM 秘密到本报告 |

**为什么不用发布制品**：`fetch-binary` 需要从 Actions 制品下载 `combat-sim-x86_64-pc-windows-msvc.zip`，本机网络在该域名上失败（命令退出码 2）。因此本次审计验证的是**同一 HEAD 源码本地 release 构建**的二进制，而不是下载到的发布制品；发布制品与三平台解包流程仍属未测（§6）。

## 2. AC-1：按实际入口覆盖典型跑团场景

状态口径：

- **实测通过**：用本机程序跑出预期结果与预期状态/日志，退出码符合预期。
- **实测失败**：跑出的结果与规则/期望相反，且不是 fixture 用法错误。
- **人工裁定**：程序能记录和结算的部分已实测，但该场景的一部分必须由 DM 按散文裁定（见 §3.5 的可接受范围）。
- **缺失**：没有对应 CLI 能力，只能整段口头裁定或跳过。
- **未测**：有能力但本次环境/时间未覆盖，或依赖外部资产。

### 2.1 安装、开局与建卡

| 子场景 | 状态 | 实测结果与证据 |
| --- | --- | --- |
| 干净目录开局 | 实测通过 | 空游玩目录上 `talkdnd start` 退出 1 并提示 `no saves yet; start one with 'talkdnd new'`（预期引导，不是缺陷）；`talkdnd new --ruleset 5e-srd --scope 0` 退出 0，创建 `Saves/2026-12-01-01`、复制三份 ruling 默认并给出下一步 |
| 内容校验 | 实测通过（有告警） | `content check`：2014 `0 error(s), 315 warning(s)`；2024 `0 error(s), 347 warning(s)`。告警集中在“法术有 `spell` 标签但无结构化元数据”“升环/戏法成长未建模”与逐条 `TODO: manual` |
| 2014 建卡 | 实测通过 | 标准数组 → 人类 → Fighter 1 → 防御战斗风格 → acolyte → `validate` 0 error / 1 warning（冒险无起始等级数据）→ `sheet` → `confirm`；属性 `str16 dex15 con14 int9 wis13 cha11`，HP 12 AC 14 |
| 2024 建卡 | 实测通过 | 精灵 → Wizard 1 → 背景 acolyte + 背景装备 A → 标准数组 → 背景加值 `int=2 wis=1` → 3 戏法 + 4 法术书 → `validate` 0 error → `sheet` → `confirm`；HP 7 AC 12 |
| 建卡校验的失败关闭 | 实测通过 | 2024 背景加值 `int=2 con=1` 被拒（`background acolyte cannot raise con (allowed: int, wis, cha)`）；`validate` 报 1 error 后 `sheet`/`confirm` 均拒绝写入（退出 1） |
| 四规则集选择 | 实测通过 | `options --ruleset 5e-srd / 5.5e-srd` 各自返回本版 SRD 物种/职业/背景清单；`new --ruleset 5e-full --scope 0` 可建档，但 `start` 退出 1 并逐本列出缺失的 2014 PHB/DMG/MM（失败关闭，不静默退回 SRD）；`library packs` 六本 FULL 全部“未解锁（缺少书）” |
| 旧规则集值迁移 | 实测通过 | `new --ruleset 2014` 建档后 `start` 摘要显示规则集 **5e SRD（2014）**，`save-meta.yaml` 为 `schema: 10`，无旧值残留 |
| 建卡后的法术准备 | 人工裁定（提示不足） | 2024 法师 `set spells` 后 `spells` 显示 `已准备（0/4）`，需再执行 `char <名> prepare <法术>` 与 `char <名> spells sync`；未同步时战斗中 `cast` 报 `has no ability matching magic-missile`。流程有提示但分散在三处 |

### 2.2 探索、场景与世界时间

| 子场景 | 状态 | 实测结果与证据 |
| --- | --- | --- |
| 场景记录与玩家已知 | 实测通过 | `scene "Gatehouse at dusk"` 写场景并打印 `known` 压缩版；`known` 只列已揭示事实、已展示资料图、已识别怪物、已出场原创内容 |
| 世界时间 | 实测通过 | `time enable`、`time set --date "3rd of Flamerule" --phase evening`、`time advance --hours 2` → `已过天数 0.083`；`start` 摘要在「世界时间」段回显日期/时段/已过天数 |
| 技能检定 | 实测通过 | `check Yier perception --dc 12` → `1d20(9)+3=12 vs DC 12 PASS`；`check Yier persuasion --dc 15` → `7 vs DC 15 FAIL`；`check Yier save:dex --dc 10` 走豁免路径 |
| 即兴 oracle | 实测通过 | `oracle yes-no` 返回 `yes`（1d6 判定，走 combat-sim 骰子引擎） |
| 冒险正文读取 | 未测（依赖外部资产） | `adventure section --list` 退出 1：缺少 `Adventures/<slug>/index/<书名>.pages.md`，提示先转 PDF 或确认冒险。合成夹具没有冒险书，符合“书由玩家自备”的边界 |
| 旅行/天气/觅食/危险 | 缺失 | 无对应命令；#183 记为 1.13 未实现。本审计未找到可执行的探索子机制 |

### 2.3 交涉与线索

| 子场景 | 状态 | 实测结果与证据 |
| --- | --- | --- |
| 社交检定 | 实测通过（结果靠 DM 裁定） | `check <PC> persuasion --dc 15` 由程序掷骰并记日志；成功/失败后的 NPC 态度与后果由 DM 按叙事裁定 |
| 实体台账 | 实测通过 | `entity add --type npc --name "Sister Mira"`、`entity add --type location --name "Old Well"` 返回 `E-001`/`E-002`；`relation add --type located_at --from "Sister Mira" --to "Old Well"` 返回 `R-001`；`relation context` 汇总实体与生效关系 |
| 线索揭示 | 实测通过 | `reveal add "The key is hidden in the well."` → `揭示 #1`；`known` 与 `start` 摘要同步 |
| 知识检索与引用 | 实测通过 | `knowledge search well --scope save` 返回稳定 id `save:entity:E-002`、authority、title、citation、excerpt、visibility；`knowledge cite` 输出 `Saves/<存档>/entities.yaml · E-002`；`knowledge context save:entity:E-002` 汇总场景/队伍/关系/规则来源 |
| 剧透守卫 | 实测通过 | `secret add "The steward is a doppelganger"`；`guard "The steward greets you..."` → clean 退出 0；`guard "The steward is a doppelganger."` → 1 个未揭示秘密词，退出 1 |
| 态度/影响力/群体检定/雇佣/ Downtime / 宝藏表 / Bastions | 缺失 | 无 CLI 能力；#183 记为 1.14 未实现。交涉目前 = 检定 + 台账 + DM 裁定 |

### 2.4 战斗、施法与反应

| 子场景 | 状态 | 实测结果与证据 |
| --- | --- | --- |
| 遭遇创建与先攻 | 实测通过 | `combat-sim quick --foe guard --state t1 --distance 30 --seed 11` → 2 名战斗者；`init --seed 12` 掷先攻并给出当前回合；`status` 显示位置、HP、AC、资源、死亡豁免 |
| 移动与借机攻击 | 实测通过 | `move yier far` 逐格 5 ft，离开守卫触及触发借机攻击（`1d20(17)+3=20 vs AC 14 HIT`，5 点伤害）；日志按段记录 |
| 攻击与伤害 | 实测通过 | `attack yier guard longsword` → `22 vs AC 16 HIT`，`1d8(5)+3=8`；回合/攻击次数预算生效（第二次攻击报 `no Attack action attacks left`，退出 1） |
| 2014 擒抱 | 实测通过 | `grapple yier guard` → 双方 Athletics 对抗 `22 vs 3 — PASS`，守卫被擒抱；数据来自 `LetsPlay/Rules/combat/2014/rules.yaml:11-18`（`resolution: contest`） |
| 2014 推撞 | 未测（被攻击预算挡住） | 同一回合攻击已用尽，`shove` 退出 1；规则路径与擒抱同一 `contest` 分支 |
| **2024 擒抱/推撞** | **实测失败（阻断）** | `LetsPlay/Rules/combat/2024/rules.yaml:11-18` 为 `resolution: save`；新 head 复验：种子 95 `1d20(15)+1=16 vs DC 9 PASS` → **守卫被擒抱/击倒**，种子 91 `1d20(5)+1=6 vs DC 9 FAIL` → **不施加条件**；推撞同路径（种子 95 PASS→prone，种子 91 FAIL→no effect）。种子对应关系取决于遭遇初始化消耗的骰序，关键是同一对局内 PASS 与 FAIL 的结果都与规则相反。代码位置：`tools/combat-sim/src/engine/actions.rs:501-530`（擒抱）与 `:616-630`（推撞）把 `resolve_action_save`（`:325-367`，`success = total >= dc` 表示**目标豁免成功**）的返回值当作**攻击者成功**使用 |
| 状态与死亡豁免 | 实测通过 | `combat-sim condition add guard prone`、`damage` 致死并输出 `Outcome: party wins`；`talkdnd char Yier death-save roll` 三次分别 4/14/5，成功/失败计数与日志一致；`char rest long` 清 HP 与倒地状态 |
| 施法（魔法飞弹） | 实测通过 | `cast lila magic-missile guard` 扣 `spell-slot-1`，逐枚 `1d4+1` 并合计；`cast ... --slot 1` 同样路径 |
| 多目标魔法飞弹 | 实测通过 | `cast lila magic-missile guard mimic guard`（三枚飞弹需三个目标条目）→ 守卫 7 点、拟形怪 3 点，槽位 2→1 |
| 护盾术反应 | 实测通过 | 守卫命中后 `status` 出现待确认 ID；`reaction <ID> take` 扣槽、AC+5、把命中改判为 MISS（`15 vs AC 12+5=17 MISS`）；重复确认退出 1 `no player reaction is pending` |
| 准备动作与触发 | 实测通过 | `ready lila --on attacked --trigger "guard attacks" --ability fire-bolt` 需要在自己回合；敌方攻击时出现待确认；`reaction take` 执行准备好的火矢并消耗反应 |
| 同回合与非法时点拒绝 | 实测通过 | 非自己回合施法/攻击退出 1，并提示 `next` 或 `--force`（DM 裁定）；这在防守端避免了“随便插动作” |
| 长施法跨探索/战斗 | 未测 | `time casting` 与 `combat-sim long-cast` 的交接需要专门 fixture；本次未覆盖，标未测而不是通过 |
| 反制法术/解除魔法 | 缺失 | `content check` 对 `counterspell` 报“有 `spell` 标签但无 `spell` 元数据”；`cast` 无该能力，只能 DM 裁定（#335/#336 的适用范围，见 §4.2） |
| 怪物施法/传奇/巢穴/召唤/变形 | 缺失 | 两版怪物包 334/341 个生物，`spellcasting` 非空 **0**；#183 记为 1.11 部分 |
| 遭遇构建器/随机遭遇/士气 | 缺失 | `simulate --runs 200 --seed 114` 可做蒙特卡洛（200 场 9 ms，胜率 45/155），但没有按队伍等级构建遭遇的命令 |

### 2.5 成长与跨场恢复

| 子场景 | 状态 | 实测结果与证据 |
| --- | --- | --- |
| XP 与升级数值 | 实测通过 | `xp add 300 --category combat --reason "gatehouse guards"` → 越过 2 级阈值；`level-up Yier` → `HP 12 → 20 (+8: d10 average 6, CON +2)`，给出新特性 Action Surge；`xp show` 显示 2 级、300 XP、下一阈值 900 |
| 升级后的派生值传播 | 实测通过（有一次需注意的时序） | 旧遭遇状态仍显示旧 maxHP；**新建遭遇** `quick` 输出 `Party state loaded: Yier HP 12/20`，说明新遭遇会从角色卡重读 maxHP。同一次遭遇内不会自动刷新，属可接受边界但要写进 DM 流程 |
| ASI/Feat 结构化选择 | 缺失 | `level-up` 只改数值并提示“角色卡散文不重写”；#183 记为升级选择未实现 |
| 提交/恢复（成长协议写入） | 缺失（受保护通道；非阻断） | **本机 Windows 实测**：`advancement submit` 退出 1（`存档没有成长协议控制文件；请先完成 schema 10→11 迁移`），`advancement recover` 只读检查返回 `in_doubt` 与 `not_initialized`，退出 1；准入层要求 Linux ext4（`tools/talkdnd/src/advancement_admission.rs:188`）。**平台证据引用 #334**（已关闭；PR #388 @ `57fa8c77`，三平台同 head CI 11/11，阶段审计 BLOCKING 0）：Linux 四规则集 `admitted=true`（`filesystem=ext4, writable=true`），Windows/macOS 四规则集 `admitted=false` 走 refusal path。**不**由本机 Windows 结果外推其它平台。**政策回退**：手改角色卡后写日志并 `integrity accept --reason`（`LetsPlay/docs/table-integrity.md` §2），因此这是能力缺口而非“禁止手改” |
| 存档完整性审计 | 实测通过 | 全程 `talkdnd check` 均为 `integrity: OK — files match the last tool writes`（含升级、休息、物品、检查点恢复之后） |
| 检查点与快照 | 实测通过 | `checkpoint "<文本>"` 追加存档点；`checkpoint snapshot --reason ...` 生成 9 文件快照；`checkpoint list/show` 正常；`snapshot diff <id> current` 输出结构化差异（本次为“无变化”）；`checkpoint restore <id> --yes` 先整档备份再替换 9 个文件，恢复后 `check` 仍 OK |
| 跨进程续档 | 实测通过 | 新进程 `start --no-pdf2md` 输出完整摘要（规则集、content check、世界时间、最后存档点、最后检查点、队伍 HP/AC、party-state、玩家已知、关键记忆、剧本偏离度）；同一命令新进程 `combat-sim --state t1 status` 仍返回第 2 轮与守卫的擒抱/倒地状态 |
| 多会话长战役 | 未测 | 本次只覆盖 1 个会话 + 2 个进程 + 1 次恢复；多会话记忆、事件到期、章节预算与等级 3+ 的连贯性未实测 |

### 2.6 两版规则差异（实测到的口径）

| 差异点 | 2014（5e） | 2024（5.5e） | 证据 |
| --- | --- | --- | --- |
| 擒抱/推撞 | Athletics 对抗（`resolution: contest`） | STR/DEX 豁免对 `8+{str}+{prof}` | `LetsPlay/Rules/combat/2014/rules.yaml:11-18`、`2024/rules.yaml:11-18`；两边都实测，2024 结果反转（§2.4 阻断项） |
| 受惊 | 先攻正常，首回合不能移动/动作 | 先攻劣势 | 两版 `rules.yaml` 首行注释与 `surprise` 值 |
| 仪式施法 | 职业特性（class 级 `ritual`） | edition 级：已准备 + Ritual 标签 | 两版 `spellcasting.ritual`（`per-class` / `prepared`） |
| 徒手打击 | `1+{str}` | `1d3+{str}` | 两版 `combat_actions.unarmed_strike` |
| 力竭 | 分级阈值（1 检定额外、2 速度减半、3 攻击/豁免劣势、4 HP 上限减半、5 速度 0） | 每级 d20 −2、速度 −5 | 两版 `exhaustion` |
| 长休与力竭 | 需确认进食饮水才降力竭（`--food-and-water`），否则保持 | 长休恢复全部生命骰 | `char rest long --food-and-water` 实测 `exhaustion → 0`；2024 侧见 PLAN 与 `docs/` 规则说明 |
| 武器精通 | 无 | 有 `masteries.yaml` 与 2024 玩家选项 | 2024 数据层 |
| 法术结构化数据 | 319 条 SRD 法术，0 条带 `spell` 元数据；手写 17 | 339 条，0 条带元数据；手写 19 | `uv run --no-project python` 统计两版 pack 与 `spells.yaml` |

### 2.7 四规则集适用边界

| 规则集 | 本次实测 | 边界 |
| --- | --- | --- |
| 5e SRD | 开局、建卡、战斗、施法、续档全流程 | 只用内置 SRD 层；`start` 明确“不加载完整书内容包” |
| 5.5e SRD | 开局、建卡、施法、反应、战斗 | 同上；**2024 擒抱/推撞目前结算反转** |
| 5e FULL | 建档成功；`start` 失败关闭并逐本列出缺失的 PHB/DMG/MM | 缺书不降级到 SRD；本次没有合法 FULL 资产，解锁与加载未测 |
| 5.5e FULL | 同上（`library packs` 显示未解锁） | 同上 |
| 旧值 `2014` / `2024` | `new --ruleset 2014` → 5e SRD，`start` 正常 | 下一次写 manifest 时迁移；旧值不再作为独立规则集 |
| 跨版误用 | `content check` 按 campaign 的 `ruleset` 只读对应 edition 层；无跨版混用现象 | 未做“故意把 2024 pack 塞进 2014 存档”的对抗测试 |

## 3. AC-2：约 90% 体验的测量模型

### 3.1 分母：53 个“体验单元”

分母不是规则条目数，而是**一次典型短战役里玩家必须与程序交互或必须由程序结算的片段**。定义基线：

> 典型跑团 = 3 次会话、每次 2–3 小时、等级 1→3、约 4 场遭遇、1 次长休、1 次跨会话恢复。把其中可观测的交互片段抽成 53 个固定合成脚本（EU），每个脚本带固定种子、固定 fixture、期望输出、期望状态与期望日志。

| 轴 | 内容 | EU 数 | 权重 |
| --- | --- | --- | --- |
| A1 开局/安装/建卡/四规则集 | 干净目录、两版建卡、FULL 失败关闭、旧值迁移 | 5 | 10 |
| A2 探索/场景/世界时间 | 场景、时间推进、检定、oracle、冒险读取 | 5 | 8 |
| A3 社交/交涉/线索 | 社交检定、实体/关系、揭示、剧透守卫、知识检索 | 6 | 10 |
| A4 战斗回合核心 | 先攻、攻击、伤害、移动/借机、条件、死亡豁免、休息 | 8 | 16 |
| A5 施法/反应/长施法 | 扣槽、升环、多目标、护盾、准备动作、长施法 | 7 | 16 |
| A6 成长/派生值 | XP、升级、ASI/Feat 选择、派生 HP/AC/熟练 | 4 | 8 |
| A7 跨场续档/完整性 | digest、checkpoint、snapshot diff、restore、check、迁移 | 4 | 9 |
| A8 长战役连贯 | 多会话记忆、世界事件、章节预算、等级 3+ | 4 | 6 |
| A9 内容检索/两版隔离/FULL | 两版 pack 计数、检索稳定 id、FULL 解锁与失败 | 5 | 7 |
| A10 自动化与决定权 | 自动化开关、覆盖优先级、玩家选择/反应拒 auto | 3 | 6 |
| A11 保密与知识过滤 | 秘密词、`dm-secrets` 不出、玩家视图过滤 | 2 | 4 |
| **合计** | | **53** | **100** |

### 3.2 判定方法

- **单 EU 通过条件（全部满足才算 1，否则 0）**：① 程序结果与期望一致；② 结算后的状态正确（HP/槽位/资源/条件/位置/时间）；③ 日志含可核对的原骰值与来源；④ 同一 `--seed` 重跑输出一致；⑤ 没有未经 `integrity accept` 留痕的程序外状态改动（手改本身可按政策接受，未留痕的口头记账不算）。
- **轴通过率** = 通过 EU / 轴 EU 数。**总体验覆盖** = Σ(轴权重 × 轴通过率) / 100。
- **BLOCKED 按 0 计**，不按 0.5；`NOT_RUN` 不进分子也不进分母的“通过”，并在发布口径里单列“未测率”。
- **禁止**用规则条目完成数、测试数量或 Issue 关闭数替代上述计算；本条只是拟议口径，最终数值与权重须所有者复核后才能对外引用（AC-2 明确“结果待复核”）。

### 3.3 阻断项（不可由加权掩盖）

以下任一项未清时，无论加权总分多少，都不宣称达到 90%：

| ID | 阻断项 | 证据 | 为什么不能被权重掩盖 |
| --- | --- | --- | --- |
| B1 | **2024 擒抱/推撞把目标豁免结果反向使用** | `actions.rs:501-530`、`:616-630`、`:325-367`；新 head 复验种子 95 PASS→受条件、种子 91 FAIL→无事 | 直接污染战斗状态（谁被擒抱/倒地），影响 A4/A5 的必测 EU；不是“少一个功能”，是错结果 |
| B3 | **随包 SRD 法术 0 条结构化元数据**：319/339 条只有散文；手写仅 17/19；`content check` 315/347 条告警 | §2.6 统计；`content_check` 输出 `has a spell tag but no spell metadata`（`src/content/check.rs:1338`） | A5 的“自动结算”默认（#183 自动化原则）对绝大多数法术不成立；这需要所有者先决定“未建模法术算不算可接受的 DM 裁定”，不能靠权重稀释 |
| B4 | **测试盲区**：2024 擒抱用例把 `ScriptedRng([12])` + 目标 STR 豁免 +4（=16 ≥ DC 13，PASS）断言为“被擒抱”；另一条只测 FAIL→无事 | `tools/combat-sim/tests/combat_actions.rs:489-553`、fixture `:202-207` | CI 绿灯无法作为该区域的证据；必须先加一条会失败的用例，再修实现，否则“全绿”会继续掩盖 B1 |

**非阻断能力缺口 B2（不计入阻断，计入 A6 轴）**：Windows 没有受保护的成长提交通道——本机实测 `advancement submit` 退出 1（缺 schema 11 协议控制文件），`recover` 只读返回 `in_doubt`；准入层要求 Linux ext4（`tools/talkdnd/src/advancement_admission.rs:188`）。跨平台结论引用 **#334** 的平台证据（PR #388 @ `57fa8c77`，三平台同 head CI 11/11：Linux `admitted=true`，Windows/macOS `admitted=false` 走 refusal path），不用本机结果外推。章程 2026-11-30 决定冻结 `advancement-*` 扩展、不向 Windows/macOS 追加 POSIX 元数据模拟；现有政策保留手改角色卡，经日志与 `integrity accept --reason` 留痕接受。因此它不会打断一次会话，但 A6 的“受保护提交”EU 仍按缺口计。

### 3.4 可接受的人工裁定（以及量化上限）

裁定分五类：前两类不计入缺口；第三类计入但受限；M3.5 是政策保留的受审计回退，计入缺口但不算失败；M4 算失败：

| 类 | 内容 | 是否计入体验覆盖 | 限制 |
| --- | --- | --- | --- |
| M1 叙述类 | 场景描写、对白、选项措辞、氛围 | 不计缺口（这是 AI DM 的本职） | 不得引入玩家未知的专名/暗门/DC |
| M2 裁定类 | 选 DC、NPC 态度与后果、非机械的社交结果、书里没有的临场判定 | 不计缺口 | 必须走程序掷骰并写日志；不得改程序拥有的数值 |
| M3 标注为 manual 的机械效果 | `content check` 明确标 `manual` 的法术/特性（反制、解除、召唤、变形、幻象、传送等）的**效果** | 计入缺口，但允许存在 | 每轴 ≤20% EU 可落在 M3，且必须在存档日志写明裁定依据；骰子仍只能由程序掷 |
| M3.5 受审计的手改回退 | 程序做不到、或平台没有受保护通道时，按政策手改角色卡/存档，写日志并 `integrity accept --reason` | 计入缺口，不算失败 | 只限政策允许的文件；数值必须与日志一致；未留痕即回落 M4 |
| M4 代做程序该做的事 | 未经 `integrity accept` 的手改、口头改 HP/槽位/状态、跳过先攻/动作经济、手算死亡豁免、绕过完整性清单 | 算该 EU 失败 | 无例外 |

**判断依据**：

1. #183 的自动化默认原则已经划了线——“自动：没有玩家选择、只有结算的操作（掷骰、伤害进 HP、扣法术位、死亡豁免、专注检定、状态持续时间、时间/口粮/负重记账）”。M4 正好是这些项，所以不能算“DM 裁定”，只能算缺陷。
2. 90% 度量的是“玩家不用做记账”的体验；如果 DM 用口头裁定替代记账，玩家体感可能不变，但产品承诺的边界已经破了，发布口径会失真。因此 M4 一律按失败计；M3.5 是政策明确保留的例外——手改必须写日志并经 `integrity accept` 留痕，否则按 M4 处理。
3. 反过来，真人 DM 也会临场裁定 DC、态度和叙事；把这些算成缺陷会把“AI DM”错误地当成“规则编译器”。因此 M1/M2 不计缺口，M3 计数但设 20% 上限，保证“高级效果可以暂时裁定，但不能成为主路径”。
4. **阻断项不能靠人工裁定消解**：B1 是程序写错状态（不是缺规则），B3 需要所有者先决定口径；两者都不能用“DM 说一句”绕过。B2 不同：受保护提交缺失但有政策允许的受审计手改回退（M3.5），因此不计入阻断，只计入 A6 缺口。

**哪些缺口真的打断游玩**（区别于“体验降级”）：

| 缺口 | 打断方式 | 与人工裁定的关系 |
| --- | --- | --- |
| B1 2024 擒抱/推撞反向 | 战斗中程序给出错误控制结果，DM 必须当场推翻程序并反着记录，否则状态错下去 | **不能**用裁定消解：程序已经把条件写进状态与日志 |
| B2 成长提交通道缺失（Windows） | 升级时没有受保护提交；按政策手改角色卡并 `integrity accept --reason` 留痕 | 可由 M3.5 处理，**不算阻断**；受保护提交 EU 仍按缺口计 |
| B3 SRD 法术无结构化元数据 | 玩家施放未建模法术时，DM 要停下查文、手选目标、用 `roll` 补伤害，再口头记账 | 部分可用 M3 消解（≤20%/轴）；超过即算缺口 |
| 社交/探索/怪物施法缺失 | 不影响当前回合继续，只是内容薄；DM 可整段 M1/M2 叙述 | 可裁定，但长期会让“规则引擎”退化成“聊天 + 掷骰” |
| 长施法/反制缺失 | 出现该战术时暂停，改走 M3 | 可裁定；同轴 20% 上限内接受 |

### 3.5 当前审计快照（不发布百分比）

按本次实际跑到的 EU 归类（其余标 `NOT_RUN`，未凑数）：

| 轴 | PASS | FAIL | BLOCKED | MANUAL | 缺失 | NOT_RUN |
| --- | --- | --- | --- | --- | --- | --- |
| A1 开局/建卡/规则集 | 4 | 0 | 0 | 1 | 0 | 0 |
| A2 探索/场景/时间 | 4 | 0 | 0 | 1 | 0 | 0 |
| A3 社交/线索 | 5 | 0 | 0 | 1 | 0 | 0 |
| A4 战斗核心 | 5 | 0 | 2（2024 擒抱/推撞） | 0 | 0 | 1（2014 推撞受预算阻挡） |
| A5 施法/反应 | 4 | 0 | 1（SRD 法术无元数据） | 0 | 1（反制/解除） | 1（长施法交接） |
| A6 成长 | 2 | 0 | 0 | 1（手改回退 + `integrity accept`） | 1（ASI/Feat） | 0 |
| A7 续档/完整性 | 4 | 0 | 0 | 0 | 0 | 0 |
| A8 长战役 | 0 | 0 | 0 | 0 | 0 | 4 |
| A9 内容/两版/FULL | 4 | 0 | 0 | 0 | 0 | 1（真实 FULL 资产） |
| A10 自动化/决定权 | 2 | 0 | 0 | 0 | 1（覆盖优先级仅展示，未做三层实测） | 0 |
| A11 保密/过滤 | 2 | 0 | 0 | 0 | 0 | 0 |

这张表只用于说明“哪些已证、哪些没证”，**不是**发布百分比；A8/A9 未测项与 B1、B3、B4 未清前，不给总数（B2 按 A6 轴缺口计，不计入阻断）。

## 4. AC-3：首批缺口、排序与既有任务覆盖

### 4.1 按玩家影响排序的首批缺口

| 序 | 缺口 | 玩家影响 | 范围 | 依赖 | 需要的产品决定 | 最小可验场景 | 当前盲区 | 串/并 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| G1 | 2024 擒抱/推撞豁免反向 | 5.5e 战斗结果错（谁被控反过来） | `tools/combat-sim/src/engine/actions.rs` + `tests/combat_actions.rs` | 无 | 无（纯缺陷修复）；修法二选一：让 save 分支返回“攻击者是否成功”，或调用处对 save 取反 | 同一 fixture 两个方向：PASS→目标自由、FAIL→目标被擒抱/击倒；两版都跑 | 2024 其它 save 型战斗动作是否同病（本报告只证了擒抱/推撞） | 串行（先修，后续战斗类任务以它为基线） |
| G2 | SRD 法术结构化元数据缺失 | 常用法术无法机器结算，DM 只能整段裁定 | 由 #373 承接（导入管线 + 两版 pack + 测试） | #369 已关闭；**#335 仍为 PLANNED**（其自身依赖 #334 已收口），#373 需等 #335 达到 VERIFIED（合并 + 主分支复验）后才能执行 | 元数据覆盖 ≥95% 的口径、`manual` 标记边界 | 两版随机抽 10 个法术：等级/成分/范围/持续/主伤害骰齐全；复杂法术标 `manual`；重复运行零 diff | 复杂效果（控制/召唤/变形）仍 manual；升环骰表是否够用 | 数据线与 G1 文件不重叠，但实际开工受 #335 的依赖门串行 |
| G3 | 法术效果结算批次 1 | 伤害/治疗类法术要能“一键结算 + 扣槽 + 记日志” | 新任务：`cast` 读结构化主伤害/治疗骰与升环表 | G2 合并并 VERIFIED | 哪些效果进自动、哪些保持 manual（与 #183 自动化默认对齐） | 火球/治疗真言等 3 个常见法术：目标选择、豁免/命中、伤害、槽位、日志全对 | 多目标与区域几何、反应窗口 | 串行（G2 之后） |
| G4 | 成长提交与 ASI/Feat 选择 | 升级只能改数值，玩家选不了专长/属性提升 | 新任务：受保护提交的 Windows 方案 + schema 11 迁移 + 选择器；或明确以受审计手改回退收口 | #264 结论、平台口径 | 章程 2026-11-30 已冻结 `advancement-*` 扩展、不追加 POSIX 模拟；待决定的是：接受 M3.5 手改回退即可，还是另设计 Windows 安全的受保护提交 | 合成 8 级角色：预览、选择 `str+1,con+1`、恰好一次提交、中断后可恢复（或手改 + `integrity accept` 留痕） | 并发/掉电/跨平台持久性 | 并行（与战斗/法术线不同文件），但需要所有者先确认平台口径 |
| G5 | 社交与探索最小层 | 交涉只有检定，没有态度/影响力；旅行/危险完全没有 | 新任务：态度与 DC 修正 + 少量旅行/危险；复用 entity/relation/knowledge | 无 | 范围决定：1.14/1.13 做到什么程度算“典型跑团够用” | 一次谈判（态度变化 → DC 修正 → 结果入台账）＋一次旅行（时间/口粮/随机事件） | 与知识 API 的可见性边界 | 并行 |
| G6 | 反制/解除链 | 高级战斗反应缺失 | 先 #335（元数据样本）→ #336（契约）→ 实现任务 | #335（仍 PLANNED）→ #336 → 实现 | 反制链上限、长施法触发、持久化 | 两版各一次 Counterspell：触发、槽位、无效施法、重复确认拒绝 | 召唤/变形/幻象等后续批次 | 串行链，但可与 G4/G5 并行 |

排序理由：G1 是唯一“现在就是错”的项，且影响两个 2024 规则集，必须先修；G2/G3 决定施法轴能否从“手写 17/19”走向“典型法术可结算”，但 G2 受 #335 的依赖门约束（#335 仍为 PLANNED），实际开工串行于 #335 收口；G4 决定成长轴能否闭环（受平台口径约束）；G5/G6 是覆盖面扩展。除 G1→G3、G2→G3、G6 链内串行外，其余可并行。

### 4.2 #335 / #336 / #373 能覆盖什么、不能覆盖什么

| 任务 | 能覆盖 | 不能覆盖 |
| --- | --- | --- |
| [#373](https://github.com/ctrlshiftaltdel/TalkDND/issues/373) 确定性 SRD 法术元数据提取（AC：≥95% 基础字段、复杂效果标 `manual`、双版 `content check` 0 error、重复运行零 diff） | B3 的**元数据一半**：等级、学派、施法时间、成分（含昂贵/消耗）、仪式、专注、范围/持续文本、职业列表、可确定解析的主伤害/治疗骰与戏法/升环骰表；把“0/319、0/339”变成可核对的数据底座，并让 A5 的检索/准备/校验先受益 | 不解决“效果怎么结算”：控制、召唤、变形、区域持续等仍标 `manual`；不解决反制/解除（那是 #335/#336）；不解决多目标/几何与反应窗口；不给升环之外的复杂效果建模 |
| [#335](https://github.com/ctrlshiftaltdel/TalkDND/issues/335) 两版 Counterspell / Dispel Magic 元数据样本 | 为反制/解除提供两版隔离的元数据样本与 `content check` 回归；是 #336 的前置 | 只覆盖两个法术的元数据，不是结算；不覆盖其它高级法术 |
| [#336](https://github.com/ctrlshiftaltdel/TalkDND/issues/336) 冻结两版 Counterspell 结算契约 | 反制链的书面契约、资源事务边界与正负用例设计；把“人工裁定”变成“有据可依的实现输入” | 本身是设计/文档任务，不含实现；不覆盖 Dispel、召唤、长施法状态机 |

依赖现状（2026-12-01 核对）：#369 已关闭；**#335 仍为 PLANNED**（本身依赖 #334，后者已收口）；**#373 只有在 #335 达到 VERIFIED（合并 + 主分支复验）后才能执行**；#336 依赖 #335。因此“#335 → #336 → 实现”和“#335 → #373 → G3”都是硬依赖链，不能把 #373 当作已可开工。

结论：**这三条任务合起来能补齐“施法数据 + 一个高级反应的设计”**，但都不能单独清掉 B1（2024 结算反向）、B4（测试盲区）与 B2 的受保护提交能力（B2 有 M3.5 手改回退，非阻断）；也不会自动补社交/探索/怪物施法/遭遇构建。它们应作为 G2/G3/G6 的组成部分，而不是 90% 交付的全部。

### 4.3 给 Master 的任务包输入（不自行建单）

- G1：缺陷修复，最小路径 `tools/combat-sim/src/engine/actions.rs` + `tools/combat-sim/tests/combat_actions.rs`；验收必须包含“PASS→自由 / FAIL→受条件”双向断言与两版回归；合并门按 `docs/PROJECT.md`。
- G2/G3：以 #373 为数据前置；G3 另立任务时必须写清“哪些效果自动、哪些 manual”，并引用 #183 自动化默认与本章程的 LIVE 更新。
- G4：先确认平台口径（章程已冻结扩展、不追加 POSIX 模拟）；决定是接受 M3.5 受审计手改回退，还是另立 Windows 安全的受保护提交；不得在未决前承诺“受保护成长闭环”。
- G5/G6：按 #183 的 1.13/1.14/1.10 主题拆；#335/#336 保持既有依赖顺序，不提前并入 G3。

## 5. 取证命令与实际退出码（本机实测）

> 说明：临时游玩目录记为 `<PLAY>`，所有命令都在其中运行；Windows 二进制为 `.exe`。`<PLAY>` 由 `git archive HEAD LetsPlay` 导出后放入两个二进制。

| # | 命令（摘要） | 退出码 | 关键输出/用途 |
| --- | --- | --- | --- |
| 1 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- fetch-binary` | 2 | `gh run download failed`（制品域名网络失败），改走本地构建 |
| 2 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- install-local` | 0 | release 构建并安装 `LetsPlay/bin/{talkdnd,combat-sim}.exe` |
| 3 | `git archive HEAD LetsPlay \| tar -x -C <PLAY> --strip-components=1` | 0 | 仅跟踪文件的干净游玩目录（118 文件） |
| 4 | `<PLAY>/bin/talkdnd.exe start`（空目录） | 1 | `error: no saves yet; start one with talkdnd new` |
| 5 | `... new --ruleset 5e-srd --scope 0` | 0 | 创建 `Saves/2026-12-01-01` |
| 6 | `... chargen set/species/class/level/fighting-style/background/array/assign/asi/skills/languages/tools/class-equipment/equipment/spells/name/traits/...` | 0（逐条） | 2014 Fighter 建卡；`validate` 0 error / 1 warning；`sheet`、`confirm` 均 0 |
| 7 | `... new --ruleset 5.5e-srd --scope 0` 及 2024 Wizard 建卡序列 | 0 | 创建 `2026-12-01-02`；`validate` 0 error / 4 warning；`sheet`、`confirm` 0 |
| 8 | `... start`（2014 档） | 0 | 摘要 + `content check：0 error(s), 315 warning(s)` |
| 9 | `... --save 2026-12-01-02 start --no-pdf2md` | 0 | 2024 档摘要；`content check：0 error(s), 347 warning(s)` |
| 10 | `bin/combat-sim.exe content check --campaign Saves/<档>/combat/campaign.yaml` | 0 | 两版均 0 error；告警含 `has a spell tag but no spell metadata` |
| 11 | `combat-sim quick/init/status/attack/move/grapple/shove/damage/condition/deathsave/rest` | 0（合法时） | 2014 战斗全流程；`no Attack action attacks left` 退出 1 属预期预算 |
| 12 | 2024 `grapple`（新 head 复验：种子 95 / 91） | 0 | 种子 95 `PASS`→被擒抱；种子 91 `FAIL`→无事（反向）；推撞同验 |
| 13 | 2024 `shove` 种子 95 | 0 | `PASS`→prone（反向） |
| 14 | `combat-sim cast lila magic-missile guard` / `... guard mimic guard` | 0 | 扣槽、逐骰、多目标分伤害 |
| 15 | `combat-sim reaction <ID> take` / 再次 `take` | 0 / 1 | 护盾 AC+5 改判；重复确认被拒 |
| 16 | `combat-sim ready ... --ability fire-bolt` → `reaction take` | 0 | 准备动作触发并消耗反应 |
| 17 | `talkdnd scene/time enable/time set/time advance/check/oracle/memory/entity/relation/reveal/secret/guard` | 0（泄漏时 guard 为 1） | 探索、时间、社交、线索、剧透守卫 |
| 18 | `talkdnd knowledge search/context/cite` | 0 | 稳定 id、citation、可见性 |
| 19 | `talkdnd xp add/level-up/xp show` | 0 | 300 XP → 2 级，HP 12→20 |
| 20 | `talkdnd advancement submit` / `recover` | 1 / 1 | **本机 Windows**：submit 退出 1（缺 schema 11 协议控制文件），recover 只读 `in_doubt`；准入要求 Linux ext4（`advancement_admission.rs:188`）。**跨平台证据引用 #334**（PR #388 @ `57fa8c77`：Linux `admitted=true`，Windows/macOS `admitted=false` refusal path），不用本机结果外推 |
| 21 | `talkdnd migrate --dry-run` | 0 | 只读预览身份绑定摘要，不写 |
| 22 | `talkdnd checkpoint ... / checkpoint snapshot / snapshot diff / checkpoint restore --yes` | 0 | 快照、结构化差异、先备份再恢复 |
| 23 | `talkdnd check` | 0 | 全程 `integrity: OK` |
| 24 | `talkdnd new --ruleset 5e-full --scope 0` → `start` | 0 / 1 | 失败关闭，列出缺失三本书 |
| 25 | `talkdnd new --ruleset 2014 --scope 0` → `start` | 0 | 迁移为 5e SRD |
| 26 | `combat-sim simulate --from-state q1 --runs 200 --seed 114` | 0 | 200 场 9 ms，胜率 enemy 45 / party 155 |
| 27 | `uv run --no-project python`（只读统计） | 0 | 法术：319/339 条，`spell` 元数据 0/0，手写 17/19；怪物：334/341，`spellcasting` 非空 0/0 |

完整日志与临时存档只留在本机；本报告只保留可复跑的命令与汇总数字。

## 6. 未测、限制与盲区

1. **发布制品与三平台解包未测**：本机 `fetch-binary` 失败，审计用同一 HEAD 的本地 release 构建；PLAN 要求的“三平台干净发布包”仍需在 CI 资产上复验。
2. **pdf2md 与真实书籍未测**：合成目录没有 PDF，`adventure section` 按预期失败；OCR/索引质量不在本报告结论内。
3. **FULL 资产未测**：没有合法 FULL pack，只验证了失败关闭与 `library packs` 状态。
4. **长施法交接未测**：`time casting` → `combat-sim long-cast` 需要专门 fixture。
5. **多会话长战役未测**：只覆盖 1 会话 + 2 进程 + 1 次检查点恢复。
6. **2024 其它 save 型动作未逐一验证**：本报告只证了擒抱/推撞；同类实现若共用 `resolve_action_save` 语义，需要一并排查（这正是 G1 的盲区）。
7. **自动化三层覆盖只读展示**：`settings automation show` 的存档/场景/遭遇优先级没有做三层实际覆盖实验。
8. **主检出目录不干净**：审计使用 `git archive HEAD` 的干净导出；本机主检出存在未提交的 `LetsPlay/Rules/combat/**` 改动，不影响本报告基线，但说明“当前工作区 ≠ HEAD”，任何以工作区为证据的结论都要重新核对。

## 7. 风险与回退

- 本报告只新增一个文档文件，不改规则、不改存档、不改源码；回退为 `git revert` 本 PR。
- 报告中的结论以合并 head `363c4c58a78d51a5264a97284d9d555fda15e5e5`（`origin/main` @ `c7e44a76`）为准；主线自首轮基线只增文档，源码/测试/规则数据未变（`git diff` 为空），§2.4、§2.6、§5 的关键命令已在新 head 上复跑。若主线再次变化，需要重新复验 B1 的双向断言。
- 发布范围、规则语义、平台承诺与 FULL 资产仍由所有者决定；本报告不构成任何发布批准。
