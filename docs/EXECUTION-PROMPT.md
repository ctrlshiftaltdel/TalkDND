# TalkDND 稳态维护指令说明（`v1.23.0` 起生效）

> Phase J0–J2（`v1.22.0`，PR `#586`）与 Phase K0–K2（`v1.23.0`，PR `#587`、`PR #588`）已全部交付结项。仓库现已进入**低债稳态维护期**；当前基线、红线门禁与验证命令详见 [EXECUTION-PLAN.md](EXECUTION-PLAN.md)。

## 稳态维护默认原则

1. **只按真实跑团反馈或明确缺陷需求立项**：严禁重开批量结构化法术波次（2014: 145 / 2024: 150 保持封板）；探索、召唤、变形与大型幻术继续由 `spell_catalog` + DM `M3` 裁定。
2. **既有运行与兼容性边界**：`STATE_SCHEMA_VERSION` 保持 `1`，主存档 schema 保持 `10`（受准入 Linux ext4 保持 `11`）；默认战斗 AI 保持 `Search`（保留 `--ai utility|legacy` 与 `Search → Utility → LegacyHeuristic` 自动回退）；`LetsPlay/AGENTS.md` ≤ `150` 行；`tools/combat-sim/src` 维持全部只读；零生产 `.unwrap()`；零新增未批第三方 crate；严禁污染 `LetsPlay/Saves/` 或泄露本地规则书/FULL pack。
3. **Phase J3 冻结边界**：未经项目所有者单独决策，继续冻结 SQLite Phase F3、兼职 Schema-12 D 协议派生、跨平台受保护成长提交（Windows/macOS）、`#264` checkpoint 锁竞争根因调查与 `#343` macOS `worker.lock` 调查。
4. **任何后续功能 PR 均须走特性分支 + CI 全绿合入**：严格遵守 [EXECUTION-PLAN.md](EXECUTION-PLAN.md) §二「四件套 + 文档零幻觉」门禁与 §四全量验证命令，不得直接向 `main` 裸推提交。
