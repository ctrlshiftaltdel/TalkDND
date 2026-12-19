# 角色卡数据设计（`talkdnd char`）

> 目标：角色数据由程序直接更新，DM 只补程序做不到的部分；开局和每轮更快、更省 token。路径都相对于游戏文件夹（解压出来的那个文件夹，名字随意）。

## 数据在哪里

| 数据 | 唯一来源 | 谁写 |
|------|----------|------|
| 选项（子职 `set subclass`、战斗风格、背景、专长、语言、工具、性格四项、阵营等）、物品栏（数量/装备/同调/弹药/魔法加值）、激励、力竭、笔记、`dm_notes`、combat 数据块 | `Saves/<存档>/sheets/<id>.yaml` | `talkdnd chargen sheet`、`talkdnd char` |
| 当前 HP、临时 HP、资源（法术位、生命骰、狂暴等）当前值、状态、死亡豁免 | `Saves/<存档>/combat/party-state.yaml` | `talkdnd char`、combat-sim（战斗和 `party` 命令） |
| 金币（多币种，按铜币记）、经验 | `Saves/<存档>/progress.yaml` | `talkdnd char … gold`、`talkdnd loot`、`talkdnd xp` |
| 可读角色卡 `Characters/<名字>.md` | **生成物**，不是数据源 | 每次 `char` 命令后重新生成 |

combat-sim 仍从角色卡的 `combat yaml` 块读数据，从 `party-state.yaml` 读当前值，所以两边始终一致：战斗里扣的 HP，`char` 能看到；`char` 治疗或长休，下一场战斗也会用到。

## 法术列表（schema 10）

`sheets/<id>.yaml` 的 `spells` 块（存档 `schema: 10` 起）是法术列表的**唯一数据源**；角色卡 Markdown 的 `## 法术` 段只是展示：

| 字段 | 含义 |
|------|------|
| `version` | 块格式版本，当前 1 |
| `mode` | 施法模式：`known`（已知）、`prepared`（准备）、`spellbook`（法术书）；来自职业数据，2014 吟游诗人/游侠/术士/邪术师是 `known`，2024 都是 `prepared`，法师两版都是 `spellbook` |
| `ability` | 施法属性（审计副本；与职业数据不一致时命令会拒绝） |
| `cantrips` / `prepared` / `known` / `book` | 各列表，存法术 id |
| `always_prepared` | 子职常备法术（如 2014 生命领域、2024 邪魔庇主）：不占准备数量、不能被取消准备 |
| `arcanum` | Mystic Arcanum（邪术师 11/13/15/17 级解锁 6/7/8/9 环，每环至多一个，不占法术位） |
| `legacy` | 无法映射到法术 id 的旧自由文本条目，原样保留 |

- **来源与校验**：法术 id 必须属于基础职业法术表（`classes-<版本>.yaml` 的 `spells`）或该职业数据里声明的授予来源（子职常备/扩表、特性授予）——授予语义按各子职自己的 SRD 文本区分，不合并处理。Land 的地形法术只在你用 `spells terrain` 选定地形后进入来源，未选地形时拒绝并提示先选。数量校验沿用建卡的职业表：过多报错，过少警告。
- **always_prepared 播种**：子职的 always_prepared 授予（2014 Life/Devotion/Land、2024 各领域/庇主）在建卡 `set spells` 与 `spells sync` 时按 `from_level`（和地形）自动播种进 `always_prepared` 列表——不占准备数量、不可 `unprepare`；已在任何列表里的法术不重复播种。T2 迁移出的空块由下一次 `spells sync` 补齐。
- **迁移（schema 9→10）**：`talkdnd start` / `talkdnd migrate` 会先整份备份到 `Saves/_backups/<存档>-<时间>-schema9`，再给每张角色卡补 `spells` 块：优先从 `chargen.json` 精确对号，其次从角色卡正文的 `## 法术` 段按「法术 id 或名字的 slug」精确匹配；对不上的进 `legacy`，不猜测。重复迁移不二次改写；DM 手改过的角色卡（校验清单标记 dirty）保持原样不重写，法术列表之后用命令补。恢复备份即可回退。
- 旧的 `spell-slot-*` 法术位资源不改名、不重算当前值，仍由 `combat/party-state.yaml` 管。

