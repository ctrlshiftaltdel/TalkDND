# CLI 最终版 · 可复算的跑团体验验收矩阵（2026-12-02）

> 任务：[#435](https://github.com/ctrlshiftaltdel/TalkDND/issues/435)（CLI 最终版 · 形成可复算的跑团体验验收矩阵）。
> 本报告是**单份草案**：只把“约 90% 典型跑团体验”拆成可复验场景、证据与可复算的评分提案，不批准发布、不改变产品范围、规则、平台承诺或既有章程，也不宣称产品已经达到该比例。评分、权重、通过线与发布门均**待项目所有者批准**。
> 设计目标权威：[`docs/PLAN.md`](../PLAN.md)「CLI 最终版优先」「体验验收方向」；场景轴与初始缺口来自 [#406 审计](2026-12-01-cli-final-playability-audit.md)。任务状态只在 Issue 载体。

## 0. 结论摘要

- **12 个场景族覆盖任务要求的 7 个领域**：开局/建卡、探索/世界时间、交涉/线索、战斗/施法/反应、成长、续档/完整性、长战役连续性；另列四规则集与平台、自动化与玩家决定权、内容检索与保密三个横向族。每族逐项给出玩家动作、可观察结果、适用平台/规则集、可复验入口、证据引用与归类。
- **现有证据是窄路径而不是全平台结论**：两版 SRD 在 Windows 与 Linux 的若干路径已由已验收报告覆盖；`#433`、`#437`、`#439` 已验收；`#428` 已合并（登记仍为 `MERGED`，主分支 CI 全绿），`#335` 待决策；`#437` 只证明 Linux x86_64 + `5.5e-srd` 的 dry 演练归档，`#439` 只证明 Linux x86_64 + `5.5e-srd` 的长施法（Mending 零耗槽；合成扣费另标），均不是已发布资产/2014 证据。两版 FULL、macOS、真实书籍/pdf2md、反制仍**未验或缺失**。已验收报告也不能外推到它自己声明的未测边界。
- **评分提案可复算且单位统一**：固定分母 53 个体验单元（EU）、11 条轴、权重合计 100；单 EU 得分 `s_e ∈ {0, 0.5, 1}`（EU 分）；轴得分率 `r_i` 无量纲；轴贡献 `c_i = w_i × r_i` 为 100 分制加权分；总分 `S = Σc_i`，阈值同为 100 分制。只有最终候选上的场景证据可计分，`MERGED` 不自动计 1；未验按 0 计入总分并另列未测率；人工裁定按 M1–M4 分级计分，M3 每轴设上限，M3.5 必须留痕。
- **发布阻断独立于总分**：即使合成算例达到 `S = 96.4571`（100 分制，约 96.46%），只要结构化法术元数据口径、FULL/macOS 零证据或最终发布制品未复验等阻断门未清，仍不发布；反之总分低于 90 也不发布。
- **当前不给出官方百分比**：本报告的算例全部是**合成**数据，只证明公式可复算与阻断不可被分数掩盖；现有已知缺口没有被计成通过。

## 1. 基线与取证口径

| 项 | 值 |
| --- | --- |
| 规划 / 代码基线 | `98693d297250ea4a85530fd8f503acb244033d76`（`origin/main`，续修时合并；本分支合并提交 `399b1648`；含 #428、#433、#437、#439 报告） |
| 任务分支 / Worktree | `task/435-cli-final-release-acceptance` / `.worktrees/task-435-cli-final-acceptance` |
| 运行平台 | Windows 10.0.26100 x64；Git Bash；ZCode Desktop 人工多会话 |
| 代码版本 | 根 `Cargo.toml` 为 `1.8.0`；最新 GitHub Release 仍是 `v1.7.1`（2026-11-26），**不含** #410 的擒抱/推撞修复 |
| 证据来源 | 仓库内已合并报告、GitHub Issue/PR 时间线与 CI；本机只做只读核对与项目检查 |
| 数据边界 | 只用公开 SRD、合成场景与脱敏汇总；不复制规则书/冒险书正文、真实存档、DM 秘密或个人路径 |

### 1.1 场景归类定义

| 归类 | 含义 | 计分含义（提案，见 §3.3） |
| --- | --- | --- |
| **GitHub 已验收** | 对应 Issue 已 CLOSED / `status:verified`，且报告内有实测命令与结果 | 可作为 PASS 证据；仍受该报告的未测边界限制 |
| **已合并（MERGED）** | 报告已合并、主分支 CI 全绿，但 Issue 登记仍为 `MERGED`（未 `VERIFIED`） | 不自动计分；只有最终候选 head/制品上的场景复跑证据才按 PASS 计。合并证据保留为待复验来源 |
| **待决策** | Issue/PR 停在 `NEEDS_HUMAN_DECISION`，需要所有者选择 | 不按通过计；是否阻断由 §3.6 的门单独判定 |
| **DM 人工裁定** | 程序掷骰/记账后由 DM 做叙事或临场判定；按 M1–M3.5 分级 | M1/M2 不影响该 EU 的机械判定；M3/M3.5 记 0.5 并受限 |
| **未验** | 有能力但当前平台/规则集/资产没有实测 | 按 0 计，并进入未测率；不得写成通过 |
| **缺失** | 没有对应 CLI 能力，只能整段口头裁定 | 按 0 计；是否阻断由 §3.6 的门单独判定 |

### 1.2 证据新鲜度规则

- 每条 PASS 必须能定位到**当前发布候选 head** 或**当前发布制品**；旧 head、旧版本、其它平台的结果只作历史证据。
- `v1.7.1` 发布包与 `main@1.8.0` 是两个不同制品：发布包证据不能证明 #410 修复存在，源码/CI 证据也不能证明发布包已包含它。
- `#428` 已合并（PR #431，合并 `458431a8`；Issue 登记仍为 `MERGED`，主分支 CI run 46800041633 success）；`#335` 待决策（`NEEDS_HUMAN_DECISION`）；`#433` 已 CLOSED / `status:verified`（PR #434 合并 `36497f32`）；`#437` 已 CLOSED / `status:verified`（PR #438 合并 `741af8ee`，Linux 2024 SRD dry 演练归档）；`#439` 已 CLOSED / `status:verified`（PR #440 合并 `98693d29`，长施法交接与重启）。
- **评分只采用最终候选上的场景证据**：合并到主分支、主分支 CI 全绿或 Issue CLOSED 本身不自动计 1；`MERGED` 必须在最终候选 head/制品上复跑后才按 PASS 计。

## 2. AC-1：典型跑团场景矩阵

### 2.1 场景族与可观察结果

| ID | 玩家动作（可复验入口） | 可观察结果 | 平台 / 规则集 | 证据引用 | 归类与缺口 |
| --- | --- | --- | --- | --- | --- |
| **S1 安装/开局** | 空目录运行 `talkdnd start`；再 `talkdnd new --ruleset <rs> --scope 0` | 无档时退出 1 并给出 `talkdnd new` 引导；建档后生成存档、复制 rulings 默认、打印下一步 | Windows 10 / Linux Debian 13；`5e-srd`、`5.5e-srd` | #406 §2.1、#414 §3 | **已验收**（SRD 两版）；FULL 开局见 S11 |
| **S2 建卡** | `chargen set/species/class/level/background/array/assign/asi/skills/equipment/spells/name` → `validate` → `sheet` → `confirm` | 属性、HP、AC、技能、装备与法术写入角色卡；非法背景加值被拒；`validate` 失败时 `sheet/confirm` 拒绝写入 | Windows 10；`5e-srd`（Fighter 1）、`5.5e-srd`（Wizard 1） | #406 §2.1、§2.7；#427 §3.4 | **已验收**（SRD 两版、单角色）；FULL 建卡未验 |
| **S3 探索/世界时间** | `scene`、`known`、`time enable/set/advance/show`、`check <PC> <skill> --dc`、`oracle yes-no` | 场景与已知事实写入；世界时间跨进程回显；检定显示原骰+加值 vs DC；oracle 走骰子引擎 | Windows 10 / Linux Debian 13；`5e-srd`、`5.5e-srd` | #406 §2.2；#427 §3.2 | **已验收**（窄路径；DC 与后果为 **M2 裁定**）；旅行/天气/觅食/危险 **缺失**；冒险正文读取依赖外部资产 **未验** |
| **S4 交涉/线索** | `check <PC> persuasion --dc`、`entity add`、`relation add/context`、`reveal add`、`knowledge search/cite/context`、`secret add`、`guard <文本>` | 检定入日志；实体/关系稳定 ID；揭示进入 `known` 与摘要；知识检索返回来源与可见性；剧透守卫命中未揭示秘密时退出 1 | Windows 10 / Linux Debian 13；`5e-srd`、`5.5e-srd` | #406 §2.3；#427 §3.1 | **已验收**（检定+台账+知识+守卫；NPC 态度与后果为 **M2 裁定**）；态度/影响力/群体检定/雇佣/ Downtime/宝藏表 **缺失**；#421 只有设计已验收，未实现 |
| **S5 战斗核心与 2024 擒抱/推撞** | `combat-sim quick/init/status/attack/move/grapple/shove/damage/condition/deathsave/rest` | 先攻、命中/伤害、逐格移动与借机攻击、条件、死亡豁免、休息；2024 擒抱/推撞按目标豁免结果正确施加或拒绝条件 | Windows 10 / Linux Debian 13；`5e-srd`、`5.5e-srd` | #406 §2.4；#410 + PR #413；`tools/combat-sim/tests/combat_actions.rs:489-553,622-769` | **已验收**（#410 已合并，双向用例存在）；v1.7.1 发布包**不含**该修复；2014 推撞受攻击预算阻挡的单独路径 **未验** |
| **S6 施法/反应/待决跨会话** | `cast <PC> magic-missile <目标...>`、`reaction <ID> take/pass`、`ready ... --on attacked` | 扣法术位、逐骰伤害、多目标分伤；Shield 改判命中；准备动作在触发时执行；待决反应跨进程恢复且只结算一次 | Windows 10（#406）/ Linux Debian 13（#433）；`5e-srd`、`5.5e-srd` | #406 §2.4；#433（已验收；制品 `25b100f8` / PR #434 `e8168210` / 合并 `36497f32`） | **已验收**（手写层法术/反应；未建模法术按 **M3** 计）；随包 SRD 法术结构化元数据 **0/319、0/339**；反制/解除/长施法 **缺失/未验**；#335 元数据样本**待决策** |
| **S7 成长** | `xp add`、`level-up <PC>`、`xp show`；`advancement submit/recover` | XP 越阈值、升级改 HP/熟练/资源并提示 ASI/专长；`submit` 在无 schema 11/ext4 时失败关闭；手改经 `integrity accept --reason` 留痕 | Windows 10 / Linux Debian 13；`5e-srd`、`5.5e-srd` | #406 §2.5；#427 §3.4；#334 | **已验收**（数值/HP/熟练跨会话）；ASI/Feat 选择 **缺失**；Windows 受保护提交 **缺失**，按 M3.5 手改回退；#334 证明 Linux admitted、Windows/macOS refusal path |
| **S8 续档/完整性** | `checkpoint`、`checkpoint snapshot`、`snapshot diff`、`checkpoint restore --yes`、新进程 `start --no-pdf2md`、`check` | 快照 9 文件、结构化差异、恢复前整档备份；新进程摘要回显队伍/时间/记忆/检查点；`integrity: OK` | Windows 10（v1.7.1 发布包 + 源码构建）/ Linux Debian 13；`5e-srd` | #406 §2.5；#414 §3–§4；#427 §2–§3 | **已验收**（Windows 发布包与 Linux 源码/制品）；macOS 发布包 **未验** |
| **S9 长战役连续性** | 三场独立进程接同一存档；`memory add/list`、`time event add/list/done`、`original add/status`、`level-up --milestone` | 三场后记忆/世界时间/事件状态/章节预算/等级 3+ HP 与资源一致；`dm_only` 只在 `--all` 出现；章节超预算被拒 | Linux Debian 13；`5e-srd`（单角色 fighter 3→5） | #427 §2–§3；#433（2024 战斗待决，已验收） | **已验收**（窄路径：单规则集、单角色、探索/社交为主；章节进度轨为 **M3.5 受审计手改**）；2024 跨会话战斗见 #433 已验收；多角色/长战斗/强杀恢复 **未验** |
| **S10 自动化/玩家决定权** | `settings automation set/show/reset`（存档/场景/遭遇三层）；尝试 `player_choice auto` / `reaction auto` | 遭遇 > 场景 > 存档默认；未覆盖类别继承；切换不串用；逐层 reset 回退；`auto` 被拒且不写盘；成功操作写会话审计 | Linux Debian 13；`5e-srd` | #428（已合并，PR #431 合并 `458431a8`） | **已合并（MERGED）**；三组实测（三层优先级、`auto` 拒绝、reset/持久化）与主分支 CI run 46800041633 success 保留为证据；未在最终候选复跑，计分按 0；2024/Windows、未知 id 拒绝、真实战斗内切换 **未验** |
| **S11 四规则集与平台** | `options --ruleset`、`new --ruleset 5e-full/5.5e-full`、`library packs`、`start` | SRD 两版可选；FULL 缺书时 `start` 失败关闭并逐本列出缺失；旧值 `2014/2024` 迁移为对应 SRD | Windows 10 / Linux Debian 13；四规则集 | #406 §2.7；#414 §4；#437 §2–§3 | **已验收**（SRD 两版 + FULL 失败关闭）；#437 只补 Linux x86_64 + `5.5e-srd` 的 dry 演练归档，不是已发布资产；FULL 合法资产加载 **未验**；macOS **未验** |
| **S12 内容检索与保密** | `knowledge search/context/cite`、`secret add`、`guard`、`memory list` 默认 vs `--all`、`start` 摘要 | 稳定 ID/来源/可见性；秘密词守卫；玩家视图不透出 `manual`/`dm_only`；摘要不泄露 DM 秘密 | Windows 10 / Linux Debian 13；`5e-srd`、`5.5e-srd` | #406 §2.3；#427 §3.1–§3.2；#430 | **已验收**（窄路径）；#427 观察到 `start` 警告点名 `dm_only` 事件存在，待所有者裁定是否算玩家可见面 |

与 #406 的 11 条轴对应：S1/S2→A1，S3→A2，S4→A3，S5→A4，S6→A5，S7→A6，S8→A7，S9→A8，S11→A9，S10→A10，S12→A11。一个场景族可以覆盖多条轴的子场景，但计分仍按 §3.1 的 53 个 EU 清单逐项记账。

### 2.2 证据入口清单

| ID | 证据 | 交付时状态 | 覆盖 | 明确不覆盖 |
| --- | --- | --- | --- | --- |
| E1 | [#406 审计报告](2026-12-01-cli-final-playability-audit.md)（PR #409 合并） | CLOSED / `status:verified` | 53 EU、11 轴、两版 SRD 的 Windows 窄路径、缺口排序 | FULL、macOS、真实书籍、多会话长战役、发布制品 |
| E2 | #410 擒抱/推撞修复 + PR #413（合并 `c821674b`） | CLOSED / `status:verified` | 2024 save 语义取反修复；双向确定性用例 | v1.7.1 发布包；2024 其它 save 型动作 |
| E3 | [#414 发布包报告](2026-12-01-cli-release-package-continuity.md)（PR #416 合并） | CLOSED / `status:verified` | v1.7.1 Windows x86_64 包、哈希/清单、5e-srd 探索与跨进程续档 | Linux/macOS、FULL、pdf2md、战斗、#410 修复 |
| E4 | [#427 长战役报告](2026-12-01-cli-long-campaign-continuity.md)（PR #429 合并） | CLOSED / `status:verified` | Linux 1.8.0、5e-srd、三会话记忆/时间/章节预算/等级 3+ | 2024、多角色、长时间战斗、强杀恢复、FULL |
| E5 | #428 自动化报告（PR #431 head `4fb2b8e2`，合并 `458431a8`；制品 run 46637777368 @ `3ef29b67`） | MERGED（主分支 CI run 46800041633 success；登记仍为 `MERGED`，未 `VERIFIED`） | Linux 1.8.0、5e-srd 三组实测：三层优先级、`auto` 拒绝、reset/持久化 | 2024、Windows、真实冒险 id、战斗内切换 |
| E6 | #433 待决反应报告（制品 run 46670892719 @ `25b100f8`；PR #434 head `e8168210`；合并 main `36497f32`） | CLOSED / `status:verified` | Linux 1.8.0、5.5e-srd Shield 待决跨进程 take/pass/重复拒绝 | 其它规则集/平台、崩溃恢复、长期战役 |
| E7 | [#421 交涉设计](2026-12-01-cli-social-negotiation-first-slice.md) | CLOSED / `status:verified` | 态度、交涉、线索的首批设计 | 任何实现；S4 的态度/影响力仍缺失 |
| E8 | #334 三平台成长首阶段验收 | CLOSED / `status:verified` | Linux `admitted=true`；Windows/macOS refusal path | Windows/macOS 受保护提交可用性 |
| E9 | #430 关系可见性修复 | CLOSED / `status:verified` | 玩家视图隐藏实体不参与解析 | 其它知识/保密边界 |
| E10 | #335 Counterspell/Dispel 元数据样本（PR #419 Draft head `af34382f`） | OPEN / `NEEDS_HUMAN_DECISION`（待决策） | 两版两个法术的元数据样本 | 结算实现；其余 300+ 法术 |
| E11 | [#437 Linux 演练归档](2026-12-02-cli-linux-release-rehearsal.md)（PR #438 合并 `741af8ee`；演练 run 46796749838） | CLOSED / `status:verified` | Linux x86_64 + `5.5e-srd` dry 归档：2024 建档、掷骰、短战斗/Shield 待决、重启续档、包内清单与隐私排除 | 已发布资产、macOS/Windows、FULL、pdf2md、崩溃恢复、长期战役 |
| E12 | [#439 长施法报告](2026-12-02-cli-long-cast-handoff.md)（PR #440 合并 `98693d29`；制品 run 46800041687 @ `458431a8`） | CLOSED / `status:verified` | Linux x86_64 + `5.5e-srd`：探索/战斗交接、重启、60/60 完成；Mending 零耗槽 + 合成 `synthetic-slow-mend` 扣费案例 | 2014、其它平台、反制/解除、崩溃恢复、真实存档 |

> 三个标识分开记账：**#433** 制品来源 head `25b100f8`（build-artifacts run 46670892719），报告 PR #434 head `e8168210`，合并入 main `36497f32`；**#428** 制品来源 head `3ef29b67`（run 46637777368），PR #431 head `4fb2b8e2`，合并 `458431a8`，Issue 登记 `MERGED`；**#335** 只有 Draft PR #419，尚未合并。

### 2.3 边界说明

- **已验收 ≠ 全部子场景通过**：每份报告都声明了自己的未测边界；本矩阵按报告的实测范围归类，不把“同轴其它子场景”顺带算通过。
- **在审/合并状态分开记账**：`#428` 已合并但登记 `MERGED`（未 `VERIFIED`），主分支 CI 全绿；`#335` 仍 `NEEDS_HUMAN_DECISION`，只按待决策引用；`#433` 已合并并验证，见 E6。任何后续合并都要在合并后的主分支 head 上重新归类并复跑。
- **发布制品与源码分开**：`v1.7.1` 是当前最新 Release，但 `main` 已是 `1.8.0` 且包含 #410 修复；`#437` 的 Linux 包是 `dry` 演练归档、**不是已发布资产**。任何“发布包已修复/已验收”的说法都需要新的发布制品证据。
- **DM 人工裁定不是失败**：叙事（M1）、选 DC/态度（M2）是 AI DM 的本职；只有替代程序该做的记账（M4）才算该 EU 失败。分级见 §3.3。

### 2.4 #437 Linux 2024 SRD 演练归档（范围）

- 制品：`release.yml` `workflow_dispatch` run 46796749838；`talkdnd-letsplay-dry-linux-x86_64.tar.gz`，SHA-256 `4872eec4…`，1.8.0；基线 main `36497f32`。
- 覆盖：Linux x86_64 + `5.5e-srd` 的 2024 建档、一次掷骰、Round 1–2 短战斗与 Shield 待决、独立进程重启续档、包内清单与隐私排除。
- 范围：`dry` 演练归档，**不是已发布资产**，未创建 tag/Release；不覆盖 macOS/Windows、FULL 书 pack、PDF/pdf2md、崩溃恢复、长期战役或其它规则集。
- 用途：只作为 A5-03（take）、A5-05（重启后续结算）、A9-02（347 告警计数）的补充证据；A1-03、A7-04 **不使用 L437**，因为该演练没有逐项复现它们的完整预期（2024 建卡的背景加值/HP/AC 与 start+check 摘要）。

### 2.5 #439 Linux 2024 SRD 长施法（范围）

- 制品：`build-artifacts` run 46800041687 @ `458431a8`，Linux x86_64，1.8.0；报告 PR #440 合并 `98693d29`。
- 覆盖：`5.5e-srd` 的探索 30 秒 → 战斗 42/60 秒 → 重启 → 60/60 完成；Mending（已发布手写层、零耗槽戏法）；合成 `synthetic-slow-mend`（明确标注的合成能力，验证扣 1 槽与重复结算不再扣）。
- 范围：只 Linux x86_64 + 2024 层；**Mending 零耗槽**与**合成扣费**分开记账，合成能力不是规则数据或已发布法术；2014、其它平台、反制/解除、崩溃恢复未测。
- 用途：只更新 A5-07 的长施法部分；A5-06 的反制/解除仍是 M3/缺失。

## 3. AC-2：可复算的评分与发布阻断提案

> 本节全部是**提案**。权重、通过线、人工裁定容忍度、阻断范围和发布号均待所有者批准；本报告不据此宣称任何当前比例。

### 3.1 分母：53 个体验单元

分母不是规则条目数，而是一次典型短战役里玩家必须与程序交互或必须由程序结算的片段：

> 典型跑团 = 3 次会话、每次 2–3 小时、等级 1→3、约 4 场遭遇、1 次长休、1 次跨会话恢复。

把其中可观测的交互片段抽成 53 个固定合成脚本（EU），每个脚本带固定种子、固定 fixture、期望输出、期望状态与期望日志。分母**固定为 53**，不因未测或缺失而缩小；这样“少测”不会自动抬高比例。

状态图例：`PASS` = 有已验收报告或已合并修复的实测；`MERGED` = 报告已合并、主分支 CI 全绿，但登记仍为 `MERGED`（未 `VERIFIED`），**不自动计分**，须在最终候选复跑；`M3` / `M3.5` = 按 §3.3 计 0.5；`NOT_RUN` = 有能力但未实测；`MISSING` = 无对应能力。状态只说明证据来源，不代表官方百分比。

| EU | 轴 | 玩家动作 / 复验入口 | 预期可观察结果 | 实测平台 / 规则集 | 证据制品 | 证据状态 |
| --- | --- | --- | --- | --- | --- | --- |
| A1-01 | A1 | 空目录 `talkdnd start`；`talkdnd new --ruleset 5e-srd --scope 0` | 无档退出 1 并提示 `talkdnd new`；建档生成存档、rulings 默认与下一步 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.1） |
| A1-02 | A1 | `chargen` 2014 Fighter 1 → `validate` → `sheet` → `confirm` | `str16 dex15 con14 int9 wis13 cha11`；HP 12 AC 14；`validate` 0 error | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.1） |
| A1-03 | A1 | `chargen` 2024 Wizard 1 → `validate` → `sheet` → `confirm` | 背景 `int+2 wis+1`；HP 7 AC 12；`validate` 0 error | Windows 10；`5.5e-srd` | `A406` | PASS（#406 §2.1） |
| A1-04 | A1 | `options --ruleset`；`new --ruleset 5e-full`；`start`；`library packs` | SRD 清单正确；FULL 缺书时 `start` 退出 1 并逐本列出缺失 | Windows 10；四规则集 | `A406` | PASS（仅失败关闭；FULL 加载 `NOT_RUN`；#406 §2.7） |
| A1-05 | A1 | `new --ruleset 2014`；`start` | 摘要显示 5e SRD；`save-meta.yaml` 为 schema 10；无旧值残留 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.1） |
| A2-01 | A2 | `scene "Gatehouse at dusk"`；`known` | 场景写入；`known` 只列已揭示事实/已知实体 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.2） |
| A2-02 | A2 | `time enable`；`time set --date ... --phase evening`；`time advance --hours 2` | 日期/时段/已过天数正确；`start` 摘要回显 | Windows 10 / Linux Debian 13；`5e-srd` | `A406` + `L427` | PASS（#406 §2.2；#427 §3.2） |
| A2-03 | A2 | `check Yier perception --dc 12` | `1d20(9)+3=12 vs DC 12 PASS`；日志含原骰与加值 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.2） |
| A2-04 | A2 | `oracle yes-no` | 1d6 判定返回 `yes`/`no`，走 `combat-sim` 骰子引擎 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.2） |
| A2-05 | A2 | `adventure section --list`；旅行/天气/觅食命令 | 读书依赖外部资产；旅行/天气/觅食/危险无 CLI 能力 | 未验 / 缺失 | 无 | MISSING（adventure `NOT_RUN`；#406 §2.2） |
| A3-01 | A3 | `check <PC> persuasion --dc 15` | 程序掷骰并写日志；NPC 态度与后果由 DM 按 M2 裁定 | Windows 10；`5e-srd` | `A406` | PASS（机械部分；#406 §2.3） |
| A3-02 | A3 | `entity add --type npc/location`；`relation add`；`relation context` | 返回 `E-001`/`E-002`、`R-001`；context 汇总生效关系 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.3） |
| A3-03 | A3 | `reveal add "..."`；`known`；`start` | `揭示 #1`；`known` 与摘要同步 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.3） |
| A3-04 | A3 | `knowledge search well --scope save`；`knowledge cite`；`knowledge context` | 稳定 id `save:entity:E-002`；authority/citation/visibility | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.3） |
| A3-05 | A3 | `secret add "..."`；`guard "<文本>"` | 干净文本退出 0；含未揭示秘密词退出 1 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.3） |
| A3-06 | A3 | 态度/影响力/群体检定/雇佣/ Downtime/宝藏表 | 无对应 CLI 能力，只能整段口头裁定 | 未验 / 缺失 | 无 | MISSING（#406 §2.3；#421 仅设计） |
| A4-01 | A4 | `combat-sim quick --foe guard --state t1 --distance 30 --seed 11`；`init --seed 12`；`status` | 2 名战斗者；先攻与当前回合；位置/HP/AC/资源 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.4） |
| A4-02 | A4 | `move yier far` | 逐格 5 ft；离开触及触发借机攻击并命中 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.4） |
| A4-03 | A4 | `attack yier guard longsword`；同一回合再次 `attack` | 命中与伤害；第二次退出 1 `no Attack action attacks left` | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.4） |
| A4-04 | A4 | `grapple yier guard` | 2014 Athletics 对抗 `22 vs 3 PASS`；守卫被擒抱 | Windows 10；`5e-srd` | `A406` | PASS（contest；#406 §2.4） |
| A4-05 | A4 | `shove yier guard` | 2014 contest：成功则 prone 或推开 5 ft | Windows 10；`5e-srd` | `A406` | NOT_RUN（#406 被攻击预算挡住；单元测试覆盖） |
| A4-06 | A4 | 2024 `grapple` 种子 PASS/FAIL 两向 | 目标豁免 PASS → 目标自由；FAIL → 目标被擒抱；动作消耗一次 | 引擎测试（2014/2024 数据）；无合并后 CLI 制品 | `T410` | PASS（#410 已验收；`tests/combat_actions.rs:489-553`；CLI 运行未复跑） |
| A4-07 | A4 | 2024 `shove` 种子 PASS/FAIL 两向 | 目标豁免 PASS → 站立；FAIL → prone 或推开 | 引擎测试（2014/2024 数据）；无合并后 CLI 制品 | `T410` | PASS（#410 已验收；`tests/combat_actions.rs:622-769`；CLI 运行未复跑） |
| A4-08 | A4 | `condition add`；`damage`；`char death-save roll`；`char rest long` | 致死输出 `Outcome: party wins`；死亡豁免计数一致；长休清 HP 与倒地 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.4） |
| A5-01 | A5 | `cast lila magic-missile guard` | 扣 `spell-slot-1`；逐枚 `1d4+1` 并合计 | Windows 10；`5.5e-srd` | `A406` | PASS（#406 §1/§2.1/§2.4、§5#7/#9/#14；Lila=2024 Wizard） |
| A5-02 | A5 | `cast lila magic-missile guard mimic guard` | 守卫 7 点、拟形怪 3 点；槽位 2→1 | Windows 10；`5.5e-srd` | `A406` | PASS（#406 §2.4、§5#14；Lila=2024 Wizard） |
| A5-03 | A5 | `reaction <ID> take`；再次 `take` | 扣槽、AC+5、命中改 MISS；重复确认退出 1 | Windows 10 / Linux Debian 13；`5.5e-srd` | `A406` + `L437` | PASS（take: #406 §2.4、#437 §3.4；重复拒绝: #433） |
| A5-04 | A5 | `ready lila --on attacked --trigger ... --ability fire-bolt`；`reaction take` | 敌方攻击时出现待决；take 执行火矢并消耗反应 | Windows 10；`5.5e-srd` | `A406` | PASS（#406 §5#16；Lila=2024 Wizard） |
| A5-05 | A5 | `attack` 产生待决 → 退出进程 → `status` → `reaction take/pass` | 同 ID/回合/骰值恢复；take/pass 只结算一次；重复确认被拒 | Linux Debian 13；`5.5e-srd` | `L433` + `L437` | PASS（take/重启: #437 §3.5；pass/重复拒绝: #433） |
| A5-06 | A5 | `cast <未建模/反制/解除法术>` | 无结构化元数据；反制/解除/未建模效果需 DM 按 M3 裁定 | 两版 SRD | `PACK` | M3（0/319、0/339；#335 **待决策**） |
| A5-07 | A5 | `time casting start/status/enter/finish/interrupt`；`combat-sim long-cast continue/finish` | 探索→战斗交接、战斗中重启恢复、60/60 完成；Mending 零耗槽；合成 `synthetic-slow-mend` 扣 1 槽且重复结算不再扣 | Linux Debian 13；`5.5e-srd` | `L439` | PASS（#439；仅 Linux 2024 SRD；Mending 零耗槽，合成扣费另标） |
| A6-01 | A6 | `xp add 300 --category combat --reason ...` | 越过 2 级阈值；`xp show` 显示 300 XP、下一阈值 900 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.5） |
| A6-02 | A6 | `level-up Yier` | `HP 12 → 20 (+8)`；熟练与资源更新；提示 Action Surge | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.5） |
| A6-03 | A6 | 升级后 `combat-sim quick` 新建遭遇 | `Party state loaded: Yier HP 12/20`，新遭遇从角色卡读 maxHP | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.5；同遭遇不自动刷新为已知边界） |
| A6-04 | A6 | `level-up`；`advancement submit` / `recover` | ASI/Feat 选择器缺失；Windows submit 退出 1；手改 + `integrity accept` | Windows 10 / Linux；两版 | `A406` + `T334` | M3.5（#406 §2.5；#334 平台证据） |
| A7-01 | A7 | `checkpoint "<文本>"`；`checkpoint list/show` | 追加存档点；列表与详情可读 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.5） |
| A7-02 | A7 | `checkpoint snapshot --reason ...`；`snapshot diff <id> current` | 9 文件快照；结构化差异 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.5） |
| A7-03 | A7 | `checkpoint restore <id> --yes` | 先整档备份再替换 9 文件；恢复后 `check` OK | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.5） |
| A7-04 | A7 | 新进程 `start --no-pdf2md`；`check` | 摘要回显队伍/时间/记忆/检查点；`integrity: OK` | Windows 10 / Linux Debian 13；`5e-srd` | `R414` + `A406` + `L427` | PASS（#406、#414、#427；macOS `NOT_RUN`） |
| A8-01 | A8 | 三场独立进程 `memory add/list` | M-001/M-002 跨进程恢复；`manual` 不进玩家视图 | Linux Debian 13；`5e-srd` | `L427` | PASS（#427 §3.1） |
| A8-02 | A8 | `time event add/list/done` | EV-001 到期→done；EV-002 仅 `--all` 出现 | Linux Debian 13；`5e-srd` | `L427` | PASS（#427 §3.2） |
| A8-03 | A8 | `original add/status`；`level-up --milestone` | 超预算/稀有度被拒；进度轨由 DM 手写 | Linux Debian 13；`5e-srd` | `L427` | M3.5（#427 §3.3） |
| A8-04 | A8 | 三场 `start` / `char` / `snapshot diff` | fighter 3→5；HP 28→44；熟练/资源跨场一致 | Linux Debian 13；`5e-srd` | `L427` | PASS（#427 §3.4） |
| A9-01 | A9 | `combat-sim content check --campaign ...`（2014） | 319 法术；0 error/315 warning；告警为 spell 元数据 | Windows 10；2014 SRD | `A406` + `R414` | PASS（#406 §2.6；#414 同结果） |
| A9-02 | A9 | `combat-sim content check --campaign ...`（2024） | 339 法术；0 error/347 warning | Windows 10 / Linux Debian 13；2024 SRD | `A406` + `L437` | PASS（#406 §2.6 给出 339 法术/0 error；#437 §3.5 只佐证 347 告警计数） |
| A9-03 | A9 | `knowledge search/cite` 两版来源 | 稳定 id、authority、citation、visibility 均返回 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.3） |
| A9-04 | A9 | `library packs`；`new --ruleset 5e-full` → `start` | 六本 FULL 未解锁；缺书失败关闭 | 未验 | 无 | NOT_RUN（无合法资产；失败关闭 PASS） |
| A9-05 | A9 | `content check` 按 campaign 的 `ruleset` 只读对应 edition 层 | 无跨版混用；不做对抗测试 | 未验 | 无 | NOT_RUN（#406 §2.7） |
| A10-01 | A10 | `settings automation set/show --encounter` | 遭遇→场景→存档默认；每项来源标注正确 | Linux Debian 13；`5e-srd` | `L428` | MERGED（#428；主分支 CI 全绿） |
| A10-02 | A10 | 三层 `player_choice auto` / `reaction auto` | 三次均退出 1；`save-meta` diff 空；不写会话日志 | Linux Debian 13；`5e-srd` | `L428` | MERGED（#428；主分支 CI 全绿） |
| A10-03 | A10 | `settings automation reset` 逐层；切换场景/遭遇；新进程 `show` | 逐层回退；切换不串用；重启后一致 | Linux Debian 13；`5e-srd` | `L428` | MERGED（#428；主分支 CI 全绿） |
| A11-01 | A11 | `secret add`；`guard` | 干净文本退出 0；含未揭示秘密词退出 1 | Windows 10；`5e-srd` | `A406` | PASS（#406 §2.3） |
| A11-02 | A11 | `memory list` 默认 vs `--all`；`time show` vs `--all`；`start` | `manual`/`dm_only` 不进玩家视图；`start` 警告点名待所有者裁定 | Windows 10 / Linux Debian 13；`5e-srd` | `A406` + `L427` | PASS（过滤；#427 观察待裁定） |

按状态汇总：`PASS` 42、`MERGED` 3（不计分；待最终候选复跑）、`M3` 1、`M3.5` 2、`NOT_RUN` 3、`MISSING` 2，共 53。该汇总只用于核对证据来源；`MERGED` 在最终候选复跑前按 0 计，`NOT_RUN` / `MISSING` 也按 0 计，不折算为通过。

制品简称：
- `A406`：Windows 10，`install-local` release 构建，审计 head `363c4c58`（合并 main `c7e44a76`）；含 `2026-12-01-01` 5e-srd（Yier）与 `2026-12-01-02` 5.5e-srd（Lila）存档；不是发布包。
- `R414`：Windows 10，v1.7.1 GitHub Release zip（sha256 `fb98733a…`）；不含 #410 修复。
- `L427`：Linux Debian 13，`build-artifacts` run 46615130539 @ `29dd8485`，1.8.0。
- `L428`：Linux Debian 13，`build-artifacts` run 46637777368 @ `3ef29b67`，1.8.0；报告 PR #431 head `4fb2b8e2`；合并 main `458431a8`；登记 `MERGED`。
- `L433`：Linux Debian 13，`build-artifacts` run 46670892719 @ `25b100f8`，1.8.0；报告 PR #434 head `e8168210`；合并 main `36497f32`。
- `L437`：Linux x86_64，`release.yml` `workflow_dispatch` **dry 演练归档** run 46796749838，`talkdnd-letsplay-dry-linux-x86_64.tar.gz` SHA-256 `4872eec4…`，1.8.0；报告 PR #438 合并 `741af8ee`；不是已发布资产。
- `L439`：Linux x86_64，`build-artifacts` run 46800041687 @ `458431a8`，1.8.0；报告 PR #440 合并 `98693d29`；长施法实测只覆盖 `5.5e-srd` 的 Mending（零耗槽）与合成 `synthetic-slow-mend`（扣费案例，不是已发布法术）。
- `T410`：源码 + 单元测试，修复合并 `c821674b`；没有合并后 CLI 制品复跑。
- `T334`：三平台 CI 证据（Linux `admitted=true`；Windows/macOS refusal path）。
- `PACK`：主分支随包 SRD pack（两版 `spell` 元数据 0/319、0/339）。

### 3.2 轴与权重

| 轴 | 内容 | EU 数 | 权重 | 权重理由 |
| --- | --- | ---: | ---: | --- |
| A1 开局/安装/建卡/四规则集 | 干净目录、两版建卡、FULL 失败关闭、旧值迁移 | 5 | 10 | 进不去游戏，后面全部为零；但重复游玩频率低于战斗 |
| A2 探索/场景/世界时间 | 场景、时间推进、检定、oracle、冒险读取 | 5 | 8 | 每场都会用，但机械结算密度低于战斗 |
| A3 社交/交涉/线索 | 社交检定、实体/关系、揭示、剧透守卫、知识检索 | 6 | 10 | 典型跑团的主要非战斗内容 |
| A4 战斗回合核心 | 先攻、攻击、伤害、移动/借机、条件、死亡豁免、休息 | 8 | 16 | 最高频、最容易写错状态的机械结算 |
| A5 施法/反应/长施法 | 扣槽、升环、多目标、护盾、准备动作、长施法 | 7 | 16 | 与 A4 同权重：法术是 D&D 的核心体验，也是当前缺口最集中的轴 |
| A6 成长/派生值 | XP、升级、ASI/Feat、派生 HP/AC/熟练 | 4 | 8 | 每几次会话一次，但影响后续所有战斗数值 |
| A7 跨场续档/完整性 | digest、checkpoint、snapshot diff、restore、check、迁移 | 4 | 9 | 失败会直接丢战役；权重高于单次成长 |
| A8 长战役连贯 | 多会话记忆、世界事件、章节预算、等级 3+ | 4 | 6 | 长战役价值高，但可用合成短战役部分替代验证 |
| A9 内容检索/两版隔离/FULL | 两版 pack 计数、检索稳定 id、FULL 解锁与失败 | 5 | 7 | 决定内容广度与规则集承诺 |
| A10 自动化与决定权 | 自动化开关、覆盖优先级、玩家选择/反应拒 auto | 3 | 6 | 影响桌风与玩家自主，但不是每回合都触发 |
| A11 保密与知识过滤 | 秘密词、`dm-secrets` 不出、玩家视图过滤 | 2 | 4 | 低频但一旦泄露不可逆 |
| **合计** | | **53** | **100** | |

### 3.3 单 EU 判定与人工裁定计分

**单 EU 通过条件（机械部分）**：① 程序结果与期望一致；② 结算后的状态正确（HP/槽位/资源/条件/位置/时间）；③ 日志含可核对的原骰值与来源；④ 同一 `--seed` 重跑输出一致；⑤ 没有未经 `integrity accept` 留痕的程序外状态改动。

| 判定 | 计分 | 规则 |
| --- | ---: | --- |
| PASS | 1 | 上述五条全部满足，且证据在声明 head 上 |
| M3 标注为 manual 的机械效果 | 0.5 | `content check` 明确标 `manual` 的法术/特性效果；每轴最多 `floor(0.2 × 轴 EU 数)` 个，超出部分按 0 |
| M3.5 受审计手改回退 | 0.5 | 政策允许的手改 + 日志 + `integrity accept --reason`；无留痕回落 M4 |
| FAIL / BLOCKED / 缺失 / NOT_RUN / M4 | 0 | 包括程序写错结果、绕过动作经济、口头改 HP/槽位、未留痕手改 |

- **`MERGED` 不自动计分**：它只是任务/证据状态。A10 的 3 个 EU 在最终候选 head/制品上复跑前按 0 计；若所有者希望把“已合并 + 主分支 CI 全绿”直接计 1，应作为**单独待批准提案**，默认不采用（见 §5.1）。
- **M1 叙述类**（场景描写、对白、氛围）与 **M2 裁定类**（选 DC、NPC 态度、非机械社交后果）不计缺口；但它们不能替代程序该掷的骰或该记的账。
- **M3 上限按轴计算**：例如 A5 有 7 个 EU，最多 1 个 M3；A3 有 6 个，最多 1 个；A1/A2 各 5 个，最多 1 个。A6 的 M3.5 不受此上限约束，但必须留痕。
- **阻断项不能靠人工裁定消解**：程序写错状态（如已修复的 2024 擒抱反转）或需要所有者先定口径的缺口（如未建模法术），不能由 DM 口头绕过。

### 3.4 总分、未验与阈值

- **记分单位（统一口径）**：单 EU 得分 `s_e ∈ {0, 0.5, 1}`，单位是 **EU 分**；轴得分率 `r_i = Σs_e / n_i`，无量纲（0–1）；轴权重 `w_i` 是 **100 分制权重分**，`Σw_i = 100`；轴贡献 `c_i = w_i × r_i`，单位是 **100 分制加权分**；总分 `S = Σc_i`，单位同为 **100 分制加权分**。
- **总分公式**：`S = Σ(w_i × r_i)`。**不再除以 100**；`S` 的 100 分制加权分与百分比同值，例如 `S = 83.1381` 加权分即 `83.1381%`。
- **计分证据边界**：只有最终候选 head/制品上的场景证据可计分；旧 head、旧版本、其它平台以及 `MERGED` 合并证据只作历史/待复验来源，不自动计 1。
- **未测率**单独报告：`U = (NOT_RUN + MISSING) / 53`，只用来说明未测比例，不参与 `S` 的分子，也不从分母扣除。
- **通过线提案**：`S ≥ 90.00`（100 分制加权分，即 90.00%）且所有发布阻断门（§3.6）关闭，且证据全部在最终 head/最终制品上。`S` 用未四舍五入值比较，展示时保留两位小数。
- **禁止**用规则条目完成数、测试数量、Issue 关闭数或 CI 绿灯替代上述计算。

### 3.5 合成算例（全部为虚构计数）

> 以下两例只演示公式与阻断关系，**不是**当前产品的实测统计，也不构成任何发布结论。两例单位一致：`Σs_e` 为 EU 分，`r_i` 无量纲，`c_i` 与 `S` 为 100 分制加权分。

**例 A：`S = 17459/210 = 83.138095…`（100 分制，展示为 83.14），且阻断未清**

| 轴 | EU 数 `n_i` | `Σs_e`（EU 分） | `r_i = Σs_e / n_i` | `c_i = w_i × r_i`（加权分，精确值） |
| --- | ---: | ---: | ---: | ---: |
| A1 | 5 | 4.5（9/2） | 9/10 | 9 |
| A2 | 5 | 4.5（9/2） | 9/10 | 36/5 = 7.2 |
| A3 | 6 | 5.5（11/2） | 11/12 | 55/6 = 9.166666… |
| A4 | 8 | 7.0 | 7/8 | 14 |
| A5 | 7 | 5.5（11/2） | 11/14 | 88/7 = 12.571428… |
| A6 | 4 | 2.5（5/2） | 5/8 | 5 |
| A7 | 4 | 4.0 | 1 | 9 |
| A8 | 4 | 2.0 | 1/2 | 3 |
| A9 | 5 | 3.0 | 3/5 | 21/5 = 4.2 |
| A10 | 3 | 3.0 | 1 | 6 |
| A11 | 2 | 2.0 | 1 | 4 |
| **合计** | **53** | | | **17459/210 = 83.138095…** |

- 例 A 构成：4 个 M3（各 0.5）、1 个 M3.5（0.5）、1 个 BLOCKED、1 个 FAIL、1 个缺失、4 个 NOT_RUN。
- 未测/缺失率：`U = (4 NOT_RUN + 1 MISSING) / 53 = 5/53 = 9.433962…%`。
- 结论：`83.138095… < 90.00`，且阻断未清，**不发布**。

**例 B：`S = 3376/35 = 96.457142…`（100 分制，展示为 96.46），但阻断仍未清**

| 轴 | EU 数 `n_i` | `Σs_e`（EU 分） | `r_i = Σs_e / n_i` | `c_i = w_i × r_i`（加权分，精确值） |
| --- | ---: | ---: | ---: | ---: |
| A1 | 5 | 5.0 | 1 | 10 |
| A2 | 5 | 5.0 | 1 | 8 |
| A3 | 6 | 6.0 | 1 | 10 |
| A4 | 8 | 8.0 | 1 | 16 |
| A5 | 7 | 6.5（13/2） | 13/14 | 104/7 = 14.857142… |
| A6 | 4 | 3.5（7/2） | 7/8 | 7 |
| A7 | 4 | 4.0 | 1 | 9 |
| A8 | 4 | 4.0 | 1 | 6 |
| A9 | 5 | 4.0 | 4/5 | 28/5 = 5.6 |
| A10 | 3 | 3.0 | 1 | 6 |
| A11 | 2 | 2.0 | 1 | 4 |
| **合计** | **53** | | | **3376/35 = 96.457142…** |

- 例 B 构成：1 个 M3（0.5）、1 个 M3.5（0.5）、1 个 NOT_RUN，其余 PASS。
- 结论：`96.457142… ≥ 90.00`，但若 §3.6 的任一阻断门仍开放（例如结构化法术元数据口径未定、FULL/macOS 零证据、最终发布制品未复验），**仍不发布**。
- 两例合起来证明：**总分不能抵消阻断，阻断也不能替代总分**。

### 3.6 发布阻断门（独立于总分）

| ID | 阻断条件 | 为什么独立阻断 | 交付时状态 |
| --- | --- | --- | --- |
| **X1 已复现的错误结算** | 任一已复现的规则结算错误在发布 head 未关闭 | 错结果会写进状态与日志，DM 只能当场推翻；不是“少功能” | **已关闭**：#410/PR #413 已合并，`actions.rs` 对 save 取反，双向用例存在；最终 head 仍需复跑 |
| **X2 承诺的规则集/平台零证据** | 章程承诺的四规则集或三平台中，任一项没有可用证据 | 发布承诺不能靠“未测但大概可以” | **开放**：两版 FULL 无合法资产；macOS 无实测；需补证据或由所有者缩窄承诺 |
| **X3 结构化法术元数据口径** | 随包 SRD 法术 0/319、0/339 带 `spell` 元数据，且所有者未决定未建模法术是否可接受为 M3 | 影响 A5 的自动结算默认；不能用权重稀释 | **开放/待决策**：#335 为 `NEEDS_HUMAN_DECISION`（Draft PR #419），#373 未执行；口径待所有者决定 |
| **X4 续档/完整性回归** | 任一 `integrity` 非 OK、跨进程恢复丢状态或恢复后无法继续 | 直接丢战役，且可能静默污染后续状态 | **未发现回归**：#406/#414/#427/#428/#433 均 OK；最终 head 仍需复跑 |
| **X5 发布制品未含已验收修复** | 最终发布包不是从最终 head 构建，或未复验 | v1.7.1 不含 #410；#437 是 dry 演练归档，不是发布资产；源码通过不等于玩家拿到的包通过 | **开放**：需要最终发布号与新制品验收 |
| **X6 证据不在最终 head** | PASS 证据来自旧 head、旧版本或其它平台，未在最终候选上复跑 | 旧证据不能证明当前 head | **开放**：现有证据横跨 v1.7.1、Windows/Linux 1.8.0 与 #437 dry 归档；需在最终候选上重跑 |

### 3.7 达到约 90% 的最小补齐顺序（提案）

排序原则：先清阻断与高权重轴，再做覆盖面扩展；每一步都给出可复验入口，不把“写文档”当成功能完成。

| 序 | 最小动作 | 关闭/提升 | 理由与入口 |
| --- | --- | --- | --- |
| R1 | `#335` 待决策（PR #419）→ `#373` 元数据管线；所有者决定未建模法术的 M3 边界 | X3/B3 的数据一半 | 两版 pack 的等级/成分/范围/持续/主伤害骰；复杂效果标 `manual` |
| R2 | 法术效果结算批次 1（伤害/治疗 + 扣槽 + 日志） | A5 高权重 EU | 火球/治疗真言等 3 个常见法术；目标、豁免/命中、伤害、槽位、日志全对 |
| R3 | 社交/探索最小层（态度 + DC 修正；旅行/时间/口粮/随机事件） | A2、A3 | 一次谈判 + 一次旅行；复用 entity/relation/knowledge |
| R4 | 成长选择（ASI/Feat）与受保护提交口径决定 | A6 | 合成 8 级角色预览/选择/一次提交；或明确接受 M3.5 手改回退 |
| R5 | FULL 合法资产验证 + macOS 证据（或所有者缩窄承诺） | X2、A9 | 四规则集加载/失败关闭；三平台发布包 |
| R6 | 反制/解除（长施法已由 #439 覆盖） | A5 剩余缺口 | 两版各一次 Counterspell；#439 已覆盖 Linux 2024 长施法 |
| R7 | 最终 head 构建发布包，重跑 53 EU 与全部阻断门 | X5、X6 | 发布包哈希/清单/二进制版本；矩阵证据绑定最终 head |

> 这只是**顺序提案**，不是已批准范围；每一步是否开工、发布号与首批缺口范围由所有者决定。

## 4. AC-3：交付与验证

### 4.1 变更路径

本任务只新增：

```text
docs/decisions/2026-12-02-cli-final-release-acceptance.md
```

没有修改章程、PLAN、现有报告、发布配置、源码、规则数据或存档。

### 4.2 检查命令与实际退出码

| # | 命令 | 退出码 | 结果摘要 |
| --- | --- | ---: | --- |
| 1 | `git diff --name-only 98693d29...HEAD` | 0 | 只有本报告一个新增文件（提交后核对） |
| 2 | `uv run --no-project python scripts/validate_kit.py --project-ready` | 0 | `Kit validation passed`（131 个必需文件、2 个任务包样例；含相对链接检查） |
| 3 | `uv run --no-project python -m unittest discover -s tests` | 0 | `Ran 1488 tests ... OK (skipped=39)`（最终 head 复跑） |
| 4 | `cargo run --package talkdnd-dev -- check-leaks` | 0 | 无输出即通过；已跟踪文件无书籍/书页/超长正文 |
| 5 | `cargo run --package talkdnd-dev -- check-letsplay` | 0 | 无输出即通过；`LetsPlay/` 文本不引用包外路径 |
| 6 | `git diff --check` | 0 | 无空白错误 |
| 7 | 相对链接核对（`validate_kit` 的链接检查） | 0 | 本报告所有相对链接可解析（随第 2 条一并执行） |

### 4.3 链接与状态一致性

- 相对链接只指向本分支已存在的文件：`../PLAN.md`、`../PROJECT-CHARTER.md`、`2026-12-01-cli-final-playability-audit.md`、`2026-12-01-cli-release-package-continuity.md`、`2026-12-01-cli-long-campaign-continuity.md`、`2026-12-01-cli-social-negotiation-first-slice.md`。
- 未合并/待决策报告（`#335`）只用 PR/Issue 链接与文件名代码块引用，不写相对链接，避免主分支断链。
- 状态口径以交付时的 GitHub 为准：`#406/#410/#414/#427/#430/#421/#334/#433/#437/#439` 已 CLOSED/verified；`#428` 已合并且登记 `MERGED`（主分支 CI 全绿）；`#335` 为 OPEN / `NEEDS_HUMAN_DECISION`（待决策）。本报告不把在审或待决策写成已验收。

### 4.4 证据矩阵

按 `kit/orchestration.md` 4.1，九字段证据矩阵随 PR 评论发布，`commit_sha` 绑定**PR 当前 head**，与同 head CI 一致；本文不内嵌矩阵，避免文档自身哈希造成 `commit_sha` 与 head 不可能同时相等。结果概览：

| AC | 结论 | 关键证据 |
| --- | --- | --- |
| AC-1 | 见 PR 评论矩阵 | 12 个场景族、E1–E12 证据入口、逐族平台/规则集与归类 |
| AC-2 | 见 PR 评论矩阵 | 53 EU/11 轴/权重、M1–M4 计分、两组合成算例、X1–X6 阻断门、R1–R7 顺序 |
| AC-3 | 见 PR 评论矩阵 | 单文件变更、链接检查、项目检查命令与退出码、同 head CI |

## 5. 风险、回退与待批准事项

### 5.1 待所有者批准（全部是提案）

1. 53 EU 的分母与 11 轴权重是否采用。
2. 通过线是否定为 `S ≥ 90.00`，以及是否要求未测率上限。
3. M3 每轴 `floor(20%)` 上限、M3.5 无上限但必须留痕的口径。
4. X1–X6 阻断门是否作为发布门，尤其是 FULL/macOS 零证据是否阻断，还是缩窄平台/规则集承诺。
5. R1–R7 的最小补齐顺序与 CLI 最终版发布号。
6. 是否允许“`MERGED` + 主分支 CI 全绿”直接计 1（默认不采用；只有最终候选复跑证据才计分）。

### 5.2 风险

- **证据滞后**：现有 PASS 来自不同 head/版本/平台；若不按 §3.6 X6 在最终候选上复跑，评分会高估。
- **状态变动**：`#428` 已合并但登记仍为 `MERGED`（未 `VERIFIED`）；`#433` 已验收；`#335` 待决策。本报告按各自状态分列，不把 `MERGED` 或待决策写成 `VERIFIED`。
- **发布包与源码差异**：v1.7.1 不含 #410；最终发布前必须重新构建并复验，不能直接沿用旧包。
- **文档自引用**：矩阵放在 PR 评论而非文档内，避免 `commit_sha` 自指；文档内只保留结果概览。

### 5.3 回退

本任务只新增一个文档文件；回退为撤销该文件/PR，不涉及代码、数据、存档或发布配置变更。
