# TalkDND 稳态维护基线（`v1.26.2` · 正式进入稳定维护期）

> **定位声明**：TalkDND 核心功能与 Phase J–L 主线目标已全部达成并完成 `v1.26.2` 稳态维护封板。自本基线起，仓库正式进入**只修 Bug 的稳定维护期**：不再主动开启新 Feature Phase，所有变更严格服从 [AGENTS.md](../AGENTS.md)、[PROJECT-CHARTER.md](PROJECT-CHARTER.md) 与 [versioning.md](versioning.md)。

---

## 一、当前稳态基线（`v1.26.2`）

- **版本与架构不变式**：
  - 工作区四 crate（`advancement-lock`、`combat-sim`、`talkdnd`、`talkdnd-dev`）版本同步为 **`1.26.2`**。
  - `STATE_SCHEMA_VERSION = 1`；主存档 schema 保持 **`10`**（已验证本地 Linux ext4 成长协议存档保持 **`11`**）；`CharFile.version` 单职业 `1` / 兼职 `2`。
  - 默认战斗 AI 为有界 `search`（`Search → Utility → LegacyHeuristic` 自动回退，保留 `--ai utility|legacy` 显式选项）。
  - 结构化法术批量波次已封板（手写法术计数：**2014: 145 / 2024: 150**）。
- **本轮实测验证基线（2026-12-20）**：
  - `cargo test --workspace --no-fail-fast`：**2,166 passed / 0 failed / 11 ignored**（139 suites）。
  - `uv run --locked --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests`：**110 passed**。
  - 双版 `combat-sim content check`：**2014: 0 error(s), 4 warning(s)**；**2024: 0 error(s), 6 warning(s)**。
  - 隔离 Clean-Root 53-EU 验收复跑（含 `A9-04` 解锁 FULL pack）：**`total=53, fails=0, not_run=0, S=95.4738`**（见 [2026-12-20-v1-26-2-53eu-acceptance.md](decisions/2026-12-20-v1-26-2-53eu-acceptance.md)）。
  - 卫生门禁：`tools/combat-sim/src` 可写文件数 `0`；[LetsPlay/AGENTS.md](../LetsPlay/AGENTS.md) 保持 `150` 行；`check-leaks`、`check-letsplay`、`cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings` 与离线 Markdown 相对链接检查（`broken=0`）全过。

---

## 二、稳态维护准则

1. **只响应真实维护需求**：仅处理真实跑团缺陷修复、隐私/防剧透回归、安全与依赖维护、以及文档漂移修正；不主动开启新 Feature Phase，不新增 CLI 子命令或第三方 crate 依赖（除非经所有者显式批准）。
2. **所有者批准的维护例外（授权数字资产内置计划 · 方案 A）**：依据 [BUNDLED-ASSETS-PLAN.md](BUNDLED-ASSETS-PLAN.md) 与 [PROJECT-CHARTER.md](PROJECT-CHARTER.md)（2026-12-23 决策），允许在稳态维护期按分阶段交付推进授权数字资产内置与精简计划：
   - 制作端（`LetsPlay/tools/pdf2md/`）补齐解析/提图修复、发行模式严格门禁与离线白名单出包；
   - 客户端新增 `talkdnd asset`（`list` / `install` / `verify` / `uninstall`）与标准库实现 `talkdnd-dev verify-bundle`，待 Phase 2 验收通过后按 [versioning.md](versioning.md) 以次版本同步四 crate 发版；
   - 主 Release 仅保留程序、SRD、游玩骨架与 `LetsPlay/assets-lock.json`（已移除本地 FULL pack 附带步骤）；新增下载/解压 crate 须先经所有者审批。
   - **不变式不放宽**：资产安装状态独立存放于 `LetsPlay/.talkdnd/assets/`，不改写 `Saves/`；下节全部冻结边界继续严格保持不动。
3. **核心红线不得违背**：
   - 严守 [LetsPlay/](../LetsPlay/README.md) 自包含（不引用仓外路径）与 [LetsPlay/AGENTS.md](../LetsPlay/AGENTS.md) `<= 150` 行上限。
   - 严守隐私与版权边界：绝不提交本地规则书、FULL pack、个人存档或 `dm-secrets.md`。
   - `tools/combat-sim/src` 维持只读属性（编辑前 `chmod u+w`，验证后恢复 `chmod a-w`）。
   - 绝不弱化、跳过或删除测试断言；写入文档的 SHA、测试数与验收分值必须来自真实命令输出。
4. **补丁发版流程**：每次缺陷修复通过 PR 合入 `main` 且三平台 CI 全绿；需发布补丁版本（`v1.26.x`）时同步根 `Cargo.toml` / `Cargo.lock`、`CHANGELOG.md` 与治理文档，完成隔离 53-EU 复跑后在 `main` 打标签推送触发 `.github/workflows/release.yml`。

---

## 三、冻结边界（未经所有者显式拍板不得解锁）

1. **Phase J3 继续严格冻结**：
   - SQLite Phase F3 主库切换（当前 YAML/Markdown 仍为权威主源，`save.db` 为可重建影子索引）。
   - 兼职 Schema-12 D 协议派生（兼职角色继续走 `talkdnd level-up` 与 `CharFile.version = 2`）。
   - Windows / macOS 模拟 POSIX ext4 受保护成长提交（继续沿用 M3.5 审计手改）。
   - 既有冻结跟踪项 `#264`、`#343`。
2. **Phase L3.6 跨平台轻量成长提交 RFC 保持只读留档**：[2026-12-19-cross-platform-advancement-rfc.md](decisions/2026-12-19-cross-platform-advancement-rfc.md) 在稳态维护期暂缓实施，未经所有者拍板不改写其技术决策边界。
3. **结构化法术批量波次保持封板**：维持 `2014: 145 / 2024: 150`，仅按需修补真实跑团缺陷，不重开批量波次。

---

## 四、历史归档索引

- Phase L（`v1.24.0`–`v1.26.0`）执行规划：[archive/V1.24-V1.26-PHASE-L-EXECUTION-PLAN.md](archive/V1.24-V1.26-PHASE-L-EXECUTION-PLAN.md)
- Phase J–K（`v1.22.0`–`v1.23.0`）执行规划：[archive/V1.22-V1.23-EXECUTION-PLAN.md](archive/V1.22-V1.23-EXECUTION-PLAN.md)
- Phase H（`v1.13.0`–`v1.14.0`）执行规划：[archive/POST-V1.12-EXECUTION-PLAN.md](archive/POST-V1.12-EXECUTION-PLAN.md)
- Phase A–G（`v1.9.1`–`v1.12.0`）路线图：[archive/POST-V1.9-ROADMAP.md](archive/POST-V1.9-ROADMAP.md)
- 全部历史归档总索引：[archive/README.md](archive/README.md)