### 法术命令（v1.6 T3）

| 命令 | 作用 | 失败时 |
|------|------|--------|
| `char <名字> spells`（加 `--json` 出稳定 JSON） | 只读视图：mode、施法属性、地形（有地形授予的子职）、各列表（按环级+id 排序）、数量 `n/max`、奥术、legacy、法术位（含契约槽与 arcanum） | 未知角色 / 非施法职业 / 缺 spells 块 → 明确错误 |
| `char <名字> prepare <法术>` | 加入准备列表（prepared/spellbook 职业；spellbook 要求已在书里）；校验来源、环级 ≤ 当前可施法环级、数量 | 幂等：已准备报 exit 0 不改文件 |
| `char <名字> unprepare <法术>` | 从准备列表移除；同一次写入里移除该法术的 ref（未准备即不可施放） | `always_prepared`（子职授予）拒绝；未准备是幂等 no-op |
| `char <名字> learn <法术>` | known 职业加入已知列表；邪术师 6–9 环法术自动进 `arcanum`（每环至多一个，未解锁报错） | prepared/spellbook 职业提示用 `prepare`；戏法在建卡时选 |
| `char <名字> scribe <法术> [--hours N] [--cost-gp N]` | 法师抄书：加入 `book`，按 `scribe` 数据扣时间与金币（每环 2 小时 / 50 gp，可用参数覆盖）；不自动准备 | 非 wizard / 已在书 / 金币不足 → 错误且不写任何文件 |
| `char <名字> ritual <法术>` | 仪式施法校验 + 日志（正常施法时间 + 10 分钟，不消耗法术位，不推进世界时间，效果由 DM 叙述） | 无 Ritual 标签 / 不在资格列表 / 内容数据不可用 / 2014 魔祈授予（D-12）→ 失败关闭 |
| `char <名字> spells adopt [--map 原名=id]` | 把 legacy 精确采纳进列表（id 或 slug 精确匹配，无模糊）；缺 spells 块时从正文 `## 法术` 建块；不改正文 | 目标 id 不在职业来源内 / legacy 里没有该名字 → 错误 |
| `char <名字> spells sync [--dry-run]` | 按"当前模式可施法集合"重建 combat 块的法术 refs（cantrips + known/prepared + always_prepared + arcanum）；同时播种子职 always_prepared（dry-run 只报告不写入） | 见下面的受管集合规则 |
| `char <名字> spells terrain <地形>` | 选定 Land 子职的地形（2014：arctic/coast/desert/forest/grassland/mountain/swamp；2024：arid/polar/temperate/tropical），同一原子写入里播种已解锁的该地形授予 | 职业/子职没有地形授予 / 地形不合法 → 错误并列出可选值 |

**refs 与列表的关系**：combat-sim 的 `cast` 只认角色卡 combat 块 `actions` 里的法术 ref。 `spells sync` 新增缺失的 ref、刷新成本覆盖，并去掉同一目标的重复 ref；目标不在列表并集里的 ref（玩家手写的、历史遗留的）**保留不动**并在输出里逐条标注"未受管"。契约施法者（邪术师）的环级 ≥1 法术 ref 一律覆盖成本为 `spell-slot-L`（L=契约槽环级），`arcanum` 法术覆盖为 `arcanum-N`；戏法 ref 不带成本覆盖。内容注册表可用时还会校验新增 ref 的目标是否存在（缺数据给 warning，不阻断）。**不 prepare 就 sync，该法术没有 ref，`cast` 报 "has no ability matching"**；unprepare 则在同一原子写入里移除 ref。所有写操作走 `sheets/<id>.yaml` 原子写：任何校验失败都不改文件。

