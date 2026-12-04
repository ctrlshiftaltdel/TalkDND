# talkdnd-dev

`tools/` 的开发命令集。只用标准库，没有第三方依赖。在仓库根目录运行：

```bash
cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- <命令>
```

| 命令 | 作用 |
|------|------|
| `check-leaks` | 扫描 `git ls-files`：书籍文件（pdf/epub/docx）、书页图片、`Saves/` 等私有目录、pdf2md 生成目录、超过 300 KiB 的正文都算命中；逐行打印并退出 1 |
| `check-letsplay` | 检查 `LetsPlay/` 里跟踪的 md/yaml/yml/cmd/sh：不得引用目录外路径，骰子只能用 `combat-sim roll`；有命中时退出 1 |
| `migrate-layout` | 把旧的根目录游玩布局移进 `LetsPlay/`；默认 dry-run，`--apply` 才移动 |
| `fetch-binary` | 从 `main` 上最近一次成功的 `build-artifacts` 下载当前平台的 `combat-sim` 与 `talkdnd`，装到 `LetsPlay/bin/`；`--dry-run` 只打印，`--target` 指定三元组；需要已登录的 `gh` |
| `install-local` | release 构建 `tools/combat-sim` 与 `tools/talkdnd`，把两个二进制装到 `LetsPlay/bin/`；`--dry-run` 只打印 |
| `release-notes <tag>` | 取 `CHANGELOG.md` 里该 tag 的小节，附下载说明后打印；`--changelog` 可换文件 |
| `dispatch-preview <snapshot.tsv> --slots <N>` | 只读派发预演：读入 TSV 快照与可用槽位数，对 opted-in 的 `READY` 任务按 `P0`–`P3`、序号、Issue 号排序，列出可派发清单与逐条跳过原因（依赖未 `VERIFIED`、路径重叠、串行组占用、槽位不足）；格式见下节 |
| `dispatch-source collect\|poll --repo <owner/repo>` | 只读读取 GitHub 开放 Issue、登记块与开放 PR 变更文件，直接输出 `dispatch-preview` 能吃的 TSV 快照加 `#` 诊断；`poll` 做可停止的临时轮询；约定见「dispatch-source 输入约定」 |

退出码：0 通过或完成，1 检查有命中，2 用法错误或执行失败。

## dispatch-preview 快照格式

`dispatch-preview` 是只读预演：把从 GitHub Issue、活动登记块（`ORCH-TASK-REGISTRY`）与开放 PR 收集到的状态抄成一份 TSV 快照，命令只在快照内排序、判依赖、判路径与串行组冲突并打印。它不写文件、不启动进程、不访问网络、不管理令牌，也没有任何状态库；快照是唯一输入，同一份快照加同一槽位数永远得到同一输出。每行输出都带 `preview:` 前缀，不会被误当成真实派发记录。

```bash
cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- dispatch-preview snapshot.tsv --slots 2
```

> 注意：本节的两处示例命令（上方 `cargo run` 与下方样例的 `<TAB>` 转换命令）在 #458 的执行会话中均未能运行（该会话的命令执行工具无法启动任何命令，详见任务交付报告），按仓库规则标记为**待探测**；由 Master 在可运行环境真实执行并记录退出码后移除本提示。

`--slots` 必填（`0` 也合法），表示当前可用的执行槽位数。

记录类型（TSV，制表符分隔；空行与 `#` 开头的行忽略；接受 UTF-8 BOM 与 CRLF）：

| 类型 | 字段（依次） |
|------|--------------|
| `issue` | `issue`、Issue 号（≥1）、状态（状态机取值之一）、opt-in（`yes`/`no`）、优先级（`P0`–`P3`）、序号（≥0 整数）、路径（空格分隔）、依赖（空格分隔的 Issue 号）、串行组（可空） |
| `active` | `active`、Issue 号、锁定路径（空格分隔）、串行组（可空） |
| `openpr` | `openpr`、PR 号、变更路径（空格分隔） |

判定规则：

- 候选是状态 `READY` 且 opt-in `yes` 的 `issue` 行；其余 `issue` 行只用来判依赖或作上下文，不参与排序（非候选行仍须字段齐全，纯依赖行建议 opt-in 填 `no`）。
- 排序：`P0`→`P3`，再按序号，再按 Issue 号；检查顺序固定为依赖 → 路径 → 串行组 → 槽位，保证同一快照报同一个原因。
- 依赖：只有对应 `issue` 行状态为 `VERIFIED` 才算满足；缺失或任何其它状态都跳过并打印实际状态，且不影响其他独立任务的可见性。
- 路径按组件判重叠（父子都算）：与活动登记块、开放 PR、已选任务任一相交即跳过，原因指明来源与双方路径；`tools/a` 与 `tools/ab` 不算重叠；结尾 `/` 先归一化（`src/core/` 与 `src/core` 是同一把锁）。
- 串行组：候选与活动锁或已选任务同组即跳过；每组同时最多占一个槽位。
- 失败关闭（整份快照拒绝、退出 2）：未知记录类型、字段数不符、非法状态 / opt-in / 优先级 / 序号 / 路径 / 组名、重复 Issue 行、重复登记块、重复 PR、重复路径或依赖、自依赖、opted-in `READY` 行无路径、该行已持有活动锁。

