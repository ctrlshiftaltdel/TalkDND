# CLI 最终版 · Windows 干净发布包开局与跨会话续档验证（2026-12-01）

> 任务：[#414](https://github.com/ctrlshiftaltdel/TalkDND/issues/414)（CLI 最终版 · Windows 干净发布包开局与跨会话续档验证）
> 本报告是**单份证据材料**：只验证已发布的 v1.7.1 Windows 发布包，不修改程序、不发布新版本、不声称任何平台/规则集之外的结论。任务状态只在 Issue 载体。
> 设计目标权威：[`docs/PLAN.md`](../PLAN.md)；发布基线见 GitHub Release `v1.7.1`。对应 #183 与 `docs/PLAN.md` 的战役连续性目标。

## 0. 结论摘要

- **发布资产可用**：`v1.7.1` 的 Windows x86_64 zip 下载成功；GitHub 资产摘要、随包 `.sha256`、本机 `sha256sum` 三方一致（`fb98733a…a542c`）。干净目录解包后只有一个顶层 `TalkDND/`，包内清单 `120/120` 全部通过校验，`bin/combat-sim.exe` 与 `bin/talkdnd.exe` 均为 `1.7.1` 且可运行。
- **跨会话续档成立**：用内置 SRD（`5e-srd`）新建合成存档，完成建卡与同伴，写入日志、检查点、世界时间、玩家线索与长期记忆；所有进程退出后，第二场以独立进程 `talkdnd start` 从同一存档接手，时间、队伍 HP/AC、玩家已知线索、长期记忆与完整性结果全部一致，并实际推进了新行动（时间 +4h、一次感知检定、新检查点）。
- **摘要区块完整（本轮更正）**：完整保存的 `start` 输出包含「最近揭示」「关键记忆」「世界时间」「存档校验」区块，与 v1.7.1 标签源码预期一致；初稿声称「摘要不含世界时间/关键记忆」是把输出接到 `head -60` 造成的截断误判，已撤回（见 §3.2、§4.2 更正记录）。
- **失败路径失败关闭**：无存档 `start`、非法规则集 `new`、无存档 `log` 均以退出码 1 拒绝；包目录前后指纹 `167/167` 完全一致，没有意外写入。
- **发布包文档滞后（缺陷，非阻断）**：包内 `README.md` 仍写「当前发布：v1.6.0」，并引用包内不存在的 `CHANGELOG.md`。这是 v1.7.1 发布包的文档缺陷，不影响程序行为。
- **范围边界**：本报告只证明 **Windows x86_64 + 5e SRD（2014 SRD 数据）+ 探索/续档**。Linux/macOS、`5.5e-srd`/`5e-full`/`5.5e-full`、PDF/pdf2md、战斗遭遇、#410 的擒抱/推撞修复、DM 叙事质量均**未测**；**不据此宣称达成 90%**。

## 1. 基线与取证环境

| 项 | 值 |
| --- | --- |
| 发布标签 | `v1.7.1`（GitHub Release 发布于 `2026-11-26T04:44:41Z`） |
| 发布资产 | `talkdnd-letsplay-v1.7.1-windows-x86_64.zip`，8,303,889 字节 |
| 资产摘要（GitHub API） | `sha256:fb98733a0ebe3394d7b7f758d6f6d528cad8208863f16af9f107bf5dadea542c` |
| 随包校验文件 | `talkdnd-letsplay-v1.7.1-windows-x86_64.zip.sha256`（109 字节），内容为同一哈希 |
| 任务分支 | `task/414-cli-release-package-continuity` |
| Worktree | `.worktrees/task-414-cli-release-package-continuity` |
| 基线 | `origin/main` @ `9e2cb10267ac0455391b53516dc9c07c4f41d8d8` |
| 运行平台 | Windows 10.0.26100 x64；Git Bash；ZCode Desktop 独立会话 |
| 执行者 | ZCode Desktop（model `opencode-go-chat/deepseek-v4.1-flash`），人工交接单会话 |
| 规则集 | `5e-srd`（2014 SRD 数据；只用 SRD 层） |
| 合成环境 | `%TEMP%\talkdnd-414\`：`download/`（发布包）、`extracted/TalkDND/`（解包即游玩目录）、`scratch/`（存档备份） |
| 数据边界 | 只用内置 SRD 与合成存档；未复制任何规则书正文、冒险书正文、真实存档或 DM 秘密到本报告 |

**为什么不使用本地构建**：本任务验收的是**已发布制品**。`install-local`、源码归档与 CI 制品都不能替代发布包；本次全部游玩命令都在解包目录内运行，没有重新编译或替换二进制。

## 2. AC-1：发布资产锁定与解包核对

### 2.1 下载与三方哈希

```text
gh release download v1.7.1 --dir %TEMP%\talkdnd-414\download \
  --pattern "talkdnd-letsplay-v1.7.1-windows-x86_64.zip" \
  --pattern "talkdnd-letsplay-v1.7.1-windows-x86_64.zip.sha256"
# exit=0

cat talkdnd-letsplay-v1.7.1-windows-x86_64.zip.sha256
# fb98733a0ebe3394d7b7f758d6f6d528cad8208863f16af9f107bf5dadea542c  talkdnd-letsplay-v1.7.1-windows-x86_64.zip

sha256sum talkdnd-letsplay-v1.7.1-windows-x86_64.zip
# fb98733a0ebe3394d7b7f758d6f6d528cad8208863f16af9f107bf5dadea542c *talkdnd-letsplay-v1.7.1-windows-x86_64.zip

gh release view v1.7.1 --json assets --jq '.assets[]|select(.name=="…windows-x86_64.zip")|.digest'
# sha256:fb98733a0ebe3394d7b7f758d6f6d528cad8208863f16af9f107bf5dadea542c
```

结论：GitHub 资产摘要 = `.sha256` 文件 = 本机实测，三方一致。

### 2.2 解包布局与包内清单

- 解包：`Expand-Archive` 到全新的空目录（与下载目录分开），退出码 `0`。
- 顶层只有一个 `TalkDND/`；共 **121 个文件** = 清单 120 条 + 清单文件自身。
- `.talkdnd-files.txt`（sha256 + 相对路径）逐条校验：

```text
cd %TEMP%\talkdnd-414\extracted\TalkDND
sha256sum -c .talkdnd-files.txt | tail -1
# exit=0（120 条全部 OK，无 FAILED）
```

- 清单覆盖核对：磁盘文件去掉 `.talkdnd-files.txt` 自身后与清单条目**集合完全相同**（无多余、无缺失）。
- 自包含布局：根部有 `.talkdnd-root` 标记，包含 `AGENTS.md`、`README.md`、`bin/`、`docs/`、`example/`、`Rules/`（2014/2024 README、`combat/` 数据、`defaults/`）、`Adventures/README.md`、`tools/pdf2md/`；没有任何指向包外的启动脚本。

### 2.3 两份二进制

| 文件 | 字节 | SHA-256 | `--version` | 退出码 |
| --- | --- | --- | --- | --- |
| `bin/combat-sim.exe` | 6,313,472 | `469b7a1f31e6f691fb9856a8acfd2f566cc06d246e46b749242fd27f0d3eee85` | `combat-sim 1.7.1` | 0 |
| `bin/talkdnd.exe` | 9,438,720 | `098d38852a2d9b37f6c04742e2310ac35d1727e3a80e3c7fc25125b2e2a91459` | `talkdnd 1.7.1` | 0 |

补充：`combat-sim --campaign Saves/2026-12-01-01/combat/campaign.yaml content check` → `content check: 0 error(s), 315 warning(s)`，退出码 0。315 条告警全部是 v1.7.1 已知的「法术有 `spell` 标签但无结构化元数据」legacy 告警。

## 3. AC-2：两场独立会话与续档

### 3.1 第一场：开局、建卡、留痕

所有命令均在 `%TEMP%\talkdnd-414\extracted\TalkDND` 内执行；每条命令是独立进程，结束后无残留 `talkdnd` / `combat-sim` 进程（`Get-Process` 输出为空）。

| 步骤 | 命令（摘要） | 实测结果 | 退出码 |
| --- | --- | --- | --- |
| 新建存档 | `talkdnd new --ruleset 5e-srd --scope 0 --date 2026-12-01` | 创建 `Saves/2026-12-01-01`；scope 0 锁定；复制三份 ruling 默认 | 0 |
| 冒险标签 | `chargen set adventure "Synthetic SRD Probe"` | 记录合成冒险标签（无真实书） | 0 |
| 物种/职业/等级 | `set species hill-dwarf`、`set class fighter`、`set level 1` | 战士 1 级要求战斗风格（提示后补齐） | 0 |
| 战斗风格/背景 | `set fighting-style defense`、`set background acolyte` | 防御风格生效 | 0 |
| 属性 | `chargen array` → `chargen assign str=15 dex=14 con=13 int=8 wis=12 cha=10` | 标准数组；矮人固定加值 → `str15 dex14 con15 int8 wis13 cha10` | 0 |
| 技能/语言/工具 | `set skills perception,survival`、`set languages "Elvish, Giant"`、`set tools none` | 记录完成 | 0 |
| 装备/法术/名字 | `set class-equipment a,a,a,a`、`set equipment "longsword; shield"`、`set spells none`、`set name "Borin Stoneward"` | 链甲、长剑、盾、轻弩、地下包 | 0 |
| 性格/阵营 | `set traits/ideals/bonds/flaws/alignment` | 记录完成 | 0 |
| 校验 | `chargen validate` | `0 error(s), 2 warning(s)`（冒险无起始等级数据；`{martial weapon}` 占位提示） | 0 |
| 角色卡 | `chargen sheet --player Victo` | 写 `Characters/borin-stoneward.md` | 0 |
| 确认 | `chargen confirm` | 起始金币 15 gp；`character creation complete` | 0 |
| 同伴 | `companion random --count 1` → `companion sheet 1 --name "Mira Quill" --personality …` | 人类法师 1 级；写 `Characters/mira-quill.md`；`campaign.yaml` 的 `party` 为两人 | 0 |
| 世界时间 | `time enable` → `time set --date "2026-12-01" --phase "傍晚"` | 世界时间启用，日期/时段写入 | 0 |
| 场景 | `scene "灰石村 · 旧磨坊地窖口"` | 场景与 `known` 生效 | 0 |
| 玩家线索 | `reveal add "地窖门框上刻着三枚相互咬合的蛇形印记" --source document` | `揭示 #1` | 0 |
| 长期记忆 | `memory add "Borin 答应磨坊主 Greta 找回失踪的儿子 Tobin，线索指向旧磨坊地窖。"` | `M-001`（player-confirmed） | 0 |
| 日志 | `log "第一场结束：队伍在旧磨坊地窖口，蛇形印记与失踪的 Tobin 待续。"` | 写入会话日志 | 0 |
| 检查点 | `checkpoint snapshot --reason "第一场结束：地窖口，队伍 2 人，蛇形印记已揭示"` | `20261201-081013-2`，9 个文件 | 0 |
| 完整性 | `integrity status --save 2026-12-01-01` | `OK — files match the last tool writes` | 0 |

第一场结束状态（作为第二场的预期）：存档 `2026-12-01-01`；时间 `2026-12-01 傍晚`；队伍 Borin（HP 13/13，AC 19）+ Mira（HP 8，AC 12）；已揭示线索 1 条；长期记忆 1 条；检查点 1 个；完整性 OK。

### 3.2 结束进程与第二场接手

- 第一场全部命令返回后，`Get-Process talkdnd,combat-sim` 无输出（没有常驻进程可“结束”；每个 CLI 调用本身就是一次性进程）。
- 第二场用新的 CLI 进程执行 `talkdnd start --no-pdf2md --save 2026-12-01-01`（独立会话，不依赖第一场进程内存）。**本轮把 stdout 完整落盘，未接 `head` 截断**；退出码 `0`。
- 说明：本轮重采发生在第二场新行动之后，因此摘要中的检查点为 `20261201-081040`、已过天数为 `0.167`（第一场结束时为检查点 `20261201-081013-2`、`0`）；这是同一存档的自然推进，不是不一致。

`start` 接档摘要（完整输出节选，脱敏；只省略与续档无关的规则来源/自动化等段落，区块顺序不变）：

```text
# 接档摘要：2026-12-01-01
- 规则集：**5e SRD**（2014；只用 SRD 层…）
- content check：0 error(s), 315 warning(s)
- 最新日志：Sessions/2026-12-01-session-00-setup.md
## 存档结构
- 存档 schema 10：无需迁移
## 最后检查点
- 20261201-081040（2026-12-01 08:10；原因：第二场：入夜后推门进入地窖；…；可用）
## 较上次的变化
- 与最新检查点相比无变化
## 队伍（角色卡数据块，maxHP / AC）
- Borin Stoneward［玩家角色］：maxHP 13，AC 19
- Mira Quill［同伴（DM 操控）］：maxHP 8，AC 12
## 当前状态（combat/party-state.yaml）
- Borin Stoneward: HP 13/13 | resources: hit-dice 1/1, second-wind 1/1 | conditions: -
## 玩家已知
- 当前场景：灰石村 · 旧磨坊地窖口
- 已揭示事实（1 条）：#1 地窖门框上刻着三枚相互咬合的蛇形印记（来源：document）

### 最近揭示（提到专名前先 `talkdnd reveal check`）
- #1 地窖门框上刻着三枚相互咬合的蛇形印记（来源：document）

## 关键记忆（玩家确认的固定事实与偏好；`talkdnd memory list`）
- M-001：Borin 答应磨坊主 Greta 找回失踪的儿子 Tobin，线索指向旧磨坊地窖。

## 世界时间
- 日期：2026-12-01
- 时段：傍晚
- 已过天数：0.167

## 存档校验
- OK：文件与上次程序写入一致，数值变化都有日志

## 剧本偏离度（只看自己）
- 剧本偏离度：scope 0（不偏离：只补必要空白）
- 当前章节：未分章（队伍等级 1）
```

#### 摘要区块显示条件（对照 v1.7.1 标签源码）

| 区块 | 出现条件 | v1.7.1 源码位置 | 本存档实测 |
| --- | --- | --- | --- |
| `### 最近揭示` | `reveal::recent(save, 8)` 非空（最多取最近 8 条） | `tools/talkdnd/src/start.rs:733,744` | 已揭示 1 条 → 出现 |
| `## 关键记忆` | 标题**总是**输出；只列 `source: player-confirmed` 的条目；无条目时输出「还没有…」提示 | `start.rs:749-757`；`memory.rs:180-189` | M-001 为 player-confirmed → 出现条目 |
| `## 世界时间` | `world-time.yaml` 可读且 `enabled: true`；`phase` 非空才输出时段；到期事件只列 `!dm_only && status=pending && due=当前日期` | `worldtime.rs:811-834` | `enabled: true`、日期/时段/已过 0.167 → 出现 |
| `## 存档校验` | `audit::audit` 返回 `Ok`；干净时输出 OK 行，否则输出 warning | `start.rs:769-782` | 干净 → 出现 OK 行 |
| `## 警告` | `warnings` 非空 | `start.rs` 摘要末尾 | 本轮为空 → 不出现 |

结论：**实测输出与 v1.7.1 标签源码预期一致，没有发现摘要缺区块的行为差异**。初稿认为摘要不含世界时间/关键记忆，是把 `start` 接到 `head -60` 造成的截断误判；该说法已撤回。数据来源不变：发布资产 `v1.7.1`（§2），同一解包目录与同一合成存档 `2026-12-01-01`。

第二场逐项核对（均为新进程；本轮重采为第二场行动后的状态）：

| 核对项 | 命令 | 实测结果 | 与保存状态一致？ |
| --- | --- | --- | --- |
| 时间 | `start` 摘要「世界时间」+ `time show` 交叉核对 | 摘要：`2026-12-01`、`傍晚`、已过 `0.167`；`time show` 同值 | 是（`0 + 4h` 的预期值） |
| 队伍状态 | 摘要「队伍」/「当前状态」+ `known` | Borin（fighter 1，HP 13/13，AC 19）、Mira（wizard 1，HP 8，AC 12） | 是 |
| 玩家已知线索 | 摘要「玩家已知」/「最近揭示」+ `known` | `#1 地窖门框上刻着三枚相互咬合的蛇形印记（document）` | 是 |
| 长期记忆 | 摘要「关键记忆」+ `memory list` | `M-001`：答应 Greta 找回 Tobin，线索指向旧磨坊地窖 | 是 |
| 完整性 | 摘要「存档校验」+ `integrity status --save 2026-12-01-01` | 摘要 `OK`；命令 `OK — files match the last tool writes; value changes are all logged` | 是 |
| 检查点 | `checkpoint list` | `20261201-081013-2`、`20261201-081040` 均 `可用` | 是 |

### 3.3 第二场实际推进的新行动

| 动作 | 命令 | 实测结果 | 退出码 |
| --- | --- | --- | --- |
| 推进时间 | `time advance --hours 4` | `已过天数 0 → 0.167（+0.167）` | 0 |
| 技能检定 | `check borin-stoneward perception --dc 12` | `1d20(11)+3=14 vs DC 12 PASS`（日志 + `rolls.log` 双记录） | 0 |
| 叙事记录 | `log "第二场续档：Borin 在夜色中检查地窖门锁，随后推门进入。"` | 写入会话日志 | 0 |
| 新检查点 | `checkpoint snapshot --reason "第二场：入夜后推门进入地窖"` | `20261201-081040`，9 个文件；保留 2 个 | 0 |
| 动作后完整性 | `integrity status --save 2026-12-01-01` | `OK` | 0 |

`rolls.log` 末行：`Borin Stoneward perception (wis) check：1d20(11)+3=14 vs DC 12 PASS`。

## 4. AC-3：失败路径、证据范围与缺陷

### 4.1 失败路径（失败关闭 + 无意外写入）

在整包范围内做前后指纹（`find . -type f -exec sha256sum {} + | sort`）：

| 场景 | 命令 | 实测输出 | 退出码 |
| --- | --- | --- | --- |
| 无存档启动 | `talkdnd start --save 2099-01-01-99 --no-pdf2md` | `error: save 2099-01-01-99 not found; saves: 2026-12-01-01` | 1 |
| 非法规则集 | `talkdnd new --ruleset 7e-srd --scope 0 --date 2099-01-01` | `error: unsupported ruleset \`7e-srd\`; expected one of …` | 1 |
| 无存档写日志 | `talkdnd log --save 2099-01-01-99 "should fail"` | `error: save 2099-01-01-99 not found; saves: …` | 1 |

文件指纹：失败前 `167` 个文件，失败后 `167` 个文件，`diff` 为空 → **无意外写入、无新存档目录**。

附加完整性负向验证（可选证据）：手工向 `Saves/2026-12-01-01/progress.yaml` 追加一行注释后，`integrity status --save 2026-12-01-01` 输出 `warning: integrity: progress.yaml: changed outside the tools`；用 tamper 前的整档副本恢复后再次检查为 `OK`。

> 注意：不带 `--save` 时默认作用于**最新**存档。若临时创建了第二个存档，裸命令会检查错档；本报告所有关键结论都显式带 `--save 2026-12-01-01`。

### 4.2 已验 / 未验 / 缺陷

**已验（本报告有实测证据）**

- v1.7.1 Windows x86_64 发布资产的下载、三方哈希、解包布局、包内清单、两份二进制运行。
- `5e-srd` 合成存档的建卡（战士 1 级 + acolyte）、同伴、时间、场景、线索、记忆、日志、检查点。
- 跨进程续档：`start` 摘要正确回显检查点、队伍 HP/AC、当前状态、玩家已知线索，并且**完整摘要同时包含「最近揭示」「关键记忆」「世界时间」「存档校验」区块**；`time show` / `memory list` 作为交叉核对给出同值。
- 续档后的新行动（时间推进、感知检定、新检查点）与完整性保持 OK。
- 三条失败路径失败关闭且零写入。

**未验（不得从本报告推断）**

- Linux x86_64、macOS arm64 发布包。
- `5.5e-srd`、`5e-full`、`5.5e-full`（FULL 需要玩家自备完整书，本次没有书）。
- PDF → Markdown（`--no-pdf2md`；没有冒险书/规则书 PDF）。
- 战斗遭遇流程（只跑了 `content check`，没有 `fight new/init/attack`）。
- #410 的 2024 擒抱/推撞豁免修复：**不在 v1.7.1 内**，本报告不证明该修复。
- DM 叙事质量、多玩家、长战役章节推进、真实玩家存档/书籍。
- 90% 可玩性目标：本报告**不**给出百分比，也不据此宣称达成 90%。

**缺陷（发布包 v1.7.1）**

1. **包内 README 版本滞后**：`README.md` 第 11 行仍写「当前发布：**v1.6.0**（2026-11-01）…」，并引用包内不存在的 `CHANGELOG.md`。程序二进制是 1.7.1，发布说明在 GitHub Release 上正确；这是打包文档缺口，非功能缺陷。
2. **`{martial weapon}` 占位提示不随命名清除**：`chargen set equipment "longsword; shield"` 后 `validate` 仍提示该占位项；角色卡生成时会跳过占位项，数据未受影响（0 error）。属提示体验问题。
3. **`chargen set` 的引导型错误退出码为 0**：例如未选战斗风格时打印 `error: …` 但仍退出 0 并给出下一步。这是交互式引导设计，但脚本不能只靠退出码判断建卡步骤是否失败。

**更正记录（本轮评审）**

- 初稿缺陷「v1.7.1 的 `start` 摘要不含世界时间与长期记忆段」**撤回**：该结论来自把 `start` 输出接到 `head -60` 的截断捕获。本轮完整落盘重采后，「最近揭示」「关键记忆」「世界时间」「存档校验」均出现，且与 v1.7.1 标签源码的显示条件一致（§3.2 显示条件表）。没有证据显示发布包与标签源码存在行为差异；如后续仍怀疑差异，需以完整输出和标签源码逐条对照重新取证，不得引用截断输出。

## 5. 复现步骤（脱敏）

```bash
# 1. 下载与校验（任一临时目录，示例用 %TEMP%）
gh release download v1.7.1 --dir "$TMP/talkdnd-414/download" \
  --pattern "talkdnd-letsplay-v1.7.1-windows-x86_64.zip" \
  --pattern "talkdnd-letsplay-v1.7.1-windows-x86_64.zip.sha256"
sha256sum "$TMP/talkdnd-414/download/talkdnd-letsplay-v1.7.1-windows-x86_64.zip"
# 期望：fb98733a0ebe3394d7b7f758d6f6d528cad8208863f16af9f107bf5dadea542c

# 2. 解包到全新空目录
powershell -NoProfile -Command "Expand-Archive -LiteralPath '<zip>' -DestinationPath '<empty-dir>'"
cd "<empty-dir>/TalkDND"
sha256sum -c .talkdnd-files.txt        # 120/120 OK
bin/combat-sim.exe --version           # combat-sim 1.7.1
bin/talkdnd.exe --version              # talkdnd 1.7.1

# 3. 第一场
bin/talkdnd.exe new --ruleset 5e-srd --scope 0 --date 2026-12-01
# ……建卡/同伴/时间/场景/reveal/memory/log……
bin/talkdnd.exe checkpoint snapshot --reason "第一场结束"
bin/talkdnd.exe integrity status --save 2026-12-01-01

# 4. 第二场（新进程）；保存完整输出，不要接 head/截断
bin/talkdnd.exe start --no-pdf2md --save 2026-12-01-01 > start-full.txt 2>&1
bin/talkdnd.exe time show --save 2026-12-01-01
bin/talkdnd.exe memory list --save 2026-12-01-01
bin/talkdnd.exe known --save 2026-12-01-01
bin/talkdnd.exe integrity status --save 2026-12-01-01
bin/talkdnd.exe time advance --hours 4 --save 2026-12-01-01
bin/talkdnd.exe check borin-stoneward perception --dc 12 --save 2026-12-01-01

# 5. 失败路径（期望退出码 1，且包目录文件指纹不变）
bin/talkdnd.exe start --save 2099-01-01-99 --no-pdf2md
bin/talkdnd.exe new --ruleset 7e-srd --scope 0 --date 2099-01-01
bin/talkdnd.exe log --save 2099-01-01-99 "should fail"
```

## 6. 证据矩阵与 CI

- 九字段证据矩阵（AC-1–AC-3）发布在 **PR 评论**，`commit_sha` 绑定本报告所在 PR 的**最终 head**；本文件不内嵌会随提交变化的 SHA。
- 当前 head 的 CI 结果以 PR Checks / `gh pr checks` 为准；报告合并前以 PR 评论记录运行 URL 与 head SHA。
- 本文件不含存档内容、DM 秘密、规则书正文或本地个人绝对路径；所有路径以 `%TEMP%\talkdnd-414\` 形式脱敏。