**数量与来源**：来源校验按职业表 + 子职授予 + Magical Secrets（`classes-<版本>.yaml`）失败关闭；D-8——工具不强制"刚长休才能准备"，只在成功时提示。升级后数量上限变化由 `level-up` 提示新增选择，已有法术与 ref 不会被静默删除。

### 职业战斗特性 refs（v1.15）

combat 块的 `actions:` / `features:` 除了法术 ref，还写职业按等级授予的战斗能力 ref（授予表随 `talkdnd` 内置的职业数据，能力本体在该版本 `Rules/combat/<版本>/features.yaml`）：

- 授予时机：`chargen sheet` 建卡时写入；`talkdnd level-up` 每升一级按新职业等级补齐；`char <名字> set subclass <子职>` 写入子职授予（如生命领域中，2014 生命领域 1 级、2024 生命领域 3 级授予 `disciple-of-life`）。旧存档用 `char <名字> features sync` 一次性补齐。
- **只增不改**：sync 只会新增缺失的 ref；已有 ref（包括玩家/DM 手写的）绝不删除、不换列表、不覆盖手写参数。同一能力若已在另一个列表里，只提示、不复制。两个职业给同一 id（战士 5 + 圣武士 5 的 `extra-attack`）只保留一条。
- **按等级缩放的值**：`sneak-attack` 的 `params.dice` 按游荡者职业等级为 `((等级+1)/2)d6`（1 级 `1d6`、5 级 `3d6`）。只有程序自己写过的 `Nd6` 会被刷新；手写值（如 `2d4`）原样保留并在输出里标为 hand-edited。
- **额外攻击不叠加**：2014/2024 的 `extra-attack` / `two-extra-attacks` / `three-extra-attacks` 都是被动特性（`extra_attacks: 1/2/3`），引擎取所有被动特性中的最大值，所以战士/圣武士等兼职都拿 `extra-attack` 时仍然只多攻击一次。
- `char <名字> features sync` 幂等：没有可补的 ref 时输出 `combat block: class features already in sync`，不改动任何内容；同时会按存档版本为角色已选的 Top-15 专长（`feats` 字段）补齐对应的 `feat-*` combat ref 与 `luck-points` 资源池（2014 上限 3，2024 上限为熟练加值且至少 2，只增不改）。

### 兼职（多职业，`CharFile.version = 2`）

- 单职业角色卡保持 `version: 1` 不变；一旦角色通过 `talkdnd level-up <名字> --class <新职业>` 兼职，该角色自己的 `sheets/<id>.yaml` 升级为 `version: 2`（按卡隔离，其余单职业队友不受影响；旧版二进制读到 `version: 2` 会失败关闭）。
- **分职业子职与法术列表**：多职业角色用 `char <名字> set subclass <子职> --class <职业>` 指定要选子职的职业；各职业独立维护 `spells_by_class`，`char <名字> spells|prepare|unprepare|learn|scribe|ritual` 支持 `--class <职业>` 指定目标施法职业（缺省时若唯一施法职业则自动选中，多个施法职业时报错要求显式指定）。
- **混合生命骰短休/长休**：兼职不同生命骰的职业会生成 `hit-dice-d10`、`hit-dice-d6` 等分池资源；短休时用 `char <名字> rest short --hd N --die d10` 指定所花骰池。长休按存档版本恢复：2014 恢复总生命骰数的一半（向下取整，至少 1，优先补最大面数骰池），2024 恢复全部。
- **成长提交边界**：冻结中的 Linux ext4 schema-11 D 协议（`advancement identity-preview` / `submit`）对兼职角色（`version > 1`）保持失败关闭，兼职升级统一使用 `talkdnd level-up`。

## 角色卡怎么生成

