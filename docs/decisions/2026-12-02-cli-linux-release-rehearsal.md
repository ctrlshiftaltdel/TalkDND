# CLI 最终版 · Linux 候选游玩包非发版演练与续档（#437）

> 任务：[#437](https://github.com/ctrlshiftaltdel/TalkDND/issues/437)。补 [#414](2026-12-01-cli-release-package-continuity.md)（只有 Windows 已发布资产实测）与 [#433](2026-12-01-cli-2024-combat-resume.md)（只用 `build-artifacts` 制品加源码导出）的证据差异：用 `release.yml` 的 `workflow_dispatch` 非发版演练，在隔离 Linux x86_64 环境核对整包归档，再把解包目录改成含空格的路径、从包外目录用包内二进制跑一份原创 `5.5e-srd` 合成档，完成建档、掷骰、简短战斗与重启续档。
> 口径：一次演练归档、一个平台（Linux x86_64）、一个规则集（5.5e SRD / `5.5e-srd`）、一个原创合成档。**不**推断已发布资产、其它平台、完整书 pack、PDF 转换、崩溃恢复或长期战役。所有内容为自创合成事实；不含版权文本、真实存档、DM 秘密或私有材料。
> 结论：该演练归档可追溯、内容自包含且隐私清单合规；改名并异地调用后可正常建档、掷骰、进行简短战斗，并在独立进程重启后从同一存档续接，所有写入都留在包内。演练未创建标签或 GitHub Release。

## 1. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Debian GNU/Linux 13.8，x86_64，kernel `6.12.118+deb13-amd64` |
| 资源 | 8 vCPU / 11,866 MB；`/tmp` 为 `tmpfs`（5.6 G），可用约 4.9 G |
| 执行方式 | 所有者已有的 Linux 虚拟机，经 Proxmox `qm guest exec` 驱动；隔离目录 `/tmp/437/`，未安装软件包，未改系统配置 |
| 基线 | `main` = `36497f323302dc880df64491e163abd8ac6ef1a8`（等于派发时的 `origin/main`） |
| 演练 workflow | `release.yml` `workflow_dispatch` → [run 46796749838](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46796749838)，`success`；三个平台 build job 全 `success`，`GitHub Release` job 为 `skipped`（非 tag 事件） |
| Actions 制品 | `talkdnd-letsplay-linux-x86_64`，9,748,306 B，制品摘要 `sha256:08098d32526fc82a9ddba6b8cce7969c1b525166ca920c0129e85b1791ef56d9` |
| 包内归档 | `talkdnd-letsplay-dry-linux-x86_64.tar.gz`，9,751,925 B，SHA-256 `4872eec4560580a6f1453153930c83f96eaf0dafbe1343c0439d326fca9e20b8` |
| 随包校验文件 | `talkdnd-letsplay-dry-linux-x86_64.tar.gz.sha256`，内容为同一哈希 |
| 二进制 | `bin/combat-sim` 7,560,208 B；`bin/talkdnd` 12,838,008 B；两者 `--version` 均为 `1.8.0` |

获取方式：

```bash
gh run download 46796749838 -n talkdnd-letsplay-linux-x86_64 -D /tmp/437-artifact
sha256sum -c talkdnd-letsplay-dry-linux-x86_64.tar.gz.sha256   # RC 0，OK
```

制品先落到本机，再经 Proxmox 宿主中转传入虚拟机；在虚拟机内再次
`sha256sum -c` 为 `OK`，SHA-256 与上表一致。归档名里的 `dry` 来自
`release.yml` 对非 tag 事件使用的固定标签，不代表已发布版本。本次没有
推送 `v*` 标签，`GitHub Release` job 被 workflow 条件跳过，也没有创建任何
GitHub Release。

## 2. AC-1：归档、校验清单与隐私排除

解包目录只有一个顶层 `TalkDND/`。逐项核对如下。

```bash
tar -tzf talkdnd-letsplay-dry-linux-x86_64.tar.gz | grep -v '/$' | LC_ALL=C sort -u > listed.txt
# 单一顶层目录
ls -A unpack/                                  # TalkDND
# 1) tar.gz 与随包 SHA-256
sha256sum talkdnd-letsplay-dry-linux-x86_64.tar.gz
cat talkdnd-letsplay-dry-linux-x86_64.tar.gz.sha256
# 2) 包内清单
cd unpack/TalkDND && sha256sum -c .talkdnd-files.txt
# 3) 授权文件清单：tracked LetsPlay + NOTICE + LICENSE + 两个二进制 + 清单
diff -u allowed.txt listed.txt
# 4) 二进制可执行位与版本
ls -l bin/combat-sim bin/talkdnd
./bin/combat-sim --version && ./bin/talkdnd --version
```

| 核对项 | 实测 | 判定 |
|---|---|---|
| tar.gz 与随包 `.sha256` | 两处均为 `4872eec4…e20b8` | 一致 |
| 包内 `.talkdnd-files.txt` | 120 行；`sha256sum -c` 为 120 OK / 0 FAIL；清单路径集合与实际文件集合（去掉清单自身）完全一致 | 通过 |
| 顶层目录 | 只有一个 `TalkDND/` | 通过 |
| 授权文件清单 | 归档文件 121 个，与「116 个 tracked `LetsPlay/` 文件 + `NOTICE` + `LICENSE` + `bin/combat-sim` + `bin/talkdnd` + `.talkdnd-files.txt`」逐条 `diff` 为空 | 通过 |
| 两份二进制 | 均为 `-rwxr-xr-x`；`combat-sim 1.8.0`、`talkdnd 1.8.0` | 通过 |
| 私有文件排除 | `*.pdf` 0 个；无 `dm-secrets.md`；无 `Saves/` 正文（仅 `Saves/README.md`）；`Rules/2014/`、`Rules/2024/`、`Adventures/` 仅 `README.md`；无顶层 `Rules/rulings*.md`、`*/local/`、`*/fixes/`、`handouts.yaml`、`.talkdnd/` | 通过 |

本项只使用 `release.yml` 的演练制品；`build-artifacts` 制品或手拼目录未用于
本判定。

## 3. AC-2：含空格改名、包外调用与重启续档

### 3.1 目录与调用方式

```sh
PKG="/tmp/437/play/我的 冒险 437 包"      # 由解包后的 TalkDND/ 改名
EXT="/tmp/437/play/外部 调用目录"         # 包外工作目录，初始为空
T="$PKG/bin/talkdnd"
CS="$PKG/bin/combat-sim"
SAVE="$PKG/Saves/2026-12-02-01"
cd "$EXT"
ls -A | wc -l                             # 0
```

所有命令都在 `EXT` 中执行，程序路径和存档路径都是包内绝对路径。

### 3.2 建档

```sh
"$T" new --ruleset 5.5e-srd --scope 0 --date 2026-12-02   # RC 0，created Saves/2026-12-02-01
"$T" chargen set adventure "Rehearsal 437"                # RC 0
"$T" chargen set species human
"$T" chargen set class sorcerer
"$T" chargen set level 1
"$T" chargen set background acolyte
"$T" chargen array                                         # pool: [15, 14, 13, 12, 10, 8]
"$T" chargen assign str=8 dex=14 con=13 int=10 wis=12 cha=15
"$T" chargen asi cha=2 int=1
"$T" chargen set skills arcana,deception
"$T" chargen set languages none
"$T" chargen set tools none
"$T" chargen set spells "fire bolt, light, mage hand, prestidigitation, shield, magic-missile"
"$T" chargen set background-equipment A
"$T" chargen set class-equipment A
"$T" chargen set name Riva
"$T" chargen validate
"$T" chargen sheet --player Riva
"$T" chargen confirm
```

`chargen validate` 结果：`str 8 dex 14 con 13 int 11 wis 12 cha 17 | HP 7 AC 12 prof +2`，
`0 error(s), 2 warning(s)`（技能可选 3 个只选了 2 个；合成冒险名无起始等级数据），
随后 `sheet` 写出 `Characters/riva.md`，`confirm` 成功。建档结束时
`ls -A "$EXT" | wc -l` 仍为 `0`。

### 3.3 一次实际掷骰

```sh
"$CS" roll 1d20+5 --dc 15 --seed 21 --save "$SAVE"
# 1d20(17)+5=22 vs DC 15 PASS
```

退出码 `0`；结果写进包内 `Saves/2026-12-02-01/rolls.log`。

### 3.4 简短战斗

```sh
CAMPAIGN="$SAVE/combat/campaign.yaml"
"$CS" --campaign "$CAMPAIGN" --state fight quick --foe guard:1 --distance 5 --seed 100
"$CS" --campaign "$CAMPAIGN" --state fight init --seed 100
"$CS" --campaign "$CAMPAIGN" --state fight attack Guard Riva spear --seed 3
"$CS" --campaign "$CAMPAIGN" --state fight reaction 0c93b155a0035ac4-1 take --seed 999
"$CS" --campaign "$CAMPAIGN" --state fight next
"$CS" --campaign "$CAMPAIGN" --state fight attack Riva Guard spear --seed 5
"$CS" --campaign "$CAMPAIGN" --state fight next
"$CS" --campaign "$CAMPAIGN" --state fight attack Guard Riva spear --seed 4
"$CS" --campaign "$CAMPAIGN" --state fight status
```

关键输出（均为真实退出码 `0`）：

```text
Initiative Guard: 1d20(16)+1=17
Initiative Riva: 1d20(13)+2=15
Round 1 - Guard's turn
Riva can use Shield. Resolve with `reaction 0c93b155a0035ac4-1 take` or `reaction 0c93b155a0035ac4-1 pass`.
Guard attacks Riva with Spear: 1d20(13)+3=16 vs AC 12 HIT
Riva spends 1 spell-slot-1
Riva uses Shield (reaction)
Guard now misses: 16 vs AC 12+5[shielded]=17 MISS
Round 1 - Riva's turn
Riva attacks Guard with Spear: 1d20(4)+1=5 vs AC 16 MISS
Round 2 - Guard's turn
Riva can use Shield. Resolve with `reaction c540e2b9d0881551-1 take` or `reaction c540e2b9d0881551-1 pass`.
```

战斗状态：Guard HP 11/11 AC 16；Riva HP 7/7 AC 12，`spell-slot-1 1/2`，
Round 2 待决反应 `c540e2b9d0881551-1`。

### 3.5 重启后的同档续接

在同一 `PKG`、同一 `SAVE` 上另起进程：

```sh
sha256sum "$SAVE/combat/fight.state.json" "$SAVE/combat/party-state.yaml"   # 重启前
"$T" start --no-pdf2md                                                     # RC 0
sha256sum "$SAVE/combat/fight.state.json" "$SAVE/combat/party-state.yaml"   # 重启后
"$CS" --campaign "$CAMPAIGN" --state fight status
"$CS" --campaign "$CAMPAIGN" --state fight reaction c540e2b9d0881551-1 take --seed 7
"$CS" --campaign "$CAMPAIGN" --state fight status
```

| 核对项 | 重启前 | 重启后 | 判定 |
|---|---|---|---|
| `fight.state.json` SHA-256 | `61421ef12567886092a7c521eed90419017a158ebad0814d1b5a938de82ca5b6` | 同值 | 一致 |
| `party-state.yaml` SHA-256 | `f7cd620c664406a2f11efc1982bc2efeff60c777ebb85868eac148f37e8d84e8` | 同值 | 一致 |
| 回合与先攻 | Round 2，Guard 17 / Riva 15 | 同值 | 一致 |
| HP / 资源 | Riva HP 7/7，`spell-slot-1 1/2` | 同值 | 一致 |
| 待决反应 | `c540e2b9d0881551-1`（Shield） | 同 ID | 一致 |

`start` 摘要显示规则集 `5.5e SRD`、`content check: 0 error(s), 347 warning(s)`、
`存档校验: OK`，退出码 `0`。重启后继续结算同一待决反应也成功：

```text
Guard attacks Riva with Spear: 1d20(14)+3=17 vs AC 12 HIT
Riva spends 1 spell-slot-1
Riva uses Shield (reaction)
Riva is now shielded; source: Riva
Riva takes 5 damage (5 piercing (1d6(4)+1=5))
```

结算后 Riva HP `2/7`、`spell-slot-1 0/2`，仍在 Round 2 Guard 的回合。

### 3.6 写入位置

- 包外工作目录 `EXT`：建档、掷骰、战斗、重启前后计数都是 `0`；`EXT/Saves` 不存在。
- `rolls.log`：7 行，其中 6 行含 `1d20`（含掷骰与战斗检定/攻击）；全部在包内。
- 本次写入都在包内，位于 `Saves/2026-12-02-01/`：`Characters/riva.md`、
  `Sessions/2026-12-02-session-00-setup.md`、`canon.md`、`chargen.json`、
  `combat/campaign.yaml`、`combat/fight.state.json`(+`.lock`)、
  `combat/party-state.yaml`、`digest.md`、`dm-secrets.md`、`integrity.yaml`、
  `progress.yaml`、`rolls.log`、`save-meta.yaml`、`sheets/riva.yaml`、
  `.cache/content-check.json`、`.talkdnd.integrity.lock`。
- `new` 还把出厂默认裁定复制成包内 `Rules/rulings.md`、`Rules/rulings-2014.md`、
  `Rules/rulings-2024.md`（用户数据区，仍留在包内，没有写到调用目录）。

## 4. AC-3：报告范围、检查与 CI

- 本任务只新增本报告一个跟踪文件；没有修改 workflow、发布配置、规则数据、
  存档 schema 或代码，没有创建标签，没有创建 GitHub Release。
- 合并门要求的项目检查（在同一 Worktree 真实执行，命令与退出码）：

| 检查 | 命令 | 退出码 |
|---|---|---|
| 套件就绪 | `uv run --no-project python scripts/validate_kit.py --project-ready` | `0` |
| 套件 unittest | `uv run --no-project python -m unittest discover -s tests` | `0`（`OK (skipped=39)`） |
| 版权泄漏 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- check-leaks` | `0` |
| 游玩目录自洽 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- check-letsplay` | `0` |

- 当前 head 的 CI 结果与九字段证据矩阵发布在 PR 评论；矩阵 `commit_sha`
  绑定该 PR 的最终 head。本文件不内嵌会随提交变化的 SHA。

## 5. 边界与未验证

- 只测 Linux x86_64 与 `5.5e-srd`；未测 macOS、Windows、完整书 pack、PDF/pdf2md、
  真实冒险文本、崩溃恢复或长期战役。
- 演练制品标签为 `dry`，不是已发布资产；本报告不据此宣称某个已发布版本可用。
- 战斗只推进到 Round 2 的待决反应并在重启后结算一次，不代表完整遭遇平衡或 AI 质量。
- 合成档的 `dm-secrets.md`、会话日志正文与角色卡正文未写入本报告；只引用骰子行与状态字段。
