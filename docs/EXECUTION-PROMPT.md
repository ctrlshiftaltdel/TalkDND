# TalkDND 执行 Agent 任务指令（里程碑发版收口与仓库收敛）

> 你正在为 TalkDND 仓库执行 **Phase J0–J2 成果里程碑发版与仓库收敛任务**。当前本地分支 `feat/wave-b15-curses-battlefield-spells` 上完整汇集了 **Wave B15 + Phase J0 + Phase J1 + Phase J2**（且尚未打 `v1.22.0` tag），在合入 `main` 前需要完成：文档发版定稿、本地二进制重编、干净 Play Root 53-EU 全量复跑、分支整理与 PR/Tag 收口。
>
> 开始操作前，必先通读：[AGENTS.md](../AGENTS.md)、[docs/EXECUTION-PLAN.md](EXECUTION-PLAN.md)、[docs/PROJECT-CHARTER.md](PROJECT-CHARTER.md) 与 [docs/versioning.md](versioning.md)。

---

## 一、强约束与红线（全程不可违背）

1. **版本定调（除非所有者另有指示）**：
   - 远端最新 tag 仍为 `v1.21.0`，`Cargo.toml` 当前为 `1.22.0`。默认将 **Wave B15 + Phase J0 + Phase J1 + Phase J2** 作为完整的 **`v1.22.0`** 里程碑统一合入与发版（不再拆成空发版 + 紧接着的 `v1.23.0`）。
   - 若所有者明确要求拆分为 `v1.22.0`（J0–J1）与 `v1.23.0`（J2），须先确认再动版本号与 tag。
2. **Phase J3 严格冻结**：
   - 未经所有者显式拍板，严禁解锁或改动 SQLite Phase F3、兼职 Schema-12 D 协议派生、`#264`、`#343` 或跨平台成长提交。
3. **文件权限、规模与不变量**：
   - `tools/combat-sim/src` 下所有 `.rs` 文件保持只读（`find tools/combat-sim/src -type f -perm +0222 | wc -l` 必须为 `0`）。
   - `LetsPlay/AGENTS.md` 严守 **≤ 150 行**；所有生产 `tools/*/src/**/*.rs` 严守 **≤ 2,500 行**且零生产 `.unwrap()`；`STATE_SCHEMA_VERSION` 保持 `1`；默认战斗 AI 保持 `LegacyHeuristic`；tracked `LetsPlay/Saves/` 只保留既有基线，不得写入测试存档。
4. **文档零幻觉与诚实性门禁**：
   - 文档、`CHANGELOG.md` 与 `PROJECT-CHARTER.md` 中引用的每个法术 ID、Schema 字段、条件名、文件路径、警告数、通过测试数、53-EU 分数与 PR 编号必须对照源码/YAML/实测输出/git 逐字核对，严禁凭记忆或引用尚未创建的 PR 编号。
   - 绝不弱化、跳过或删除断言来让测试/53-EU 通过。

---

## 二、执行步骤

### Step 1 — 同步 `CHANGELOG.md`、`PLAN.md` 与 `PROJECT-CHARTER.md` 为 `v1.22.0` 完整版定稿

1. 更新 `CHANGELOG.md` 的 `## v1.22.0 — 2026-12-18` 小节（保留或补充所有已完成波次与 Phase）：
   - 在 Wave B14/B15 与 Phase J0/J1 之外，纳入 **Phase J2** 全部交付内容（`J2.1` 收尾法术波次定格为 **2014 共 145 个 / 2024 共 150 个**及正式结项、`J2.2` 战术 AI 接入 B5–B15 原语及基准复跑、`J2.3` Walkthrough v2 E2E 回归、`J2.4` 四大模块拆分与 `ConditionDef` 向后兼容收敛，以及审后关联状态清理与 AI 瞬移视线/阻挡修复）。
   - 将过时的「138/139 法术、2024 7 warning」校正为发版定稿时的真实数据（2014 **145** / 2024 **150**，`content check` 2014 **4 warning** / 2024 **6 warning**，以及实跑最新的测试通过数）。
   - 删除不存在的 PR 编号占位，按实际将建立的 PR（或仅标注已合入的 `#585`）诚实记录。
