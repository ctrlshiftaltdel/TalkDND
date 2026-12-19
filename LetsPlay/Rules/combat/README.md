# LetsPlay/Rules/combat — combat-sim 规则数据（分层）

战役无关的规则数据，供 combat-sim 读取。字段说明在引擎的开发文档里，不在本目录。

引擎读取存档清单 `campaign.yaml` 里的 `ruleset`（四个值之一，旧 `2014` / `2024` 仍可读）。`*-srd` 按原顺序加载整个 edition 层（`common/` + `2014/` 或 `2024/`），另一 edition 目录忽略。`*-full` 先加载 SRD base（`common/` + `<edition>/srd/` + `<edition>/**/srd-*` 覆盖，如 `2024/monsters/srd-spatial.yaml`），再加载已解锁的 `full-<edition>-*` pack，最后加载 `<edition>/` 下其余手写/overlay 文件；冒险/角色覆盖在这些库之后加载。FULL 缺包时失败关闭，不静默回退 SRD。

| 目录 | 内容 |
|------|------|
| `common/` | 两版通用：核心接线 `rules.yaml`、通用状态 `conditions.yaml`、`ai-templates.yaml` |
| `2014/` | 5e（SRD 5.1）：突袭规则（失去首回合，`surprised` 状态）、版本相关状态（力竭/擒抱/失能/躲藏）、2014 版法术与职业特性。**无武器精通**。`monsters/` 只收 SRD 5.1 生物（如 Guard、Animated Armor、Mimic）；非 SRD 的（如 Allosaurus、Scarecrow）放本地并 gitignore |
| `2014/srd/` | `combat-sim content import-srd-pack` 生成的 SRD 5.1 内容包（见下）。旧 `srd-monsters.yaml` 已在 `Phase L2.2` 与 `srd-5.1-monsters.pack.json` 收敛后退役（`speed.hover`/`burrow`、集群战术、魔法抗性、再生、不死韧性、龙息充能、传奇抗性/动作与施法均已直接结构化进 pack）；2014 SRD 法术目录位于 `srd-5.1-spells.pack.json`（手写 `2014/spells.yaml` 同 ID 覆盖） |
| `2014/srd/*.pack.json` | `content import-srd-pack` 生成并经 Phase L2.2 增强的 SRD 5.1 全量内容包：怪物、法术、职业/子职/特性、种族/亚种/天赋、背景、专长、装备/魔法物品、规则章节。pack 是基础层，手写 YAML 按 id 覆盖它；生成命令与统计见开发文档 `DATA.md` |
| `2024/` | 5.5e（SRD 5.2.1）：突袭（先攻劣势）、版本相关状态、`masteries.yaml`、法术、特性、`monsters/`。`monsters/srd-spatial.yaml` 是从 SRD 5.2.1 怪物包投影的 hover/burrow 结构化层（仅 SRD，按 id 覆盖 pack）；`spells.yaml` 含六个 SRD 5.2.1 AoE 形状样例（sphere/cone/cube/cylinder/line/emanation），因为 2024 上游 JSON 没有 `area_of_effect` |
| `2024/srd/*.pack.json` | `content import-srd-pack` 生成并经 Phase L2.2 增强的 SRD 5.2.1 全量内容包：怪物（含 `hover`/`burrow`、集群战术、魔法抗性、再生、不死韧性、龙息充能、传奇抗性/动作、施法元数据与 2024 命中附带状态）、法术、职业/子职/特性、物种/亚种/天赋、背景、专长、装备/魔法物品/毒素与规则章节文本包（`srd-5.2.1-rules-prose.pack.json`）；统计见开发文档 `DATA.md` |

空间字段按 #170 schema 保存：`Speed.hover` / `Speed.burrow`，以及 `Ability.area` 的 `shape` / `width_ft`。2014 与 2024 怪物包均直接携带 `Speed.hover` / `Speed.burrow`（2024 同时保留 `2024/monsters/srd-spatial.yaml` SRD overlay），2024 法术用 `2024/spells.yaml` 里的六个 SRD 形状样例。未覆盖项——wall 形状、cylinder 高度、2024 全量 AoE——记录在开发文档 `DATA.md`，不得用非 SRD 数据补。

入库数据只取自 SRD（5.1 / 5.2.1，CC-BY-4.0，见仓库根目录 `NOTICE`）。非 SRD 的数据（例如只在怪物图鉴里的生物）放在本地 `local/`（或 `2024/monsters/scarecrow.yaml` 这类被忽略的文件），并加入仓库 `.gitignore`。