`Characters/<名字>.md` = 上半部分（身份、属性、技能、特性等可读内容，来自建卡或迁移前的原卡）+ 程序生成部分（`<!-- talkdnd:char … -->` 到 `<!-- /talkdnd:char -->`：角色选项、当前状态、物品栏、笔记、DM 备注、combat 数据块）+ 尾部（升级记录）。

- `talkdnd level-up` 直接改数据块并追加升级记录；下次 `char` 命令把数据块和尾部读回 yaml，所以不会丢。
- 手改角色卡会被下一次 `char` 覆盖（除了数据块和尾部），存档校验也会报警告。**DM 不手改角色卡。**
- **物品来源**：`item add` 只接受规则数据里的武器、护甲、盾牌和常见装备；书里特有或原创物品要用 `--canon`（查过书）或 `--original O-xxx`（已登记的原创物品），说明见 `docs/deviation.md`。原创标记只留在 `sheets/*.yaml`，不会写进给玩家看的角色卡。
- **充能魔法物品（L3.2）**：`item add <物品> --charges-max N [--recharge-dice 1d6+1] [--break-on-zero]` 记录充能上限、充能骰与归零损坏规则；`item charge <物品> [--qty N]` 扣除充能（不足失败关闭、零副作用；若开启 `--break-on-zero` 且降至 0，自动掷 `d20` 并写入 `rolls.log`，掷出 1 则标记 `已损坏` 并拒绝后续充能/使用）；`item recharge <物品> [--qty N]` 按充能骰或指定数量恢复至上限并写日志。

## 自动计算

### 只读成长预览

用 `talkdnd advancement identity-preview --level-up <角色 ID 或完整名字>` 查看该玩家角色的下一级。加 `--json` 得到相同信息的结构化输出。省略 `--level-up` 时，命令继续显示原来的身份诊断。

预览支持 schema 9、10 和 11，按当前战役和已解锁的同版规则来源显示升级机会。5e 把可选专长与职业属性值提升分开提示。5.5e 会显示专长类别和等级安排。候选仍需核对前置条件与过往选择。属性值假设按每项单独计算。结构化记录与 Markdown 数值冲突时，预览标出冲突属性并省略该项预测。玩家和 DM 仍需确认组合、HP 与其余衍生效果。

预览每次读取当前资料。只读预览与选择校验显示 `consistency: unverified` 和 `write_capability: unverified`；只有走完整只读链（预览 → 选择 → 派生，即 `--derive`）**且存档可提交**时，报告才会给出 `submission_binding` 提交绑定摘要，供下一步 `advancement submit` 使用。可提交的前置与提交入口自身的只读前置一致：只有完整的 `--derive` 链会（以只读方式）查看存档既有的成长协议控制文件，普通预览与仅选择校验完全不读它们；成长协议通过锁 crate 的同一套权威只读校验——锁文件 header 可解析、state 可解析且 checksum 与内容相符、身份字段齐全、ready 状态不自相矛盾、state 与锁的 save_id 一致、以及协议记录的存档路径与实际路径一致、锁文件身分（设备与 inode）与记录一致（后两项即可发现整档复制或同槽替换锁文件）。这次查看不取 SAVE 锁、不写任何文件、不修复协议，也只是观察，不授权提交；输出始终保留 `consistency: unverified` 与 `write_capability: unverified`；协议状态处于可写语义（ready、已收尾的 complete、未写目标的 failed 才可提交；active、in_doubt 或自相矛盾的遗留态先 `recover`）；schema 11、已获准真实写入、身份严格匹配、遭遇明确结束、受保护目标集合可枚举且文件齐全。缺任何一项时，预览照常可读并给出 `submission_binding_reason` 具体原因，不发摘要；协议里还有未完成操作时先运行 `talkdnd advancement recover` 显式处理。未登记或不明的遭遇只显示状态提示，身份未核对时也可查看有可信来源的升级资料。缺少可信职业或等级时会说明原因并停止。

### 只读选择校验

