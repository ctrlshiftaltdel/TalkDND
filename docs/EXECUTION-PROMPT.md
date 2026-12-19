# TalkDND Phase L 执行提示词（`v1.24.0+`）

请严格按照 [docs/EXECUTION-PLAN.md](EXECUTION-PLAN.md) 与 [AGENTS.md](../AGENTS.md) 推进 TalkDND 下一阶段工作：

1. **按子里程碑分阶段落地**：从 `main` 创建特性分支，依次实施 `Phase L1`（`v1.24.0`：`L1.1` `combat-sim map` 战争迷雾小地图 → `L1.2` `step-ai` / `batch` / `turn-brief` → `L1.3` 标准动作 CLI 闭环）→ `Phase L2`（`v1.25.0`：核心职业特性去 `note` 化、怪物施法/特质管线与退役 `2014/srd/srd-monsters.yaml`、Top 15 专长、残血感知 `balance`）→ `Phase L3`（`v1.26.0`：2024 `bastion`、宝藏堆与充能卷轴、变形/召唤/骑乘/水下、荒野/追逐/技能挑战、`perception-brief`/`director brief` 与跨平台轻量成长 RFC）。每个独立可交付子项走特性分支 + 全绿 CI PR 合入 `main`，到达阶段目标后按标准流程发版并复跑隔离 53-EU 验收。
2. **严守硬约束与四件套门禁**：
   - `tools/combat-sim/src` 改前 `chmod u+w`、验后 `chmod a-w`；`LetsPlay/AGENTS.md` ≤ `150` 行；`STATE_SCHEMA_VERSION` 保持 `1`；零生产 `.unwrap()`；零未批第三方 crate；严禁泄露本地规则书/FULL pack/存档。
   - 每个功能 PR 严格落实「扣费前 fail-closed 断言 + `content check` 静态校验闭环 + `LetsPlay/docs/*.md` 同步与零幻觉核对 + `docs/PROJECT-CHARTER.md` Decision Log 同步」。
   - `step-ai` 绝不允许代操作 PC；遇合法玩家反应窗口必须立即挂起交由玩家决策。
   - 保持刻意克制与冻结边界：不重开批量法术波次（2014: 145 / 2024: 150），默认不做强约束微观负重；**Phase J3（SQLite Phase F3、兼职 Schema-12 D 协议派生、Windows/macOS POSIX 模拟、`#264`、`#343`）继续严格冻结**。
3. **每次合入与发版前**：跑通 [docs/EXECUTION-PLAN.md](EXECUTION-PLAN.md) §八全部验证命令并确认零错误、零破链后提交。
