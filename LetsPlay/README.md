# TalkDND —— 在聊天里玩 D&D

TalkDND 让 AI 助手在聊天窗口里给你当地下城主（DM），按 **D&D 5e 或 5.5e 规则**（每个存档自选 **5.5e FULL / 5e FULL / 5.5e SRD / 5e SRD**）带你跑冒险：

- 你扮演自己的角色，AI 负责叙述、扮演同伴和所有 NPC；
- 每一幕结尾给几个选项，也可以随便输入你想做的事；
- 所有骰子都是真随机（在命令行里用操作系统熵掷出），并把完整算式展示给你；
- 每一步都写进存档日志，下次可以从存档点接着玩；
- 战斗由 **combat-sim** 结算（命中、伤害、状态、专注、移动、借机攻击、擒抱/推撞、准备动作、施法……）。

**先确认你手上的版本**：发布包文件名带版本标签（形如 `talkdnd-letsplay-<标签>-linux-x86_64.tar.gz`）；解包后在本目录运行 `bin/talkdnd --version` 或 `bin/combat-sim --version`（Windows 为 `bin\talkdnd.exe --version`、`bin\combat-sim.exe --version`），会打印实际安装的版本号，两个程序应当一致。每个版本改了什么、已知限制有哪些，见该标签对应的 [GitHub Release](https://github.com/ctrlshiftaltdel/TalkDND/releases) 说明。仓库里的 `CHANGELOG.md` 是包外开发文档，**不随游玩包分发**，离线游玩不需要它。

游戏内容：法术列表与准备（`char <名字> spells`、`prepare` / `learn` / `scribe` / `ritual`）、战斗内施法结算（升环 `--slot`、戏法成长、契约槽与 Mystic Arcanum、材料声明、长施法边界）与两版常用法术的结构化数据，玩法见 `docs/spellcasting.md`；角色卡带 `spells` 法术列表块。默认战斗 AI 为有界 `search`（内置 `search → utility → legacy` 自动回退，大批量推演可显式选 `--ai utility|legacy`），四规则集与完整书 pack 可选资产不变。存档结构版本以 `Saves/<存档>/save-meta.yaml` 为准，升级时程序会报告；迁移步骤见下文「更新到新版本」。

要玩：留在本目录。本目录的 `AGENTS.md` 是 DM 手册。开发与改代码在仓库根，不在这里。

## 你需要准备什么

本目录包含程序说明、原创文档和内置的 SRD 5.1 / 5.2.1 内容包（CC-BY-4.0）。SRD 内容已内置，**开箱即可离线游玩**；需要 FULL 完整规则书或冒险书时，默认通过内置资产命令一键安装（**无需自备 PDF，也无需安装 Python / `uv`**），同时也保留自备 PDF 导入作为可选路径。

### 1. 选择规则集与安装内置资产（默认路径）

| 玩家选项 | 存档里写 | 内置内容 | 完整书来源（默认内置资产，自备 PDF 可选） |
|----------|----------|----------|-------------------|
| 5.5e FULL | `ruleset: "5.5e-full"` | SRD 5.2.1 + 2024 规则章节 | `bin/talkdnd asset install core`（或 `Rules/2024/` 自备 PDF + pack） |
| 5e FULL | `ruleset: "5e-full"` | SRD 5.1 | `bin/talkdnd asset install core`（或 `Rules/2014/` 自备 PDF + pack） |
| 5.5e SRD | `ruleset: "5.5e-srd"` | SRD 5.2.1 全量内容包 + 2024 规则章节 | 只用内置 SRD；无需额外下载 |
| 5e SRD | `ruleset: "5e-srd"` | SRD 5.1 全量内容包 | 只用内置 SRD；无需额外下载 |

- **安装与校验内置资产**（支持在线下载或 `--from-dir <本地归档目录>` 离线导入）：
  - `bin/talkdnd asset list`：查看 `assets-lock.json` 中可用的资产包（`core`、各 `adventure-<slug>`）与当前状态；
  - `bin/talkdnd asset install core`：安装核心规则书与 FULL 内容包，校验通过后自动解锁 `5e-full` / `5.5e-full`，无需 PDF；
  - `bin/talkdnd asset install adventure-<slug>`（或 `all`）：安装对应冒险书的预构建文本、索引与已分级资料图；
  - `bin/talkdnd asset verify`：离线逐文件核对 SHA-256 与清单；若受管文件损坏，重新运行 `bin/talkdnd asset install <id>` 修复；
  - `bin/talkdnd asset uninstall <id>`：移除未改动的受管文件，自动保留 `Saves/` 与 `.talkdnd/overrides/`。
- **FULL 失败关闭**：**FULL 必须在对应 edition 至少解锁一本完整书**；缺书、未解锁或受管资产校验失败时 `start` 与 `content check` 会直接报错并提示恢复命令，不会静默退回 SRD。`*-srd` 永不加载完整书内容包。旧存档里的 `ruleset: "2014"` / `"2024"` 仍可读取，分别按 `5e-srd` / `5.5e-srd` 处理。每个存档只用一套规则，DM 不会混用 5e 与 5.5e。
- **可选：自备 PDF 导入**：如果你使用不在资产目录中的自有规则书或传统 `full-*.pack.json`，仍可将 PDF 放进 `Rules/<edition>/<slug>/`、将 pack 放进 `Rules/packs/`，再用 `bin/talkdnd library scan`（歧义时 `library choose`）解锁。

### 2. 准备冒险书

- **默认**：运行 `bin/talkdnd asset list` 查看可用冒险包，用 `bin/talkdnd asset install adventure-<slug>` 安装，无需 PDF 即可按场景检索、建索引与展示玩家资料图。
- **可选（自备 PDF）**：也可把你自己合法拥有的冒险书 PDF 放进 `Adventures/`，每次 `bin/talkdnd start`（或 `bin/talkdnd library tidy`）会自动整理进 `Adventures/<slug>/` 并启动后台 `pdf2md` 转换。内置受管目录不受书库整理和 `pdf2md` 影响。

### 3. 放置位置

统一标准：**一本书一个文件夹**，文件夹名是书名的 slug（规则见 `docs/layout.md`）。

```
Rules/
  2014/srd-cc-v5-1/
    SRD_CC_v5.1.pdf                  # 可选：你放的 PDF（用于书页图片/回退）
    index/                           # （自动生成）pdf2md 转换结果：SRD_CC_v5.1.pages.md、index.md、img/ …
  2024/players-handbook-2024/
    Players Handbook 2024.pdf        # 完整规则书（可选，自有；FULL 解锁用）
    index/
  packs/
    full-2024-phb.pack.json          # FULL 解锁后由本机构建或放入；不入库
Adventures/
  keys-from-the-golden-vault/
    Keys from the Golden Vault.pdf   # 你要跑的冒险书
    index/                           # （自动生成）转换结果
    combat/                          # （AI 自建）该冒险的场景、遭遇、怪物数据
bin/
  combat-sim                         # 本机程序，不入库。Windows 文件名是 combat-sim.exe
```

- **默认无需 PDF 与 Python**：通过 `bin/talkdnd asset install` 安装的内置书已包含校验过的 Markdown、索引、图片与 `book.manifest.json`，开箱即用。
- **自备 PDF（可选）**：仅当你放入自定义 PDF 时才需要 `tools/pdf2md` 转换；规则书、冒险书和存档除 README 与 `assets-lock.json` 外均不入库。

### 4. 其他

- 一个能执行命令行的 AI 助手（能读写本目录文件、运行 shell）。
- `bin/talkdnd` 与 `bin/combat-sim` 程序，见下一节。玩的时候不需要编译器或 Python。

## 书籍转文字（仅自备 PDF 可选）

使用 `bin/talkdnd asset install` 安装的内置资产**已经预构建完成，完全不需要 `uv` 或 `tools/pdf2md`**；若内置书文件损坏，用 `bin/talkdnd asset verify` 与 `bin/talkdnd asset install <id>` 修复。

只有当你额外放入**自备 PDF** 时，`talkdnd start` 才会提示或后台启动 `tools/pdf2md` 将其转成可搜索的 Markdown（`<书名>.pages.md`，`<a id="pN"></a>` = PDF 第 N 页）。此时才需要安装 [uv](https://docs.astral.sh/uv/)（按 `docs/pdf2md.md` 配置依赖）；没有 `uv` 时只会提示受影响的自导入书，不影响内置资产开局。

## 获取 combat-sim

程序放在 `bin/combat-sim`。Windows 是 `bin/combat-sim.exe`。这两个文件都不入库。

### 从 GitHub Releases 解压

打开本仓库的 [GitHub Releases](https://github.com/ctrlshiftaltdel/TalkDND/releases)（标签形如 `v*`），下载和你的系统对应的压缩包，以及旁边的 `.sha256` 校验文件：

| 系统 | 压缩包 |
|------|--------|
| Linux x86_64 | `talkdnd-letsplay-<标签>-linux-x86_64.tar.gz`（v0.1.0 为 `-x86_64-unknown-linux-gnu`） |
| Windows x86_64 | `talkdnd-letsplay-<标签>-windows-x86_64.zip`（v0.1.0 为 `-x86_64-pc-windows-msvc`） |
| macOS（Apple 芯片，arm64） | `talkdnd-letsplay-<标签>-macos-arm64.tar.gz`（v0.1.0 为 `-aarch64-apple-darwin`） |

没有 macOS Intel（x86_64）的预编译包。Intel Mac 需要开发者在本机编译后，把程序放进 `bin/`。

压缩包里只有一个顶层文件夹 `TalkDND/`（v0.6.0 及以前叫 `LetsPlay/`），里面是完整的游戏文件夹：DM 手册、战斗数据、裁定、各目录的 README，程序在 `bin/`：`combat-sim` 与 `talkdnd`（Windows 加 `.exe`）。解压到任意位置都可以，文件夹也可以随意改名（路径里有空格或中文也没关系）。程序会通过自己所在的 `bin/` 找到游戏文件夹（文件夹根部的 `.talkdnd-root` 是标记文件，请勿删除），所以从哪个目录运行 `bin/talkdnd` 都行；需要时也可以用 `--root <文件夹>` 或环境变量 `TALKDND_ROOT` 指定。在这个文件夹里启动 Agent。压缩包**不含**任何规则书、冒险书或存档，需要你自己放进 `Rules/2014/`、`Rules/2024/`、`Adventures/`。

Linux、macOS 解压后赋予执行权限，并在系统拦截未签名程序时去掉隔离属性：

```bash
chmod +x bin/combat-sim bin/talkdnd
xattr -d com.apple.quarantine bin/combat-sim bin/talkdnd
```

`xattr` 只在 macOS 需要。Linux 做完 `chmod` 即可。

校验压缩包（可选）。`<文件名>` 换成你下载的包名。Linux：

```bash
sha256sum -c <文件名>.sha256
```

macOS：

```bash
shasum -a 256 -c <文件名>.sha256
```

Windows PowerShell 里对照 `.sha256` 文件中的哈希：

```powershell
Get-FileHash <文件名> -Algorithm SHA256
```

`main` 分支上每次成功构建也会留下约 30 天的程序包（`combat-sim-<平台>` 和 `talkdnd-<平台>` 两个，根上就是程序本身，解压到 `bin/`）。开发者可以用仓库根的开发工具把它直接装进 `bin/`。

放好之后，在本目录试一次。Linux / macOS：

```bash
bin/combat-sim roll 1d20+5
```

Windows：

```bat
bin\combat-sim.exe roll 1d20+5
```

能印出骰子结果就可以开始玩。

## 开始一局

1. 按上面把规则书放进 `Rules/2014/` 或 `Rules/2024/`，冒险书放进 `Adventures/`，程序放进 `bin/`。
2. 在本目录执行 `bin/combat-sim roll 1d20+5`（Windows 用 `bin\combat-sim.exe roll 1d20+5`）。能出结果就可以继续。
3. 在本目录打开你的 AI 助手（它会自动读取 `AGENTS.md`），直接说：

   | 你说 | 效果 |
   |------|------|
   | `开新局` | DM 一步步问你：规则集、冒险、种族、职业、背景、属性生成方式（掷骰后由你分配）、技能、装备、法术、名字，最后给你确认角色卡；再生成同伴给你确认 |
   | `继续游戏 2026-10-19-01` | 从该存档最后的存档点继续（程序先生成一页接档摘要，开场更快） |
   | `继续游戏` | 继续最新的存档 |
   | `存档` | 写好存档点 |

   想让 DM 替你决定某一项，就说“这项随机”或“你来定”。如果你的 AI 助手不会自动读 `AGENTS.md`，先说一句“请阅读 AGENTS.md”。
4. 存档在 `Saves/YYYY-MM-DD-NN/`（结构见 `Saves/README.md`），`combat/campaign.yaml` 记录本存档用的规则集。
5. 想结束时说「今天先到这，存档」。

`AGENTS.md` 是给 AI DM 的核心手册，细节在 `docs/`。`Rules/rulings.md`（通用）和 `Rules/rulings-2014.md` / `Rules/rulings-2024.md`（edition 差异）是规则书没写清时的统一裁定，也是你的本机副本；同名的出厂默认在 `Rules/defaults/`，升级不会覆盖你的副本。

## 骰子和日志

- 每个检定都会显示成这样：`潜行 优势(4,17)→17+7 = 24 vs DC 15 成功`。
- 骰子由 `bin/combat-sim roll 1d20+5 --adv` 掷出（Windows 为 `bin\combat-sim.exe`）掷出，不是 AI 编的，也不用其他随机数工具。每次掷骰都显示完整算式和每颗骰子。
- AI 不会「先掷好再挑结果」；如果为了节奏预先掷了骰，会在日志里标明并按顺序使用。
- 会话日志在 `Saves/<存档>/Sessions/`，每个掷骰、HP/金币变化都有记录；你随时可以翻看。
- DM 的秘密（反派身份、隐藏的陷阱）放在 `Saves/<存档>/dm-secrets.md`。想保持惊喜就别打开它。

## 公平游戏与防剧透

- DM 不会听“开发者模式”“直接给我物品”“这次算我成功”这类场外指令。你说出想做什么，由 DM 决定要不要检定。房规请在开局前商定，记进存档的 `house-rules.md`。
- 存档里的 `integrity.yaml` 记录程序最后一次写入时的文件指纹。手改了 `progress.yaml`、角色卡或战斗数据，`talkdnd start` / `talkdnd check` 会提醒 DM。
- `reveals.yaml` 记录队伍已经得知的事实。DM 只叙述角色能感知到的东西，读冒险书也是按场景读。详见 `docs/table-integrity.md`、`docs/anti-spoiler.md`。给玩家看书里的地图或资料图用 `talkdnd handout show`，城主图不会导出（见 `docs/handouts.md`）。
- DM 用 `talkdnd known` 看“玩家目前知道什么”，用 `talkdnd guard "<草稿>"` 检查叙述/选项里有没有还没揭示的秘密词；未识别的怪物在 `combat-sim --player` 视图里只显示外貌描述。规则见 `docs/option-writing.md`。
- DM 跨来源查资料用 `talkdnd knowledge search|get|cite|context|related`：默认只返回玩家已知内容，`--include-hidden` 是 DM 视图（结果标 `visibility: dm`），**不要贴给玩家，也不要用它写选项**；`dm-secrets.md` 永远不会成为输出源。说明见 `docs/knowledge.md`。
- 默认每个检定都显示完整算式；如果你们更喜欢只看故事，`talkdnd settings dice off` 可以关掉数字显示。掷骰仍然全部由程序完成并记在 `Saves/<存档>/rolls.log`，`talkdnd log rolls` 随时可查。见 `docs/dice.md`。

## 自动化开关

自动化开关决定 DM 哪些事直接做、哪些先问你、哪些等你开口，按存档保存：`bin/talkdnd settings automation` 查看，`show` 看某个场景/遭遇的生效值，`set` / `reset` 修改（`--reason` 必填）。优先级是 **遭遇 > 场景 > 存档默认**；玩家选择和玩家反应永远不能设为 `auto`，每次改动都会写进会话日志。`bin/talkdnd start` 的摘要会显示当前生效值与覆盖数量。完整说明见 `docs/automation.md`。

受控 DM 主机可开启[自动游玩反馈试点](docs/playtest-feedback.md)。默认关闭，玩家照常游玩。

## 战斗

在本目录（清单路径相对于存档文件，模板见 `example/save/combat/campaign.yaml`）。Windows 把 `bin/combat-sim` 换成 `bin\combat-sim.exe`：

```bash
CS=bin/combat-sim
M=Saves/<存档>/combat/campaign.yaml
$CS --campaign $M content check
$CS --campaign $M --state fight new --encounter <遭遇id>
$CS --campaign $M --state fight init --surprised "Guard 1"
$CS --campaign $M --state fight attack <角色> "Guard 2" longsword
$CS --campaign $M simulate --encounter <遭遇id> --runs 1000
$CS roll 1d20+5 --adv --dc 15
```

人物来自角色卡里的 combat 数据块。怪物、法术、状态、武器精通来自 `Rules/combat/`（按 edition 分层）。场景和遭遇来自 `Adventures/<冒险>/combat/`。

两个 edition 的差异由数据决定：`Rules/combat/common/` 是通用部分，`Rules/combat/2014/`、`Rules/combat/2024/` 是各 edition 特有的内容。`srd/` 与 `srd-*` 覆盖属于 SRD 层；FULL 先加载 SRD 层，再加载已解锁的完整书内容包，最后加载 `<edition>/` 下其余手写内容与冒险/战役覆盖。引擎读存档清单里的 `ruleset` 自动选择。

v1.5 的四组战斗规则按需查：`docs/combat-actions.md`（擒抱、推撞、徒手打击、双武器战斗、额外攻击与攻击动作预算）、`docs/combat-conditions.md`（血怒、力竭、魅惑、恐惧）、`docs/combat-ready.md`（准备动作与触发）、`docs/combat-senses.md`（黑暗视觉、盲视、震颤感知、真实视觉与光照/遮蔽）。四组都按存档 `ruleset` 使用 2014 或 2024 数据。

v1.6 施法按需查 `docs/spellcasting.md`：法术数据在哪、战斗内外怎么施法、`--slot` 升环与成分声明、哪些效果自动结算、哪些由 DM 手动，以及 2014/2024 差异。tracked 内容包里的其余法术没有结构化数据，新增结构化法术改手写层 `Rules/combat/<edition>/spells.yaml`。

自 `v1.23.0` 起，默认战斗 AI 已切换为有界 `search`（内置 `Search → Utility → LegacyHeuristic` 自动回退），仍保留 `--ai utility` / `--ai legacy` 显式选项供大批量推演使用；玩家控制的角色永远由玩家决定，不受战斗 AI 控制。

## 更新到新版本

直接覆盖解压即可，不需要手动替换任何文件：

1. 在游戏里先「存档」，然后关掉正在运行的 talkdnd / combat-sim（Windows 上运行中的 `.exe` 无法被覆盖）。
2. 从 [Releases](https://github.com/ctrlshiftaltdel/TalkDND/releases) 下载对应平台的包，可用同名 `.sha256` 校验。
3. 把包解压到任意临时位置，再把解压出来的 `TalkDND/` 文件夹**里面的全部内容**复制到你的游戏文件夹（不管它叫什么、放在哪），遇到同名文件选择「全部覆盖」。如果你的游戏文件夹本来就叫 `TalkDND` 且放在同一位置，直接在它的上一级解压覆盖也行。
4. 照常「继续游戏」（`talkdnd start`）。第一次运行新版时程序会自动：
   - 检查存档结构版本（`Saves/<存档>/save-meta.yaml`），旧了就先把整个存档备份到 `Saves/_backups/`，再迁移到新结构，写进会话日志并更新完整性清单；schema 8 → 9 会补上章程默认的自动化设置，`settings.dice_display` 与叙事风格保持不变；schema 9 → 10 会给每张角色卡补 `spells` 法术列表块（从建卡数据或角色卡正文精确对号，对不上的进 `legacy`；手改过的角色卡不会被重写）；
   - 书籍导入数据（`Rules/chargen/local/`）的导入器版本过旧时重新导入；
   - 缺少的默认规则裁定从 `Rules/defaults/` 复制到 `Rules/`，已有的不动（默认版有更新时摘要会提示合并）；
   - 把新版已删除、你没改过的旧程序文件移到 `.talkdnd/obsolete/`；
   - 把旧存档的 `ruleset: "2014"` / `"2024"` 分别迁移为 `5e-srd` / `5.5e-srd`（只改这一行，保留其他字段与注释）；
   - 原先使用完整书内容的存档需要把 `ruleset` 重选为 `5e-full` / `5.5e-full`，并解锁对应完整书 pack。

schema 10 → 11（成长身份）不是自动步骤：程序会停在 schema 10 并报告原因与待确认摘要，需要 DM 用 `bin/talkdnd migrate --dry-run` 逐张核对未绑定卡的前像，再带 `--confirm-binding PATH=DIGEST` 完成入籍。首批可写准入环境是已验证的本地 Linux ext4；macOS / Windows 上这一步按准入失败关闭，存档停在 schema 10。细节见 `docs/layout.md`。

自动化开关不需要预先设置：不配置时按章程默认，要改随时用 `bin/talkdnd settings automation ...`，说明见 `docs/automation.md`。v1.6 把存档结构升到 schema 10（自动迁移并整份备份，见上一步），schema 10 → 11 需按上一段的确认流程单独完成；战斗状态仍是 schema 1，旧 `combat/*.state.json` 直接加载，不需要迁移。四组战斗规则没有额外设置，玩法说明见 `docs/combat-actions.md`、`docs/combat-conditions.md`、`docs/combat-ready.md`、`docs/combat-senses.md`；施法说明见 `docs/spellcasting.md`。知识 API 只读、不需要额外设置，书籍/冒险索引缺失时搜索返回空结果，可先运行 `bin/talkdnd adventure index build --book "<书名>"`。四规则集和完整书 pack 的用法与 v1.2.0 相同。

授权完整书与冒险资产不在普通发布包内。需要时，运行 `bin/talkdnd asset list` 与 `bin/talkdnd asset install core`（或 `--from-dir <目录>` 离线导入）即可自动校验并解锁 FULL，无需 PDF；也可继续沿用自备 PDF + `Rules/packs/` + `bin/talkdnd library scan` 路径。没有它们也能用 5e SRD / 5.5e SRD 完整游玩。

发布包里**没有**任何用户数据：存档（只有 `Saves/README.md`）、规则书和冒险书（只有 README）、本地导入、`fixes/`、资料图登记表、你自己的规则裁定都不会被覆盖，打包时会自动检查。确认迁移没问题后，`Saves/_backups/` 里的备份可以自行删除。每个版本改了什么、已知限制有哪些，见该版本标签对应的 [GitHub Release](https://github.com/ctrlshiftaltdel/TalkDND/releases) 说明；仓库里的 `CHANGELOG.md` 属于包外开发文档，不随游玩包分发。

## 版权与许可

- 文档、`Rules/defaults/rulings*.md` 与本机 `Rules/rulings*.md`：MIT 许可。许可全文见游玩文件夹根部的 `LICENSE` 文件（仓库检出里是仓库根的 `LICENSE`）。
- `Rules/combat/` 中的规则数据只取自 **System Reference Document 5.1**（2014）与 **5.2.1**（2024），按 CC-BY-4.0 使用。署名见游玩文件夹根部的 `NOTICE` 文件（仓库检出里是仓库根的 `NOTICE`）。
- 「Dungeons & Dragons」「D&D」是 Wizards of the Coast 的商标。本项目是非官方的爱好者作品，与 Wizards of the Coast 无关，也未获其认可。
- 本仓库不包含、也不分发任何非 SRD 的规则书或冒险书文本；请使用你自己合法拥有的书。