玩家显式给出本次机会和唯一候选后，同一条命令用三态内核出具可解释的资格结果：

```sh
# 专长候选（目录里的精确 ID）
talkdnd advancement identity-preview --level-up <角色> \
  --select-opportunity ability_score_improvement_or_optional_feat \
  --select-feat <专长 ID>

# 属性提升候选（恰好 +2：一项 +2 或两项各 +1）
talkdnd advancement identity-preview --level-up <角色> \
  --select-opportunity ability_score_improvement_feat_or_other_qualified_feat \
  --select-abilities str+1,dex+1

# 未知条件由 DM 单独确认（依据非空；确认不能替代玩家选择）
… --dm-confirm "DM 核对：该角色此前未取过专长"

# 未识别专长声明来源（授权目录的包 ID）
… --select-feat <专长 ID> --select-source srd-5.1-feats
```

规则与边界：

- 每个资格条件逐条给出 `met` / `not_met` / `unknown`，并附来源与版别（2014/2024）。机会 ID 按精确字符串比对；专长 ID 只接受目录的精确小写 ID，别名、显示名与越界数值一律拒绝。
- 来源按规则集加载边界隔离：只打开本版已授权目录（SRD 目录；FULL 规则集另加同版已解锁内容包）。目录里已识别的专长若与显式 `--select-source` 声明冲突，一律拒绝；未识别专长的授权只能由落在授权范围内的声明给出。
- 已知非法优先拒绝：声明了授权范围外的来源（错版目录、任何 FULL 来源之于 SRD 规则集、未解锁的同版 FULL 包）、前提等级、属性 20 上限、总量非 +2、机会不授予该候选形式。已知非法与未知并存时同样拒绝。
- 未识别专长缺少来源声明、或声明的来源无法在本机核对时，授权保持未知并**直接拒绝**——DM 确认不能补足授权，也不能让手动标记绕过未独立通过的条件。
- 重复按两版 SRD 的通则与目录条目证据判定：缺省每项专长只能选取一次，例外须来自该专长描述。目录条目已保留描述且无重复例外时，角色已持有即已知重复（`not_met`），DM 确认不能覆盖；条目 `repeatable` 字段明示可重复时，已记录的此前选取不非法；`repeatable` 带附加条件、条目描述未保留（提取完整性未知）、未识别专长或旧档无结构化角色卡时保持 `unknown`，需 DM 非空确认才能继续并永标未验证。
- 其余未知条件（历史选择、子职特性、目录外内容等）只有在 DM 用 `--dm-confirm` 单独给出非空依据时才继续，结果标 `not_program_verified: true`，不会转为已验证。
- 目录里找不到的专长只有在机会、声明授权与重复三项条件各自通过后才标 `unverified_effects_manual`（未验证、效果手动）；三项条件未全过时标记不给。
- 校验全程只读：成功、输入错误与拒绝都不写任何文件；属性提升与专长效果都不由本入口应用，派生数值、提交与回退由后续任务接线。旧档（仅 Markdown 角色卡）的历史选择保持未知，由 DM 确认后继续。
- 遭遇状态、身份绑定与一致性边界沿用预览的输出；提交前的重新校验由成长提交任务负责。

### 只读派生候选（可审阅差异）

选择校验通过后，同一条命令加 `--derive` 会基于已验证的选择生成派生候选——每个值都带处置结论（`auto` / `keep` / `dm_review`）、理由与来源。依旧不写任何文件、不应用任何效果：

```sh
talkdnd advancement identity-preview --level-up <角色> --derive \
  --select-opportunity ability_score_improvement_or_optional_feat \
  --select-abilities str+2
```

