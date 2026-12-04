# ZCode GitHub 协作 P1 · 只读 GitHub 队列与临时轮询（#459）

> 任务：[#459](https://github.com/ctrlshiftaltdel/TalkDND/issues/459)。在 [#458](https://github.com/ctrlshiftaltdel/TalkDND/issues/458) 的 `dispatch-preview`（离线排序）之上，补一层**只读 GitHub 来源**：把开放 Issue、`ORCH-DISPATCH-META` / `ORCH-TASK-REGISTRY` 登记块、开放 PR 的变更文件读成同一份 TSV 快照，并允许用可停止的临时轮询反复读取。
> 结论：`talkdnd-dev dispatch-source` 能只读产出快照并把异常登记、过时反馈、已认领与手动任务分开报告；对真实仓库的一次读取与两轮轮询都按预期工作，且**没有向 GitHub 写入任何内容**。本决定**不解锁**任何自动写入、自动认领或 ZCode 自动交接；那些仍需所有者另行批准。

## 1. 决定了什么

1. **只读来源契约**：`dispatch-source` 只调用 `gh api` 的读接口（`issues?state=open`、`issues/{n}/comments`、`pulls?state=open`、`pulls/{n}/files`、依赖上下文 `issues/{n}`），不评论、不打标签、不认领、不推送、不创建分支、不启动 Agent。输出为「`#` 诊断 + TSV 记录」，可直接交给 `dispatch-preview`。
2. **信任顺序**：登记块 `ORCH-TASK-REGISTRY` 的状态优先于 `ORCH-DISPATCH-META`，两者冲突时按登记块并报 `anomaly`；opt-in 只认 `auto-dispatch` 标签或 `meta.opt_in: yes`；「已认领」（`CLAIM:` 评论、登记分支、分支上的开放 PR）压过状态标签——写着 `READY` 也只占锁、不进候选。
3. **候选与占用的区分**：`DISPATCHED` 起的在途状态占锁；开放 PR（含 Draft）的变更路径全部占锁；已关闭的依赖按编号单独读成**上下文行**，能参与依赖判定，但永不成为候选、永不占锁——否则已合并任务的陈旧登记块会永久占住路径。
4. **异常与失败关闭**：登记差异（登记 head 与开放 PR head 不一致）、过时反馈（登记块比最新评论旧）、已关闭依赖却不是 `VERIFIED`、开放 PR 无变更文件，都作为诊断明确报出；分页被截断、状态非法、候选无锁定路径、路径或依赖非法则**整份快照拒绝**（退出 1），不预览半懂的状态。
5. **临时轮询语义**：`--rounds` 限轮数、`--stop-file` 在下一轮前停下、`--state` 记录轮次与快照指纹并在重启后续跑；远端状态不变时重复轮次逐字节相同（幂等），不产生重复记录。读取失败按事实中止并报 `# error:`，不把失败轮当作成功。

## 2. 明确没有启用什么

- 没有向 GitHub 写入：不认领、不改状态、不开 PR、不发评论。
- 没有自动派发：快照只是输入，真正派发仍由 Master 按 `kit/orchestration.md` 的登记块与开放 PR 冲突检查执行。
- 没有引入 ZCode 运行时依赖：所有者已明确「zcode 只是一个 Agent，不作为必要项」，因此会话交接的四个信号（启动、续会话、重复反馈、进程退出恢复）以**隔离的合成输入**验证，不声称做过真实 ZCode 交接。
- 没有决定常驻轮询的身份、隔离方式与 GitHub 写入权限——这些仍需所有者另行明确，属于后续预算。

## 3. 证据（同 head 复核）

| 项 | 取值 |
|---|---|
| 代码 | `tools/talkdnd-dev/src/dispatch_source.rs`（新增）、`src/lib.rs` / `src/main.rs`（接线）、`tools/talkdnd-dev/README.md`（输入约定） |
| 单元测试 | `cargo test --package talkdnd-dev --lib`：61 通过 / 0 失败，其中 `dispatch_source::tests` 18 条 |
| 真实只读读取 | `dispatch-source collect --repo ctrlshiftaltdel/TalkDND --slots 2`：19→21 个开放 Issue、3 个开放 PR、8 个派发任务、1 个候选；报告了 #335 登记 head 与 PR #419 head 不一致、PR #419 仍为 Draft、4 条已认领、13 条手动任务 |
| 临时轮询 | `poll --rounds 2 --interval-secs 2 --state <仓库外>`：轮次 1→2，指纹相同（`unchanged`）；第二次续跑输出 `resumed: 2 round(s)` 并从第 3 轮继续 |
| 失败路径 | 一次轮询在第二轮遇到 `TLS handshake timeout`，工具打印 `# error:` 并以退出码 1 中止，未把该轮计为成功 |
| 交叉验证 | 现场快照独立复现了人工判断：P0 #461 因 `docs/PROJECT-CHARTER.md` 与 #335 的锁、PR #419 相交而被跳过 |

## 4. 已知限制

- **只读一行不带状态机外的事实**：依赖满足只认 `VERIFIED`，而登记块由人维护；登记块落后（例如已关闭却仍写 `PR_OPEN`）会被报为异常而不是自动纠正——纠正仍属 Master 职责。
- **`gh` 是外部依赖**：读取需要已登录的 `gh`，且每次轮询的请求数约为「1 + 派发任务数 + 1 + 开放 PR 数 + 依赖上下文数」；仓库变大或开放 PR 变多时轮询成本线性上升。
- **测试环境**：本任务的单元测试与只读实测在 Windows 开发机执行；`.local/test-hosts.md` 的 Windows 指定服务器仍为未登记状态（该规则正由 #461 固化）。若所有者要求全部非 CI 测试只在已登记服务器上执行，需先登记 Windows 再重跑，本报告的实测证据按当时的登记状态有效。
- **没有覆盖**：Windows/macOS 的实机只读实测、多进程并发轮询、GitHub API 限流下的退避策略。

## 5. 回退

独立 revert 本 PR 即可：新增命令与接线都包含在同一 PR 内，快照与轮询不产生外部副作用（除只读 API 调用外不写任何远端状态），本地状态文件写在仓库外且可丢弃。