2. 同步更新 `docs/PLAN.md`（若提及 `v1.22.0` 与 J2 状态）及 `docs/PROJECT-CHARTER.md` 顶部/Decision Log 中的发布口径。

### Step 2 — 全工作区验证与 `LetsPlay/bin/` 本地二进制刷新

1. 先运行 `cargo run --package talkdnd-dev -- install-local` 重新编译并刷新本机 `LetsPlay/bin/{talkdnd,combat-sim}` 至当前分支最新源码（确认 `./LetsPlay/bin/talkdnd --version` 与 `./LetsPlay/bin/combat-sim --version` 均输出 `1.22.0`）。
2. 按序运行全部工程与内容检查命令并留存输出：
   ```bash
   find tools/combat-sim/src -type f -perm +0222 | wc -l   # 必须为 0
   wc -l LetsPlay/AGENTS.md                               # 必须 <= 150
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace --no-fail-fast
   cargo run --package talkdnd-dev -- check-leaks
   cargo run --package talkdnd-dev -- check-letsplay
   cargo run --package combat-sim -- --campaign tools/combat-sim/tests/fixtures/rulesets/real-2014.yaml content check
   cargo run --package combat-sim -- --campaign tools/combat-sim/tests/fixtures/rulesets/real-2024.yaml content check
   uv run --locked --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests
   ```
3. 核查仓库全量 `.md` 文件离线相对链接 `broken=0`，确保工作区无未清理的 `.lock`、临时测试目录或未跟踪垃圾文件。

### Step 3 — 隔离 Play Root 重跑 Post-J2 53-EU 验收并更新报告

1. 在临时干净 Play Root（禁止在包含真实/历史存档的 `LetsPlay/Saves/` 上直接跑；拷贝一份仅含 `README.md` 的干净 `Saves/` 临时目录，并拷贝最新 `LetsPlay/bin/{talkdnd,combat-sim}`、`LetsPlay/Rules` 与 `LetsPlay/AGENTS.md`）运行：
   ```bash
   TALKDND_ACCEPT_ROOT=/tmp/talkdnd-accept-v122 cargo test --package talkdnd-dev --test acceptance -- --ignored --nocapture
   ```
   （如本地具备 `TALKDND_ACCEPT_FULL_PACKS` 对应 FULL packs，一并带上并注明口径；否则明确标注 SRD 半量运行口径。）
2. 确认结果满足 `total=53, fails=0, not_run=0, S >= 90.00` 后，清理 `/tmp/talkdnd-accept-v122` 并把最新实测数据与日期写入 `docs/decisions/2026-12-18-v1-22-0-53eu-acceptance.md`（同步校正测试数/警告数与 Post-J2 覆盖说明）。

### Step 4 — 提交整理、推送建 PR、合入 `main`、打 Tag 与远端分支清理

1. 再次运行 `git status` 检查所有待提交改动，按逻辑拆分或整理为清晰的提交（不得包含版权/隐私文件或临时锁定文件）。
2. 将更新后的当前分支推送至 `origin`，创建面向 `main` 的 Pull Request 并验证 CI 全绿；在获得合入许可（或按仓库标准合并流程）合入 `main` 后：
   - 切回并更新本地 `main`，确认 `v1.22.0` section 已存在于 `CHANGELOG.md` 且与 `Cargo.toml` 一致，打并推送 `v1.22.0` tag；
   - 核对并清理远端已经完全合入 `main` 的历史陈旧分支（仅删确认已合入且不再需要的分支）。
3. 最终同步更新 `docs/EXECUTION-PLAN.md` 与 `docs/PROJECT-CHARTER.md` 的状态与 PR/tag 记录，输出完整收口报告。