可靠性规则：一个值要被提议为 `auto` 更新，需要两件事都可证实——当前值与程序自身在当前等级的推导一致（可复算吻合），**且**数值形态背后的来源有据可查（职业熟练表、存档中的实际已选/授予记录、武器熟练、或卡片完整的升级记录链）。只看数值不算证明：手改或物品加值碰巧等于「属性调整值+熟练」的条目会在熟练提升时被错误抬高，因此一律原值保留并说明原因。两个载体（Markdown 卡与结构化角色卡）对同一字段都有记录却不一致时，不选边——该字段保持原值并交 DM（包括攻击 `to_hit` 与其依赖的属性）。逐类边界：

- **等级与熟练**：等级由已核对的当前等级推进；熟练加值只在当前值符合职业表推导时更新。
- **属性**：只改已验证选择点名的属性，且不超过 20 上限。Markdown 卡与结构化角色卡分数冲突的属性（手改或来源未知）保持原值。
- **HP（最大值）**：只在完整平均链可证实时更新——1 级须符合建卡公式（生命骰 + 体质调整值）；2 级以上要求「升级记录」里 2 级到当前等级每级恰有一条平均模式记录，逐级的增量、体质与累计值全部吻合、最后一条的累计值等于当前 HP、且其体质仍与当前体质一致。两个载体的 HP 不一致时同样保持原值并交 DM。新等级增益 = 生命骰平均 + 新体质调整值（至少 1）；选择提高体质时，按体质调整值变化的追溯规则，已获的每个等级再加差值。混合历史（较早掷骰或自选）、缺档、重复或矛盾记录、两个载体 HP 不一致、最后升级后改过体质，都保留原值并交 DM；同样的载体冲突规则适用于熟练、豁免、技能、攻击、施法与资源最大值。
- **豁免**：熟练来源是职业熟练豁免表。表内的条目按「属性调整值+熟练」核对后更新；表外的条目（手改或自定义记录）即使数值碰巧等于该形态也保持原值。
- **技能**：熟练来源只认角色自己的明确授予——身份已核对的结构化角色卡上可解析的精确背景/种族 ID 授予。职业可选清单只说明角色能选什么、不说明选过什么；存档里的建卡状态（`chargen.json`）只带显示名、无法可靠归属到本角色（同名草稿、同名重建残留都会误认），因此不作为来源。没有可核对授予的技能即使数值等于「属性调整值+熟练」也保持原值（dm_review）。专精形态（属性+双倍熟练）没有存档记录，无法与手改加值区分，一律交 DM。
- **攻击**：`to_hit` 按武器熟练核对——已知武器用职业武器熟练数据，徒手按生成器规则视为熟练；已知的非熟练武器按「属性调整值」核对。数值对不上（魔法武器加值、手改）或武器来源不可核对（自定义条目）保持原值。派生还依赖攻击所用的属性：两个载体对同一攻击的属性记录不一致时（即使 `to_hit` 相同），该攻击保持原值并交 DM。
- **施法**：attack/DC 按施法属性与熟练核对，且块内记录的施法属性必须与职业数据一致。手改或多来源施法保持原值。
- **资源**：只提议 `max` 变化，且要求当前 `max` 与职业表推导一致；生命骰数量按等级核对。自定义资源、手改值保持原值。**全部 `current`（已花次数）与 die 字段永不进入候选。**
- **永不触碰**：法术列表、战斗引用（actions/features）、手动效果、当前遭遇与战斗状态。专长的完整效果不在派生内，列为待 DM 处理项；新职业特性、新法术位容量、子职选择同样进入 DM 清单。
- 活动或无法核实的遭遇时仍可生成候选供审阅（`encounter_gate: active_or_unknown`），但提交会被既有生命周期门阻止。
- 同一候选重复计算结果逐字节一致；每个 `auto` 条目带绝对前值/后值，未来应用方必须核对前值，重复应用不会叠加。候选与提交分离：本入口不应用、不持久化、不迁移、不恢复；候选的应用与提交重验见下一节的成长提交入口。

### 成长提交与显式恢复（D 协议）