最小样例（`<TAB>` 代表一个真正的制表符；行尾的 `<TAB>` 表示最后一个字段为空，其后不要再留空白）：

```text
# candidates plus the records they depend on
issue<TAB>457<TAB>READY<TAB>yes<TAB>P0<TAB>1<TAB>tools/c<TAB>450<TAB>
issue<TAB>458<TAB>READY<TAB>yes<TAB>P1<TAB>3<TAB>tools/a tools/b<TAB><TAB>rust-ci
issue<TAB>459<TAB>READY<TAB>no<TAB>P2<TAB>2<TAB>docs/x<TAB><TAB>
issue<TAB>450<TAB>VERIFIED<TAB>no<TAB>P0<TAB>0<TAB>docs/old<TAB><TAB>
active<TAB>455<TAB>tools/c<TAB>other
openpr<TAB>44<TAB>tools/q
```

把上面的样例存成 `sample.txt`，把每个 `<TAB>` 替换成一个制表符后另存为 `snapshot.tsv`，例如 PowerShell：

```powershell
(Get-Content sample.txt -Raw).Replace('<TAB>', "`t") | Set-Content snapshot.tsv
```

该样例里 #457 排最前：依赖 #450 已 `VERIFIED`，依赖检查通过后停在路径检查——`tools/c` 与活动锁 #455 重叠，带原因跳过；#458 与其他记录不冲突，占一个槽位；#459 未 opt-in，单独列出。跳过 #457 不影响 #458 被选出。

`fetch-binary` / `install-local` 装出来的文件只留在本机，不要提交。
## dispatch-source 输入约定（#459 只读试点）

`dispatch-source` 把 GitHub 上的任务状态**读成**上一节那份 TSV 快照，交给 `dispatch-preview` 排序。它只读：不评论、不打标签、不认领、不推送、不启动任何 Agent。输出里 `#` 开头是诊断，其余每行是一条快照记录，所以整份输出可以原样喂给 `dispatch-preview`。

```bash
cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- dispatch-source collect --repo <owner/repo> --slots 2
cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- dispatch-source poll --repo <owner/repo> --rounds 2 --interval-secs 5 --state <仓库外的状态文件>
```

### 信任校验（谁说了算）

| 信号 | 来源 | 规则 |
|------|------|------|
| 状态 | `ORCH-TASK-REGISTRY.status` | 登记块优先；与 `ORCH-DISPATCH-META.status` 冲突时按登记块并报 `anomaly` |
| opt-in | `auto-dispatch` 标签或 `meta.opt_in: yes` | 两者都没有就不是候选，只在 `not opted in` 里出现 |
| 优先级 / 序号 | `priority:Pn` 标签、`meta.priority` / `meta.sequence` | 候选缺任一则排除并报 `anomaly` |
| 路径占用 | 登记块 `locked_paths`（回退 `meta.allowed_paths`） | `DISPATCHED` 起的在途状态占锁 |
| 已认领 | `CLAIM:` 评论、登记分支、分支上的开放 PR | 即使还写着 `READY` 也只占锁、不进候选 |
| 依赖 | `meta.dependencies` | 只有对应 Issue 行是 `VERIFIED` 才算满足；已关闭的依赖按编号单独读一行上下文，但永不成为候选、永不占锁 |
| 开放 PR | `pulls?state=open` 的变更文件 | 全部计入路径占用（Draft 也算） |

优先级标签缺失时，非候选行的 `priority` / `sequence` 用 `P3` / `0` 占位：它们不参与排序，只满足快照的字段格式。

### 诊断与失败关闭

`# anomaly:` 登记差异与异常输入，`# stale:` 登记块比最新反馈旧，`# claim:` 已认领，`# manual:` 不是派发任务的 Issue（永不成为候选，列出来是为了可核对）。以下情况**整份快照被拒绝**（打印 `# error:`，退出 1），不预览半懂的状态：分页被截断（最后一页仍满）、状态不是状态机取值、候选没有锁定路径、路径或依赖非法。已关闭的依赖读不到时（例如被删除）该行缺席，由 `dispatch-preview` 报「no issue record」。

### 轮询与退出码

`poll` 重复上面的只读读取：`--rounds` 限轮数，`--stop-file` 存在即在下一轮前停下，`--state` 记录轮次与快照指纹，进程重启后从下一轮续跑并报告 `changed` / `unchanged`。重复轮次幂等：远端状态不变时行内容逐字节相同，不产生重复记录。退出码 `0` 完成、`1` 快照被拒或轮询中止、`2` 用法或本地读写错误。

`--fixtures <dir>` 用合成的 `issues.json` + `prs.json` 代替 GitHub 读取，便于离线回归。
