# docs/PROJECT.md — Per-Project Configuration

> 这是 TalkDND 的项目适配层。通用规则留在 `AGENTS.md` 与 `kit/orchestration.md`，不要把本项目的路径和测试命令写进那些文件。

## 项目身份

- 项目名称：`TalkDND`
- 一句话目标：让 AI DM 按玩家自备的 D&D 规则书主持冒险，并用 combat-sim 结算战斗；当前交付是 `LetsPlay/` 本地 CLI，已确认方向是独立的、手机优先的 Web RPG（[#351](https://github.com/ctrlshiftaltdel/TalkDND/issues/351)）；受版权保护的书和冒险、以及个人存档，永不进入仓库或公开记录。
- 现有项目 / 新项目：`现有项目`
- 本地主分支：`main`
- 语言 / 框架 / 运行方式：项目自己的程序、工具和脚本一律用 Rust（`tools/combat-sim` 战斗引擎，`tools/talkdnd` 游玩助手（开局摘要、建卡、同伴、存档点），`tools/talkdnd-dev` 开发工具）与 Markdown/YAML 规则数据。玩家在 `LetsPlay/` 里开局。**TECH STACK** 的接受例外只有下面三项，不得再扩大：
  - 作为本项目一部分维护的 AgentOrch Python 套件（只用标准库，经 `uv run --no-project` 运行）：`scripts/` 与 `tests/` 下的套件脚本和测试，包括 `orchestrator.py`、`validate_kit.py`、`check_drift.py`、`check_scope.py`、`report_metrics.py`、`run_delivery_scenarios.py`、`scripts/architecture/`、`scripts/self_improvement/`、`scripts/update_agentorch/`；
  - CI YAML（`.github/workflows/`，含其中的 shell 步骤）；
  - `LetsPlay/tools/pdf2md/`：游玩所需的 Python PDF → Markdown 转换工具。
  所有 Python 一律经 uv 运行（`uv sync` / `uv run`），不用裸 `pip`、`venv` 或 `python3`。套件文档里出现的裸 `python` 在本仓库一律按 `uv run --no-project python` 执行。
- 重要设计 / 需求文件：项目章程是 `docs/PROJECT-CHARTER.md`（决策记录与活章程）；设计目标是 `docs/PLAN.md`。套件入口（`kit/orchestration.md`）判断「章程缺失」时只看 `docs/PROJECT-CHARTER.md`：文件存在且没有占位符，即章程已建立。玩家说明是 `LetsPlay/README.md`；DM 手册是 `LetsPlay/AGENTS.md`（核心，≤150 行，开头是玩家指令表）与按需读的 `LetsPlay/docs/*.md`；引擎说明是 `tools/combat-sim/README.md` 与 `tools/combat-sim/docs/`。根目录 `README.md` 只给开发者。章程与 `docs/PLAN.md` 同时记录 #351 已确认的独立 Web 游玩、专用 DM Harness 与可配置多模型方向，以及仍待所有者决定的技术栈、部署认证、事务/事件权威、建议数量与版本编号。

## 范围与安全

- 允许改动路径：根目录 `Cargo.toml` 与 `Cargo.lock`（Cargo Workspace 计划，见 #369）、`tools/advancement-lock/`、`tools/combat-sim/`、`tools/talkdnd/`、`tools/talkdnd-dev/`、`LetsPlay/Rules/combat/`、`LetsPlay/Rules/rulings*.md`、`LetsPlay/AGENTS.md`、`LetsPlay/docs/`、根目录与各目录 `README.md`、`CHANGELOG.md`、`docs/PROJECT-CHARTER.md`、`docs/PROJECT.md`、`docs/PLAN.md`、`docs/versioning.md`、`docs/decisions/`、`docs/ADVANCEMENT-*.md`、`AGENTS.md`、`kit/`、`editions/`、`templates/`、`scripts/`、`tests/`、`VERSION.md`、`LICENSE.md`、`NOTICE`、`MANIFEST.json`、`.github/`。具体任务可以再收窄。套件文件（含 `scripts/` 与 `tests/` 下的 Python）已并入本项目，可按任务修改；修改后要在同一 PR 说明本地差异。
- 永远禁止改动路径 / 文件：受版权保护的规则书与冒险书（`LetsPlay/Rules/2014/` 与 `LetsPlay/Rules/2024/` 除 `README.md` 外，`LetsPlay/Adventures/` 除 `README.md` 外，以及任何版权文本或其改编数据）；`LetsPlay/Saves/` 除 `README.md` 外；`**/dm-secrets.md`；`LetsPlay/Rules/combat/local/`；`LetsPlay/Rules/combat/2024/monsters/scarecrow.yaml`。
- 秘密与隐私文件模式：`.local/`（除 `README.md`）、`**/dm-secrets.md`、`LetsPlay/Saves/`（除 `README.md`）、GitHub 凭据、玩家规则书与冒险书文本。
- 非 CI 测试环境：GitHub CI 之外的服务器侧测试只在项目所有者指定的 Linux 测试服务器上执行；Windows / macOS 只在 GitHub CI 里测，不安排服务器侧测试。该服务器的名称、地址、连接方式与本地私有路径只写在**不入库**的 `.local/`（例如 `.local/test-hosts.md`），严禁写入 Issue、PR、审查评论、提交信息、CI 日志或任何已跟踪文件；公开记录只写系统版本、架构、产品版本、真实命令与退出码。`.local/` 缺少某平台登记时，Master 必须先询问所有者、把答案登记到 `.local/`，然后才能安排该平台的非 CI 服务器测试（2026-12-04 章程 Decision Log）。
- 指定 Linux 测试服务器的两项运行前提：必须以**非特权用户**运行测试——`talkdnd --lib` 的迁移用例用 `chmod 0o555` 注入写入失败，以 root 运行会绕过权限检查、得到假失败；`TMPDIR` 必须落在**本地 ext4**——`advancement_phase1_e2e` 的失败注入用例依赖 #344 准入，tmpfs 的默认 `/tmp` 会被拒绝，同样得到假失败。不满足前提的运行结果不作为验收证据。
- 破坏性操作和迁移政策：禁止改写 Git 历史、禁止强推。已有检出里的未跟踪本地书和存档用 `cargo run --package talkdnd-dev -- migrate-layout`（默认 dry-run；真正移动时运行 `cargo run --package talkdnd-dev -- migrate-layout --apply`），不得覆盖已有文件。主持游戏写入 `LetsPlay/Saves/` 豁免开发流程，但那些文件仍然不得提交。
- 新依赖政策：新增依赖（Rust crate、Python 第三方包、GitHub Action 以外的外部服务）必须先得到人工批准。`tools/talkdnd-dev` 只用 Rust 标准库。AgentOrch 套件保持上游 Python 标准库，不得改写为第三方依赖。
- 需要人工批准的变化：创建或删除 GitHub 仓库；改写历史或强推；新增依赖；规则版本语义变化（`ruleset` 分层、2014/2024 行为差异）；修改 `MANIFEST.json` 基线或重新生成清单。「合并到 `main`」不再是逐单人工批准项：通过 G1–G6 的常规 PR 由 Master 审查后决定并执行合并（2026-11-28 所有者决定，见 `docs/PROJECT-CHARTER.md` Decision Log）；方向未决、权限/安全边界变化、不可逆动作等仍按既有决策门与 AGENTS.md 第 5 节处理。
- 游玩目录自洽：玩游戏需要的一切都在 `LetsPlay/`。根目录只放开发内容（源码、开发文档、CI、套件）。玩家运行的程序是不入库的 `LetsPlay/bin/combat-sim` 与 `LetsPlay/bin/talkdnd`（Windows 加 `.exe`）。`LetsPlay/` 里不得有指向目录外的启动脚本。`cargo run --package talkdnd-dev -- check-letsplay` 会在跟踪的玩法文本（md、yaml、cmd、sh）引用了离开 `LetsPlay/` 的路径时失败。存档清单里从 `Saves/<存档>/combat/` 数起的 `../../../Rules` 仍在 `LetsPlay/` 内，必须通过。
- combat-sim 源码只读约定：修改 `tools/combat-sim/src` 下的文件之前先 `chmod u+w`，改完并验证之后 `chmod a-w`。`src` 没有变化时运行 `cargo run --package talkdnd-dev -- fetch-binary`（需要已登录的 `gh`），不要在本机编译。只有 `src` 变化时才运行 `cargo run --package talkdnd-dev -- install-local`。
- **PRIVACY RULE**: never put save contents, DM secrets, or copyrighted text into Issues, PRs, commit messages or CI logs.
- **LIVING CHARTER**: Master 必须在同一 PR 内更新 `docs/PROJECT-CHARTER.md`（Decision Log 与每一个受影响章节），只要该任务改变了范围、目标、技术栈、规则支持或一项用户决定。审查者在合并门核对这一点。缺了这次更新，审查不通过，PR 不得合并。

## panic 与 unsafe 边界

两个玩家二进制与未来的 Web Server 二进制在「一次 panic 影响到谁」上完全不同，因此 panic 策略必须分开评估，不能沿用同一个结论：

| 维度 | `combat-sim` / `talkdnd`（CLI） | 未来 Web Server（#351） |
|------|-------------------------------|--------------------------|
| 进程生命周期 | 一次命令一个进程，退出即结束 | 一个长期进程承载多个会话 / 房间 |
| 一次 panic 的影响面 | 只中断当前这条命令，玩家重跑即恢复 | 终止整个进程，同时打断所有在线会话 |
| 恢复手段 | 重新执行命令 | 需要请求级隔离 + 进程重启 / supervisor |
| `panic = abort` | 可行：省体积、免 unwind 表，也是当前 workspace release profile 的取值 | 不可行：`abort` 下无法 `catch_unwind`，一次坏输入就是全服掉线 |
| 当前状态 | 现状，行为不变 | 尚无二进制；策略未决 |

- 现状取自根 `Cargo.toml` 的 `[profile.release]`：`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`。Cargo profile 是 workspace 级配置，**不能按二进制分别设置**，所以「CLI 继续 `abort`、服务端用 `unwind`」不能只靠现有 profile 表达；可选路线（独立 profile / 独立构建目标 / 服务端单独的错误隔离层）都还没有验证，属于待评估项。
- `unsafe` 边界：`combat-sim` 与 `advancement-lock` 用 `#![forbid(unsafe_code)]` 锁死；`talkdnd` 用 `#![deny(unsafe_code)]`，唯一例外是私有平台适配层 `advancement_backup_metadata/platform.rs`（自行 `#![allow(unsafe_code)]`，每个 `unsafe` 块附 `SAFETY:` 说明）。新增 `unsafe` 必须显式打开例外并说明理由，不能悄悄出现。
- `unwrap` 边界：`combat-sim` 与 `advancement-lock` 的非测试代码启用 `clippy::unwrap_used` 拒绝；可证明不变量允许带说明的 `expect`。
- **本段只记录比较与现状，不代表任何策略决定**。服务端 panic 策略、是否引入新 profile、以及是否改变安全模型，均由项目所有者决定，决定后按 **LIVING CHARTER** 写入 `docs/PROJECT-CHARTER.md` 的 Decision Log 与受影响章节。

## 验证命令

下列命令已在接入时于本机执行。合并前和合并后都要重跑「合并后必须执行」里的命令。

- 快速测试：`uv run --no-project python scripts/validate_kit.py --project-ready`、`cargo run --package talkdnd-dev -- check-leaks` 与 `cargo run --package talkdnd-dev -- check-letsplay`
- 完整回归：`cargo test --workspace`（根 `Cargo.toml` 的四个 crate：`advancement-lock`、`combat-sim`、`talkdnd`、`talkdnd-dev`）
- 静态检查 / 类型检查：`uv run --no-project python -m compileall -q scripts tests`（零依赖语法检查）
- 构建 / 打包：`src` 未改时运行 `cargo run --package talkdnd-dev -- fetch-binary`。它用 `gh run list` / `gh run download` 取 `main` 上最近一次成功的 `build-artifacts` 制品 `combat-sim-<target>` 与 `talkdnd-<target>`（制品根上就是二进制），安装到 `LetsPlay/bin/combat-sim`、`LetsPlay/bin/talkdnd`（Windows 加 `.exe`），并在 unix 上加上可执行位。`--dry-run` 只打印命令。`--target` 可选 `x86_64-unknown-linux-gnu`、`x86_64-pc-windows-msvc`、`aarch64-apple-darwin`。`src` 改了才运行 `cargo run --package talkdnd-dev -- install-local`：它在根 Workspace 分别执行 `cargo build --release --package combat-sim` 与 `--package talkdnd`，二进制在根 `target/release/`，再把两个程序（Windows 加 `.exe`）复制到 `LetsPlay/bin/`。`--dry-run` 只打印命令。装好的文件只留在本机，不要提交。
- GitHub：`.github/workflows/ci.yml` 在 push 与 pull request 上跑 `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 的 ubuntu / windows / macos-15 矩阵、根 `cargo deny check`（覆盖四个 crate）、2014 与 2024 的 `content check`（只读仓库里的 `LetsPlay/Rules/combat`）、`validate_kit.py --project-ready`、完整套件 unittest、`compileall`、`check-leaks`、`check-letsplay`、yamllint 和离线相对链接检查。`main` 上的 `.github/workflows/build-artifacts.yml` 从根 `target/<target>/release/` 上传三个平台的 release 二进制，制品根上就是该文件，解压到 `LetsPlay/bin/`。标签发布仍走 `.github/workflows/release.yml`，压缩包根上同样只有该二进制。
- 发布与版本号：版本号规则见 `docs/versioning.md`（补丁 0.0.x = 小修复；次版本 0.x.0 = 增删功能或较大改动、存档结构变化；主版本 x.0.0 只用于大版本；每段是整数，0.9 之后是 0.10）。每次发布前先在 `CHANGELOG.md` 顶部写该版本的中文小节（新功能 / 变更 / 修复 / 更新说明·迁移 / 已知限制）；`release.yml` 用 `talkdnd-dev release-notes <tag>` 从中生成 GitHub Release 说明，缺小节就失败。版本号只写在根 `Cargo.toml` 的 `[workspace.package] version`，四个 crate 继承同一个值，且与 tag 一致。
- 手工 / UI 冒烟检查：程序已在 `LetsPlay/bin/` 时，于任意工作目录运行 `LetsPlay/bin/combat-sim roll 1d20+5 --dc 15`（Windows 为 `LetsPlay\bin\combat-sim.exe`）
- 套件测试：`uv run --no-project python -m unittest discover -s tests`
- pdf2md 测试：`uv run --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests`
- 合并后必须执行：`cargo test --workspace`；`uv run --no-project python scripts/validate_kit.py --project-ready`；`uv run --no-project python -m unittest discover -s tests`；`cargo run --package talkdnd-dev -- check-leaks`；`cargo run --package talkdnd-dev -- check-letsplay`
- 非 CI 服务器测试：只在所有者指定的 Linux 测试服务器上运行，并按「范围与安全」的两项前提（非 root、本地 ext4 `TMPDIR`）执行；主机信息只从本地 `.local/` 读取，记录只写通用环境、真实命令与退出码。Windows / macOS 不安排服务器侧测试。

`tools/combat-sim/tests/real_content.rs` 在 `LetsPlay/Saves/2026-10-19-01/combat/campaign.yaml` 不存在时跳过并打印说明。CI 没有版权书，也没有存档。

## 运行配置

本项目的底座以本文件为准，不以 `scripts/orchestrator.py` 的内置缺省为准。

- `edition`：`github`
- 活跃底座是 `github`：任务单在 GitHub Issue，证据在 PR 与 CI。3.0.0 只分发 GitHub 底座。`init-plan` 保留现有 `docs/PLAN.md`，不创建 SQLite 任务库。本次继续使用现有 GitHub 交付流程，批次交付的实际启用另行决定。
- 并发策略：按机器余量动态决定，不设固定上限。同一 worktree 同一时刻只允许一个测试进程。
- 本地私有目录：`.local/`（`.env`、机器信息）。永不入库。

## 本地工作流

- 分支命名：`task/<ID>-<name>`
- Worktree 根目录：`.worktrees/`
- 工作目录要求：一个执行实例一个 Worktree；不共享可写工作区。
- 审查修复轮次：本项目（`edition: github`）的 GitHub 工作流**不设固定轮数上限**。续派口径以 `AGENTS.md` §6 为准（四项条件：具体缺口、明确范围、可行修复、可复验）；其中「具体缺口」须同时记录未通过的门（G1–G6）与受影响的 AC，纯门禁问题没有对应 AC 时写明 AC 不适用及理由。轮次仅用于追踪；重复无进展、没有可行下一步、缺少外部输入时按事实 `BLOCKED` 或拆分，方向未决时进入 `NEEDS_HUMAN_DECISION`。这是 TalkDND 对 AgentOrch 通用默认（默认最多 3 轮，见 `kit/orchestration.md`）的项目级覆盖，只作用于本项目的 GitHub 工作流。
- 本地证据保留方式：github 底座的证据在 Issue、PR 与 CI 日志中，并遵守上面的 PRIVACY RULE。`.orchestration/` 不入库。
- 备份策略：以 Git 历史与 GitHub 上的 Issue/PR 为准。不把存档、DM 秘密或版权文本复制进备份或日志。

## 新项目启动产物

本仓库是现有项目。播放布局在 `LetsPlay/`，开发契约在根目录。项目章程是已填写的 `docs/PROJECT-CHARTER.md`；设计目标是 `docs/PLAN.md`。两者都随项目演进：维护规则见上面的 **LIVING CHARTER**。套件入口（`kit/orchestration.md`）的章程查找以 `docs/PROJECT-CHARTER.md` 为准。

任务状态只在 GitHub Issues；本仓库**不建立** `docs/implementation-plan.md` 或其它第二套任务清单。阶段计划只在未来确有需要时由 Master 明确决定，并必须把状态留给 Issue 载体，不得双写。`templates/implementation-plan.md` 只是套件模板，不是本项目的计划文件。

## AgentOrch 本地差异

本树是 **AgentOrch 3.0.0（Format 1.7）**，采用官方 `AgentOrch-3.0.0.zip` 的 131 个必需文件与官方 `MANIFEST.json` 基线。本树保留以下项目差异：

- `scripts/validate_kit.py`：文档扫描跳过本地玩家书籍与存档（保留其 README）、pdf2md 输出、worktree、构建产物和本地缓存。跟踪文档的真实断链仍会报告。
- `tests/test_validate_kit.py`：保留本地书籍和生成目录的回归测试，沿用 3.0.0 的跨平台统一诊断路径。
- `AGENTS.md`：保留 TalkDND 第 8 节、顶部 PLAY 提示、章程路径和项目所有者确定的审查规则。

预期 `check_drift.py .` 报告 **3 个 modified 文件**（`AGENTS.md`、`scripts/validate_kit.py`、`tests/test_validate_kit.py`）与 **2 个 project-profile 文件**（`docs/PROJECT.md`、`docs/PLAN.md`）。这是公开、可解释的漂移，不是失败。**不要**用本树重新生成 `MANIFEST.json`：那会把本地修改记成上游基线。后续更新先运行 `uv run --no-project python -m scripts.update_agentorch.entry --project . --request "更新 AgentOrch" --mode PLAN`；出现 `THREE_WAY_CONFLICT` 时停下交人工决定，不得自动覆盖。

本树未内置上游仓库专用的 `docs/README.md`、`docs/charter.md`、`docs/upgrade.md`、`docs/drift.md`、`docs/metrics.md`、`docs/design/resource-locks.md`、`docs/testing/delivery-regression-scenarios.md`、`docs/self-improvement/*`。需要时：自我完善读 `templates/self-improvement/README.md`；资源锁语义读 `kit/orchestration.md` 第 3.3 节与 `templates/` 下的说明；更新安全语义以 `templates/self-improvement/README.md` 和引擎报告为准。`github` 底座不使用本地资源锁，资源占用只以 Issue 登记块协作记录。