只读链审阅满意后，把同一次玩家显式选择经 D 协议恰好提交一次。前提：存档已完成 schema 10→11 身份迁移（协议控制文件与角色 sidecar 已存在）、该角色身份绑定严格匹配、且机器在获准的本地 Linux ext4 上（Windows、网络盘、同步目录一律拒写；旧式无结构化角色卡的角色暂不支持提交）。

**第一步（只读，拿提交绑定）**：

```sh
talkdnd advancement identity-preview --level-up <角色> --derive \
  --select-opportunity <机会 ID> \
  (--select-feat <专长 ID> [--select-source <包 ID>] | --select-abilities str+2) \
  [--dm-confirm "DM 核对依据"]
```

记录报告里的 `submission_binding`（`sha256:` 摘要；只有上面四项前提都满足时才会出现，否则报告只给 `submission_binding_reason` 原因）。它同时绑定你审阅的报告内容和存档的受保护文件字节。

**第二步（提交，恰好应用一次）**：

```sh
talkdnd advancement submit --level-up <角色> \
  --select-opportunity <机会 ID> \
  (--select-feat … | --select-abilities …) [--select-source …] [--dm-confirm …] \
  --preview-id <第一步的摘要> \
  [--milestone --reason "<剧情节点>"]
```

提交边界：

- 提交在 SAVE 锁内重新执行整条只读链并重算绑定摘要，发布候选由锁内这次重验重建（先复核准入、身份、规则、授权、资格、派生、遭遇与完整绑定，再构建候选）。预览之后角色卡、进度、日志、遭遇、规则来源或运行环境准入有任何变化，`--preview-id` 都会失效并拒绝（只报「绑定变化，原因未知」或「锁内重验失败」），不写任何文件——此时重新预览再提交。
- 遭遇未明确结束（活动遭遇、待确认反应、未结清的计时交接、无法核对归属或已损坏的遭遇）只允许预览。DM 先用 combat-sim 的 `encounter close --reason "<原因>"` 结束（旧遭遇先 `encounter register` 核对归属，再用 `close --confirm-legacy`），然后才能提交。
- 只有派生标记 `auto` 的值被恰好应用一次：等级、熟练加值、已验证的属性提升、可证 HP 链、豁免、技能、攻击 to_hit、施法 attack/DC、资源 `max`。`keep` 与 `dm_review` 的值原样保留——手改值和来源不明值不会被覆盖。已花次数（资源 `current`）、法术列表、combat 引用和手动效果不动。
- 选定的专长 ID 记入结构化角色卡的专长列表；重复是否合法只由选择校验判定——规则数据明示可重复的专长可以再次选取（角色卡会记录每一次），只许一次的已录专长和条件无法核实的专长会被拒绝；未识别专长标 `unverified_effects_manual`，效果由 DM 手动落实。
- XP 不低于当前等级门槛才能提交；重大剧情节点用 `--milestone --reason`（XP 提到新等级门槛并记账，同一剧情节点只用于一次升级）。提交不减 XP，与既有规则一致。
- HP 未自动更新（链不可证）时，升级记录写「HP 未自动更新」行，之后的 HP 派生保持 DM 核对边界。
- 队伍状态（`combat/party-state.yaml`）只写入本次审阅过、且队伍现值与审阅前值一致的项目：最大 HP 与生命骰等资源 `max`。满血的当前 HP 跟随新上限；受伤成员的当前 HP 保持绝对值；已花次数 `current`、`recharge`、其他成员一律不动。角色卡与队伍不一致（例如手改过队伍上限）时保留队伍值并列为人工项，不按角色卡重设。资源 `current` 永远不会被截断：若新 `max` 低于队伍现有 `current`，该资源保留原值并列人工项。队伍状态按既有版本规则处理——v1（无长施法回执）与 v2（带回执）都可正常提交，回执原样保留；未知版本或不一致的回执组合拒写。
- 成功输出前后差异、逐项来源、DM 确认依据和需要 DM 手动完成的项；失败输出已写/未写阶段、备份与操作证据位置，不自动重试。
- 旧 `talkdnd level-up` 命令保持既有行为不变，两条路径互不影响。

