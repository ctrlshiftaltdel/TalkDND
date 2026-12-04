# CLI 最终版 · 实测 Linux 2024 SRD 擒抱与推撞目标豁免（#448）

> 任务：[#448](https://github.com/ctrlshiftaltdel/TalkDND/issues/448)。补 [#435](2026-12-02-cli-final-release-acceptance.md) 矩阵 A4-06 / A4-07 缺少的发行制品运行证据：[#410](https://github.com/ctrlshiftaltdel/TalkDND/issues/410) 的回归测试覆盖引擎，本单核对当前 Linux 2024 SRD 的玩家可见 CLI、持久化状态、掷骰日志与攻击动作预算。
> 口径：一个平台（Linux x86_64）、一个规则集（`5.5e-srd` / 2024 SRD）、一个原创合成遭遇、一个 1 级战士 Riva 对 SRD 5.2.1 Guard。**不**推断 2014、其它平台、完整书 pack、真实存档或长期战役。全部角色、场景与冒险名均为自创合成事实；不含版权文本、真实存档、DM 秘密或私有材料。
> 结论：2024 的 `resolution: save` 路径在真实 CLI 上表现一致。擒抱、推开、击倒各覆盖目标豁免 PASS（行动失败）与 FAIL（行动生效），并在三种动作上各有一条豁免总值**恰好等于 DC 13** 的 PASS。合法但失败的尝试消耗本回合唯一攻击槽；槽耗尽后的再次尝试以退出码 `1` 拒绝，状态文件字节不变、`rolls.log` 不增行；独立进程回读一致，进入下一回合后同一命令恢复并实际推开目标。未发现行为偏差。

## 1. 环境与制品来源

| 项 | 实测值 |
|---|---|
| 系统 | Debian GNU/Linux 13.8，x86_64，kernel `6.12.118+deb13-amd64` |
| 资源 | 8 vCPU / 11,866 MB；`/tmp` 为 `tmpfs`（5.6 G）；隔离目录 `/tmp/448/`，未安装软件包、未改规则数据；仅临时加入一根 SSH 公钥用于传输制品，收尾删除 |
| 执行方式 | 所有者已有 Linux VM，经 Proxmox `qm guest exec` 驱动；制品与导出用**临时** root 公钥经 SSH 传入，收尾删除该授权行 |
| 基线 | `main` = `b57b3828dea89fc56bda94ecd9d7ef6d80115723`（派发时 `origin/main`，等于 Issue 候选基线，也是本任务 Worktree 基线） |
| 制品 workflow | `build-artifacts` → [run 46824802589](https://github.com/ctrlshiftaltdel/TalkDND/actions/runs/46824802589)，`head_sha` = `b57b3828…`，`status=completed`、`conclusion=success` |
| 制品 | `combat-sim-x86_64-unknown-linux-gnu`，7,560,208 B，SHA-256 `6c0d9e2fdc5eae18efdc7245199bb20744f47b032dd568fe7a7ad4447c771434`；`talkdnd-x86_64-unknown-linux-gnu`，12,838,008 B，SHA-256 `e7c2648e382fc451639f8d0d6ed550c83929042abee840bdce14ce280430e003` |
| 版本 | `combat-sim 1.8.0`、`talkdnd 1.8.0`（`--version`，rc=0） |
| 干净导出 | `git archive --format=tar.gz -o letsplay-b57b3828.tar.gz b57b3828 LetsPlay NOTICE LICENSE`，1,712,908 B，SHA-256 `1ecc2b2130d0989997c4eba888f2d8278c9a79207d35ec1254e3a92c0a8089af`，146 个条目；书与存档目录只有 `README.md` |

获取与核对（本机）：

```bash
gh run download 46824802589 -n combat-sim-x86_64-unknown-linux-gnu -D dl/combat-sim
gh run download 46824802589 -n talkdnd-x86_64-unknown-linux-gnu -D dl/talkdnd
gh api repos/ctrlshiftaltdel/TalkDND/actions/runs/46824802589 \
  --jq '.head_sha,.status,.conclusion'      # b57b3828… / completed / success
git archive --format=tar.gz -o letsplay-b57b3828.tar.gz \
  b57b3828 LetsPlay NOTICE LICENSE
sha256sum letsplay-b57b3828.tar.gz dl/combat-sim/combat-sim dl/talkdnd/talkdnd
```

VM 内重新计算哈希与上表一致（`/tmp/448/logs/00-provenance.log`）；跟踪导出里的书与存档只有 README：

```bash
tar -tzf letsplay-b57b3828.tar.gz | grep -E 'LetsPlay/(Saves|Rules/2014|Rules/2024|Adventures)/' | grep -v '/$'
# LetsPlay/Adventures/README.md
# LetsPlay/Rules/2014/README.md
# LetsPlay/Rules/2024/README.md
# LetsPlay/Saves/README.md
```

规则数据自检（2024 层）：

```text
$ ./bin/combat-sim --campaign Saves/2026-12-02-01/combat/campaign.yaml content check
content check: 0 error(s), 347 warning(s)
rc=0
```

本次只记录该次 `content check` 的实测计数，没有对该输出做分类统计，因此不声明 347 条 warning 的构成；它与擒抱/推撞无关，本报告不改变规则数据。

## 2. AC-1：2024 豁免路径、合成遭遇与三组动作

### 2.1 合成遭遇与角色

原创场景 `/tmp/448/fixture.yaml`（未入库）用 5×5 网格：左列 `n` 是 near 区，中间两列 `f` 是 far 区，右侧两列 `.` 是空地；Riva 位于 `(0,0)`，Guard 位于 far 区第一个格子 `(1,0)`，与 Riva 相邻 5 尺，且 `(2,0)` 空出供推开 5 尺。

```yaml
scenes:
  - id: grapple448-yard
    name: Grapple 448 yard
    mode: grid
    light: bright
    grid:
      cell: 5
      legend:
        ".": {}
        "n": {zone: near}
        "f": {zone: far}
      rows:
        - "nff.."
        - "nff.."
        - "nff.."
        - "nff.."
        - "nff.."
encounters:
  - id: grapple448
    name: Grapple 448 synthetic encounter
    scene: grapple448-yard
    party_zone: near
    members:
      - {creature: guard, count: 1, zone: far}
```

角色由 `talkdnd new --ruleset 5.5e-srd --scope 0 --date 2026-12-02` 与 `chargen` 生成并完成：人类 1 级战士 Riva，`str 17 dex 14 con 14 int 10 wis 12 cha 8 | HP 12 AC 17 prof +2`，战斗风格 `defense`，技能 `perception, acrobatics, insight`，`chargen validate` 为 `0 error(s), 1 warning(s)`（仅“冒险没有起始等级数据”提示），`chargen confirm` 后 `campaign.yaml` 的 `party: [riva]`、`ruleset: "5.5e-srd"`。因此 Riva 的力量调整 `+3`、熟练 `+2`。

目标为跟踪的 SRD 5.2.1 Guard（`LetsPlay/Rules/combat/2024/monsters/guard.yaml`）：AC 16、HP 11、Str 13（`+1`）、Dex 12（`+1`）、Con 12（`+1`）、CR 1/8。

适用的 RAW 数据是 `LetsPlay/Rules/combat/2024/rules.yaml:11-18`：

```yaml
    grapple:
      resolution: save
      save_abilities: [str, dex]
      dc: "8+{str}+{prof}"
    shove:
      resolution: save
      save_abilities: [str, dex]
      dc: "8+{str}+{prof}"
```

即 2024 擒抱与推撞是目标力量或敏捷豁免，DC = 8 + 攻击者力量调整 + 熟练 = `8+3+2 = 13`。未指定 `--defense` 时，目标自动选择加值更高的合法豁免，日志会写明；本例 Guard 的 STR/DEX 都是 `+1`，自动选择 STR（`tools/combat-sim/src/engine/actions.rs:198-249`）。引擎把 `resolve_action_save` 的 PASS 解释为**防御方豁免成功**，只有豁免失败才施加擒抱/推撞效果（`tools/combat-sim/src/engine/actions.rs:484-513`、`:603-632`）；这正是 #410 修复的路径。玩家手册中的对应说明见 `LetsPlay/docs/combat-actions.md:9-10`。

### 2.2 九次独立运行的实测结果

每个案例都用独立状态文件（`new` + `init`），避免上一条行动影响下一条；`--seed` 只用于让一次豁免可复现，正式游玩不依赖它。表中 `state SHA` 是命令前 → 命令后的状态文件 SHA-256；`slot` 是该状态里 `turn:attack-action:slot:<n>` 的条数。

| 案例 | 动作 / seed | Guard 豁免（d20+加值） | 判定与主体 | 行动结果 | Guard 位置 / 条件（前 → 后） | state SHA-256（前 → 后） | slot | rolls.log 行数 |
|---|---|---|---|---|---|---|---|---|
| `g-pass` | grapple / 3 | `1d20(13)+1=14 vs DC 13` | `PASS`，**Guard 豁免成功** | Riva 擒抱失败，无效果 | `(1,0)` none → `(1,0)` none | `18e031ab4c71e7602f64db05592078facc9797194bf93b444887f191cacefc50` → `59fac45b2116a1f20b7912579dcbc47e8373f69403c9061deed121204feda2c9` | 1 | — → 1 |
| `g-exact` | grapple / 9 | `1d20(12)+1=13 vs DC 13` | `PASS`，**Guard 豁免成功（等于 DC）** | Riva 擒抱失败，无效果 | `(1,0)` none → `(1,0)` none | `52f00cbf9694bde87ef16ab9259e57c19028605cca81f1f470b45d53bef8c6a0` → `15abf24396b60529c0749a1cfc93156df35a872a1d7147ebac29097f201aabe3` | 1 | 1 → 2 |
| `g-fail` | grapple / 2 | `1d20(2)+1=3 vs DC 13` | `FAIL`，Guard 豁免失败 | Guard 被擒抱（`source/linked: Riva`） | `(1,0)` none → `(1,0)` `grappled(permanent)` | `90145fc2869709911109c8c949c04fd192f321318387d0a44dbeb9d8f0caf93d` → `e6b5a5080aa7b8f9d76eb21144eaf184be49fe9cb0094ca471cf158bb01d7f22` | 1 | 2 → 3 |
| `a-pass` | shove away / 3 | `1d20(13)+1=14 vs DC 13` | `PASS`，**Guard 豁免成功** | Riva 推撞失败，无效果 | `(1,0)` none → `(1,0)` none | `77c6cc65a1fce8fc658d5fd1ebff026eea9e82020a3db8d07fa17cc066fbfb03` → `ba58c25a11c482825e89616527ab1ff506e97a32abd00cc60ce90c07c5d8c4bc` | 1 | 3 → 4 |
| `a-exact` | shove away / 9 | `1d20(12)+1=13 vs DC 13` | `PASS`，**Guard 豁免成功（等于 DC）** | Riva 推撞失败，无效果 | `(1,0)` none → `(1,0)` none | `2684f292307b961f61aebc89ad99f1fcddd43a8e609e961fb9260b449081b139` → `4b75665914bffe79027abbe99548e7403963272f163f5b33124d27f3bf6fd8eb` | 1 | 4 → 5 |
| `a-fail` | shove away / 2 | `1d20(2)+1=3 vs DC 13` | `FAIL`，Guard 豁免失败 | 推开 5 尺 | `(1,0)` none → `(2,0)` none | `c961c29d5c2cda9d9c80852054e3e297fdc03b65de4acc707d0caf0293d3b13e` → `22abc80129c6197f082fb0609b17cf4d4bd171c36187818bfd0562fefa5979f2` | 1 | 5 → 6 |
| `k-pass` | shove knock-down / 3 | `1d20(13)+1=14 vs DC 13` | `PASS`，**Guard 豁免成功** | Riva 推撞失败，无效果 | `(1,0)` none → `(1,0)` none | `cdbfed2e9c0168683b0420efc625e3df91c10c4db296894ad01cbeaaf026177f` → `871fd59002471242094ea7be0db3698723a3951eebfc3c4a243334d7e7740a13` | 1 | 6 → 7 |
| `k-exact` | shove knock-down / 9 | `1d20(12)+1=13 vs DC 13` | `PASS`，**Guard 豁免成功（等于 DC）** | Riva 推撞失败，无效果 | `(1,0)` none → `(1,0)` none | `698afe0951f5dd8a5adeaf48706bac2766e2eaee2682332bfb4581ab1be91314` → `c3158218fcaf743c57206897e3de61bb23f2cfe2538e8c1781ada9b3023cb5ef` | 1 | 7 → 8 |
| `k-fail` | shove knock-down / 2 | `1d20(2)+1=3 vs DC 13` | `FAIL`，Guard 豁免失败 | Guard 被击倒 | `(1,0)` none → `(1,0)` `prone(permanent)` | `d59e3686fef9546eb8218b763428e53f3bab2cef8a11ac18d6c7481604baa498` → `65e9848587ac915a321d97531e3943ce5c7487cba951425aa9b162d2a20d9c79` | 1 | 8 → 9 |

`--seed 9` 在三种动作上都得到 `1d20(12)+1=13`，总值恰好等于 DC 13，引擎判定 `PASS`：**通过豁免的是目标 Guard**，因此 Riva 的擒抱/推撞被否定。PASS 行不改变位置与条件；FAIL 行分别施加 `grappled(permanent)`、推开 5 尺、`prone(permanent)`。`permanent` 表示条件不会按回合自动过期，直到被明确移除或起身。全部九次命令退出码均为 `0`。

## 3. AC-2：攻击槽消耗、预算拒绝与独立进程回读

### 3.1 合法但失败的尝试消耗一次攻击槽

独立的 `budget` 状态（同一 fixture，Round 1 Riva 的回合）：

```text
$ ./bin/combat-sim --state budget shove Riva Guard --mode away --seed 1
Guard chooses a STR save (+1) to defend
Guard STR save: 1d20(17)+1=18 vs DC 13 (8+3+2) PASS
Riva fails to shove Guard; no effect
rc=0
```

| 核对项 | 尝试前 | 尝试后 |
|---|---|---|
| 状态文件 SHA-256 | `a37f32df9a350368b7b4cfce9ddfd2159c994868e04d01053da69ade5ea4fe4e` | `b52adc54333c259de7234bffee19b10a27cd46df8516703b9162253e8e7946cf` |
| `rolls.log` 行数 | 9 | 10（新增 1 行豁免） |
| `turn:attack-action:slot:<n>` | — | 1 条（`slot:1`） |
| Guard 位置 / 条件 | `(1,0)` none | `(1,0)` none |
| Riva 资源 | hit-dice 1/1、second-wind 2/2 | 同值 |

豁免成功使行动失败，但这次合法尝试仍然消耗了本回合唯一的攻击槽（1 级战士只有 1 次攻击）；这与 RAW 和 `LetsPlay/docs/combat-actions.md:19-20` 的“用掉整个攻击动作”一致。

### 3.2 预算耗尽后的拒绝没有额外副作用

```text
$ ./bin/combat-sim --state budget shove Riva Guard --mode away --seed 2
Error: `Riva` has no Attack action attacks left this turn
rc=1
```

| 核对项 | 拒绝前 | 拒绝后 |
|---|---|---|
| 退出码 | — | `1` |
| 错误信息 | — | `` `Riva` has no Attack action attacks left this turn `` |
| 状态文件 SHA-256 | `b52adc54333c259de7234bffee19b10a27cd46df8516703b9162253e8e7946cf` | 同值（字节不变） |
| `rolls.log` 行数 | 10 | 10（未新增掷骰） |
| Guard 位置 / 条件 | `(1,0)` none | `(1,0)` none |
| Riva 资源 | hit-dice 1/1、second-wind 2/2 | 同值 |
| `turn:attack-action:slot:<n>` | 1 条 | 1 条 |

拒绝发生在任何掷骰与写盘之前：没有新增日志行、没有重复扣资源，也没有把第二次尝试的 `away` 结果写到目标。

### 3.3 独立进程重新读取

拒绝之后用一个**新的 SSH 会话 / 新 shell / 新进程**重新读取（`/tmp/448/logs/30-reread.log`）：

```text
$ ./bin/combat-sim --state budget status
Round 1 - Riva's turn
> 20 Riva party HP 12/12 AC 17 near (0,0) | conditions: none | resources: hit-dice 1/1, second-wind 2/2 | saves: 0S/0F
  1 Guard enemy HP 11/11 AC 16 far (1,0) | conditions: none | resources: none | saves: -
rc=0
$ sha256sum Saves/2026-12-02-01/combat/budget.state.json /tmp/448/after-first.json
b52adc54333c259de7234bffee19b10a27cd46df8516703b9162253e8e7946cf  …/budget.state.json
b52adc54333c259de7234bffee19b10a27cd46df8516703b9162253e8e7946cf  /tmp/448/after-first.json
$ wc -l Saves/2026-12-02-01/rolls.log /tmp/448/after-first-rolls.log
10 …/rolls.log
10 /tmp/448/after-first-rolls.log
```

结论：拒绝后的持久化状态与拒绝前完全相同，且可由另一个进程复现读取。

### 3.4 下一回合恢复

```text
$ ./bin/combat-sim --state budget next      # Round 1 - Guard's turn   rc=0
$ ./bin/combat-sim --state budget next      # Round 2 - Riva's turn    rc=0
$ ./bin/combat-sim --state budget shove Riva Guard --mode away --seed 2
Guard chooses a STR save (+1) to defend
Guard STR save: 1d20(2)+1=3 vs DC 13 (8+3+2) FAIL
Guard is moved to far
Riva pushes Guard 5 ft away
rc=0
```

Round 2 的同一命令恢复正常：Guard 从 `(1,0)` 移到 `(2,0)`，条件仍为 none；状态文件 SHA-256 由 `b52adc54…` 变为 `992527d1a09420d0840c6047ec82807bf6e9afe2ead174254b7e1042e5809960`，`rolls.log` 由 10 行变为 11 行，Riva 资源仍为 hit-dice 1/1、second-wind 2/2。

### 3.5 与 #410 引擎测试的覆盖差异

[#410](https://github.com/ctrlshiftaltdel/TalkDND/issues/410)（PR #413）的回归在 `tools/combat-sim/tests/combat_actions.rs:488-767`：

| 覆盖点 | #410 引擎测试 | 本次 CLI 实测 |
|---|---|---|
| 2024 擒抱豁免 PASS / FAIL | 有（`ScriptedRng` 直接注入骰值） | 有（真实 CLI + `--seed`） |
| 2024 推开豁免 PASS / FAIL | 有 | 有 |
| 2024 击倒豁免 PASS / FAIL | 有 | 有 |
| 恰好等于 DC | 有（roll 9 / 12 对 +4 豁免） | 有（`1d20(12)+1=13`，三种动作各一次） |
| 条件、`action_used`、slot 计数 | 有（内存状态断言） | 有（状态文件与 `status` 实测） |
| 2024 Guard 的真实数据（AC/HP/STR +1）与 `8+{str}+{prof}` 公式 | 否（测试夹具的豁免加值为 +4） | 是（DC 13 来自真实规则与角色数据） |
| CLI 参数、名称解析、日志文案 | 否 | 是 |
| 状态文件持久化与 `rolls.log` | 否 | 是（前后 SHA 与行数） |
| 预算耗尽时 CLI 的拒绝与“无写盘” | 否（引擎层直接调用，不经过 CLI 门） | 是（`service/turn.rs:69` 门，rc=1，无副作用） |
| 独立进程回读 | 否 | 是 |
| 真实网格位置 / 场景 / `talkdnd` 建卡产物 | 否 | 是 |
| 擒抱后对第三方攻击的劣势、`linked` 关系 | 有 | 未测（超出本单 AC） |

因此 #410 证明“引擎在给定骰值时把豁免方向算对”，本次证明“同源 Linux 制品上，玩家用正常 CLI 看到并落盘的结果与之一致”；两者不能互相替代，也没有把本次结果外推到 2014（2014 走 `contest` 分支，见 `LetsPlay/Rules/combat/2014/rules.yaml:11-18`）。

## 4. AC-3：范围、检查与证据位置

- 变更范围：本文件一个新增文件（`docs/decisions/2026-12-02-cli-2024-grapple-shove.md`）；不改源码、规则数据、workflow、发布配置、真实存档或私有材料。
- 回退：删除本文件即可；没有运行时或数据迁移副作用。
- 本文件里的命令都在同一 Debian 13.8 VM 内真实执行，退出码见各节；制品与导出哈希见 §1。
- 合并门要求的项目检查（在本任务 Worktree 真实执行）：

| 检查 | 命令 | 退出码 |
|---|---|---|
| 套件就绪 | `uv run --no-project python scripts/validate_kit.py --project-ready` | `0` |
| 套件 unittest | `uv run --no-project python -m unittest discover -s tests` | `0` |
| 版权泄漏 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- check-leaks` | `0` |
| 游玩目录自洽 | `cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- check-letsplay` | `0` |

- 九字段证据矩阵、PR 的完整 head SHA 与同 head CI 运行发布在 PR 评论；矩阵 `commit_sha` 绑定该 PR 的最终 head。运行时证据使用的是 `build-artifacts` run 46824802589（源码 `b57b3828…`）的制品；PR head 只在其上增加本报告，不改变任何运行时行为。

## 5. 边界与未验证

- 只测 Linux x86_64 制品与 `5.5e-srd`（2024 SRD 数据）；未测 macOS、Windows、`5e-srd`（2014）、`5.5e-full` / `5e-full`、完整书 pack、真实冒险文本或发布归档。
- 只测 1 级战士（1 个攻击槽）与 SRD 5.2.1 Guard（STR/DEX 均 +1，自动选择 STR）；未测 `Extra Attack` 多槽分配、剩余攻击与擒抱/推撞混用、显式 `--defense dex`、有豁免熟练的角色、其它体型/免疫/条件。
- 未测擒抱后对第三方攻击的劣势与 `linked` 关系（#410 引擎测试已覆盖，本单未在 CLI 重测）。
- 遭遇、角色与冒险名均为原创合成内容；未使用任何版权书页、真实存档或 DM 秘密。VM 内临时目录与存档不进入仓库。
- `--seed` 是测试用参数，只用于让一次豁免可复现；正式游玩不依赖它。
- `content check` 的 347 条 warning 没有分类统计，本报告不声明其构成，也不把该计数当作擒抱/推撞的通过依据。
- 未发现需要所有者裁定的产品语义偏差；`LetsPlay/docs/combat-actions.md:22` 的“失败或非法尝试不会额外消耗攻击次数”按实测解释为：合法失败消耗本次攻击、非法或预算耗尽的尝试不消耗，且都不会额外扣资源。
- 本次没有新增任何产品行为、规则支持或用户决定，因此不触发章程 Decision Log 更新。
