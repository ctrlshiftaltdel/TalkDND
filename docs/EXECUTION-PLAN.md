# TalkDND 当前稳态维护基线（`v1.26.1` · Phase L 已结项）

> **定位声明**：Phase L0–L3（`v1.24.0`–`v1.26.0`，PR `#590`–`#601`）及两轮审查问题修复补丁 `v1.26.1`（PR `#602` / `ec468d5`）已全部交付结项，完整 Phase L 执行规划已归档至 [archive/V1.24-V1.26-PHASE-L-EXECUTION-PLAN.md](archive/V1.24-V1.26-PHASE-L-EXECUTION-PLAN.md)。本文件作为现行稳态维护基线与待拍板事项索引，所有工作继续严格服从 [AGENTS.md](../AGENTS.md) 与 [PROJECT-CHARTER.md](PROJECT-CHARTER.md)。

## 一、已交付里程碑序列

| 阶段 | 版本 | 核心交付 | 归档与记录 |
| --- | --- | --- | --- |
| Phase J0–J2 | `v1.22.0` | 结构化法术批量波次封板（2014: 145 / 2024: 150）、引擎加固与静态校验收口 | [archive/V1.22-V1.23-EXECUTION-PLAN.md](archive/V1.22-V1.23-EXECUTION-PLAN.md) |
| Phase K0–K2 | `v1.23.0` | 战术 AI 升级与默认 `Search` AI、模块预防性拆分、双版 CLI 联动回归 | [archive/V1.22-V1.23-EXECUTION-PLAN.md](archive/V1.22-V1.23-EXECUTION-PLAN.md)、[2026-12-19-v1-23-0-53eu-acceptance.md](decisions/2026-12-19-v1-23-0-53eu-acceptance.md) |
| Phase L0–L3 | `v1.24.0`–`v1.26.0` | 战争迷雾战棋地图、`step-ai`/`batch`/`turn-brief`、标准动作 CLI、职业/专长/怪物生态机械化、`balance`、堡垒/宝藏/卷轴、变形/召唤/骑乘/水下、探索/追逐/技能挑战、感官与导演简报、跨平台轻量成长 RFC | [archive/V1.24-V1.26-PHASE-L-EXECUTION-PLAN.md](archive/V1.24-V1.26-PHASE-L-EXECUTION-PLAN.md) |
| 审后修复补丁 | `v1.26.1` | PR `#602`（`ec468d5`）：检查点扫描与回滚、玩家信息隔离、法术/先攻负重、`balance` 敌方胜率风险分级、受控坐骑边界、导航迷航强行军 DC、关系日志脱敏、显式 `--rules` 透传与文档校准 | [CHANGELOG.md](../CHANGELOG.md)、[2026-12-19-v1-26-1-53eu-acceptance.md](decisions/2026-12-19-v1-26-1-53eu-acceptance.md) |

## 二、实测验收基线（`v1.26.1`）

- **隔离 Clean-Root 53-EU 验收**：`total=53, fails=0, not_run=0, S=95.4738`（含本地 FULL 包验证 `A9-04`，见 [2026-12-19-v1-26-1-53eu-acceptance.md](decisions/2026-12-19-v1-26-1-53eu-acceptance.md)）。
- **核心红线**：`LetsPlay/` 自包含、`LetsPlay/AGENTS.md` ≤ `150` 行、`tools/combat-sim/src` 维持只读（`0` 可写文件）、零新增未批第三方依赖、`STATE_SCHEMA_VERSION = 1`、主存档 schema `10`（Linux ext4 成长协议存档 `11`）。

## 三、待拍板事项与冻结边界

1. **Phase L3.6 跨平台轻量成长提交 RFC 审阅**：详见 [2026-12-19-cross-platform-advancement-rfc.md](decisions/2026-12-19-cross-platform-advancement-rfc.md) §5（三个待所有者拍板问题：Windows/macOS 启用方式、Windows `fs::rename` 是否短重试、是否永久与 Linux ext4 schema 11 隔离）。
2. **Phase J3 继续严格冻结**：未经所有者显式批准，不解锁或修改 **SQLite Phase F3**、**兼职 Schema-12 D 协议派生**、**Windows/macOS POSIX ext4 元数据提交模拟**、**`#264`** 与 **`#343`**。
3. **批量法术波次维持封板**：`2014: 145 / 2024: 150` 不重开批量波次；仅在真实跑团暴露单个必需法术缺陷时个案补修。

## 八、全量验证命令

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