**失败或中断后的显式恢复**：

```sh
talkdnd advancement recover                 # 只读检查：原操作、阶段、备份与证据位置
talkdnd advancement recover --choice rollback --confirm   # 由人显式选择：回滚到前像
talkdnd advancement recover --choice continue --confirm   # 或：继续到目标
```

恢复先保护当前树并建立恢复工作证据，再逐文件执行人的选择；不自动续跑或重放。当前内容既非前像也非目标（之后有手改）、证据未知或损坏、重复恢复时按契约停止并交人工合并。确认恢复同样只在获准环境执行；未准入环境拒绝写入。

- **AC**：装备中的护甲（基础值 + 敏捷，按上限）+ 盾牌 +2 + 物品 `ac_bonus` + 防御风格 +1（穿护甲时）；不穿护甲时用 `ac_base`（无甲公式或迁移时的原 AC）。
- **攻击**：每件装备中的武器生成一条攻击（熟练按职业武器熟练、灵巧取高、远程用敏捷、魔法加值），可双手武器另生成 `<id>-2h`。非武器攻击（徒手、法术、天生攻击）原样保留。
- **战斗风格**：箭术 +2 命中（远程）；对决 +2 伤害（单手近战）；巨武器战斗在双手近战攻击上写 `reroll_damage_below: 2`（2014）或 `damage_die_min: 3`（2024），combat-sim 掷伤害时自动执行。
- 短休恢复短休资源，并可花生命骰恢复 HP，掷骰记入日志。长休回满 HP 和资源，清除临时 HP 和死亡豁免。2014 恢复生命骰总数的一半（向下取整，至少 1），并在 DM 用 `--food-and-water` 确认进食和饮水后降低 1 级力竭。2024 恢复全部已花费的生命骰，并降低 1 级力竭。短休和长休都会清除倒地（`prone`）；其他无时限条件不会自动清除，需用 `char <名字> condition remove <条件>`。
- **伤害**：先扣临时 HP；0 HP 时再受伤记一次死亡豁免失败；一次伤害溢出 ≥ 最大 HP 即死亡。

## 日志与存档校验

每条 `char` 命令（batch 也是一条）在最新会话日志写一行 `角色 <名字>：…`，金币走 `progress.yaml` 记账（`战利品/花费…` 行）。命令写完文件后更新存档校验清单（`integrity.yaml` 也跟踪 `sheets/*.yaml`），所以 `talkdnd check` 的对账能通过。batch 是原子的：任何一项出错，什么都不写。

## 迁移旧存档

旧角色卡第一次用 `char` 时自动迁移：数据块成为 yaml 的 combat 部分，其余正文原样保留，已有武器攻击变成「已装备」物品。迁移不改数值。

护甲与 AC：原卡正文里写到的护甲和盾牌（不算熟练项、法术行）会变成「已装备」物品，前提是它们能算出原卡的 AC（正好相等，或多 1 且原卡写了防御战斗风格，这时风格也一并记上）；之后 AC 由物品重算，`ac_base` 只是无甲 10 + 敏捷。算不出来（没写护甲、写了未知护甲、数值对不上）就保留原 AC 作为 `ac_base`，并记 `ac_base_has_style: true`：原 AC 被当作已含战斗风格，之后 `set fighting-style defense` 不会再 +1。要让 AC 改由物品计算，就 `item add` 并 `equip` 实际护甲。之后用 `char … set` 补缺的栏目（战斗风格、背景装备与金币等）。

## 程序做不到的

写进 `dm_notes`（`char <名字> dm-note "…"`）：剧情特殊效果、临时裁定、书里有但数据没有的特性。不要把能用命令表达的东西写进备注。

## 命令速查

见 `AGENTS.md`「角色卡数据」，或 `talkdnd char <名字> --help`。
