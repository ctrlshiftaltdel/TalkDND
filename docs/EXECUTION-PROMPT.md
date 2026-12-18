# TalkDND 执行 Agent 任务指令（Phase K2.4：`v1.23.0` 里程碑发版、53-EU 复跑与稳态收口）

> 你正在为 TalkDND 仓库执行 **Phase K2.4：`v1.23.0` 里程碑发版、本地二进制刷新、隔离 53-EU 验收复跑与低债稳态维护收口**（承接 PR `#587` Phase K0–K2.2 与 `K2.3` 默认战斗 AI 切换为 `Search`）。开始修改前，请通读：[AGENTS.md](../AGENTS.md)、[EXECUTION-PLAN.md](EXECUTION-PLAN.md)、[PROJECT-CHARTER.md](PROJECT-CHARTER.md)、[versioning.md](versioning.md)、[CHANGELOG.md](../CHANGELOG.md)、[2026-12-18-phase-k1-tactical-ai-benchmark.md](decisions/2026-12-18-phase-k1-tactical-ai-benchmark.md) 与 [2026-12-18-v1-22-0-53eu-acceptance.md](decisions/2026-12-18-v1-22-0-53eu-acceptance.md)。

---

## 一、强约束与红线

1. **纯发布与治理范围**：严禁改动战斗引擎、AI 策略源码或法术/条件 YAML（`2014: 145 / 2024: 150` 保持封板）；默认 AI 保持 `Search`（保留 `--ai utility|legacy` 与自动回退）；Phase J3 继续冻结。
2. **工作流与不变量**：从合入 `K2.3` 后的最新 `main` 建发布分支 `release/v1.23.0-phase-k`，经 PR CI 全绿合入 `main` 后再打 `v1.23.0` tag；`tools/combat-sim/src` 维持 `0` 可写文件；`LetsPlay/AGENTS.md` ≤ `150` 行；`STATE_SCHEMA_VERSION` = `1`，主存档 schema = `10`（Linux ext4 `11`）；严禁污染 `LetsPlay/Saves/` 或泄露本地规则书/FULL pack 路径与正文；不改 `acceptance_53eu` 53 条评分口径。

---

## 二、执行步骤

1. **版本同步与治理文档**：从最新 `main` 切出 `release/v1.23.0-phase-k`，将根 [Cargo.toml](../Cargo.toml) 升至 `1.23.0` 并运行 `cargo check --workspace` 更新 `Cargo.lock`；在 [CHANGELOG.md](../CHANGELOG.md) 顶部按五段式撰写 `## v1.23.0 — <当日日期>`（涵盖 PR `#587` 与 `K2.3` PR 号），并用 `cargo run --package talkdnd-dev -- release-notes v1.23.0` 校验；同步 [AGENTS.md](../AGENTS.md)、[PLAN.md](PLAN.md)、[PROJECT-CHARTER.md](PROJECT-CHARTER.md)、[EXECUTION-PLAN.md](EXECUTION-PLAN.md) 与本文件收口状态。
2. **刷新本地二进制并执行隔离 53-EU 复跑**：运行 `cargo run --package talkdnd-dev -- install-local`（验证 `./LetsPlay/bin/{talkdnd,combat-sim} --version` 均为 `1.23.0`）；在隔离临时 Clean Play Root 运行 `acceptance_53eu`（传入本地 FULL packs 目录以验证 `A9-04`，严禁写入真实路径/包内容到日志/提交；确认 `total=53, fails=0, not_run=0, S >= 90.00` 后立即删除临时目录），并归档 `docs/decisions/<当日日期>-v1-23-0-53eu-acceptance.md` 且回填测试总数与 53-EU 成绩。
3. **全量验证、合入、打标与 Release 核验**：跑通全部工作区验证命令（`fmt`、`clippy`、`cargo test --workspace --no-fail-fast`、`check-leaks`、`check-letsplay`、`release-notes v1.23.0`、双版 `content check`、`pdf2md pytest`、离线 `.md` 链接 `broken=0`），提交并经 PR CI 全绿合入 `main`，删除发布分支，在 `main` 推送 `v1.23.0` tag 并核验三平台 `.github/workflows/release.yml` 产物完整无误后转入低债稳态维护期。
