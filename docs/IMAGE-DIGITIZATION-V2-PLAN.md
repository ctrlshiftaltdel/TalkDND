# TalkDND 图片数字化与资产 v2 精简方案

2026-12-25 · 只读基线 `0b4fe0f055fe5d56956b4aea406aea1e83693f69` · Phase 6A–6D 均待实施。下文区分仓库实测、试点报告、拟议接口与预算。**当前禁止删 PDF。**

## 1. 目标、基线与三级决策

保留 1 个 core、7 个独立冒险、13 份书清单、6 个 FULL pack。纯插画全部语义化，首批精修 30–50 张战术图，其余地图保留可读 WebP 并补拓扑。每份玩家输出都需绑定当前内容、渲染器和独立复核结果。**core 成品必须小于 52,428,800 B**。内容、安全或硬体积门禁未通过就留在 v1。

### 1.1 可复算的账本

以 `Cargo.toml` 的 1.27.0、`LetsPlay/assets-lock.json` 的 `2026.12.24-v1` 和实际代码为准。Plan A 的 1,601 张是早期快照。锁文件原始 SHA-256 为 `09442c0469d0c551131c6c19b782670eb823340b4b32d1df4b7251189fe9734d`。已对照锁中 8 个 ZIP、13 份 manifest 和 6 个 pack 的摘要，遍历中央目录、索引引用及 7 份 handouts。未逐页复读 PDF，未执行安装或 CI。

- 本地 15 个 PDF 共 1,377,213,159 B（1.28 GiB）。Plan A 基线 4,623 页，13 本发行书清单与正文锚点总数均为 3,856，另 2 本 SRD 共 767 页只做对照。6A 重新按书计页。
- ZIP 实长 136,507,240 B（130.18 MiB），锁声明解包 162,508,640 B。按中央目录压缩后长度汇总，1,698 个 WebP 共 127,932,503 B（122.01 MiB，93.7%）。其他成员 8,232,527 B（7.85 MiB），归档开销 342,210 B。
- **v1 标签** B 为 544 个 illustration + 543 个 art，合计 39.01 MiB。A 为 405 个 map_or_diagram、25 个 map_dm、181 个 map，合计 83.00 MiB。7 本冒险的 724 个 YAML 条目均能按 ID 和路径匹配，710 dm、14 player，后者全在 Keys。只有 `p0020 ↔ p0020-player` 显式互指，另外 13 个 player 没有 dm_path。合并这一对后暂得 1,697 个对象，禁止按页码或后缀继续推断配对。

| 包（冒险省略 adventure-） | v1 ZIP MiB | WebP MiB | B / A 文件数 | v2 ZIP 预算 MiB |
|---|---:|---:|---:|---:|
| core | 67.11 | 61.61 | 544 / 430 | ≤42 |
| candlekeep-mysteries | 4.56 | 4.19 | 106 / 6 | ≤1.8 |
| curse-of-strahd | 7.43 | 7.04 | 17 / 37 | ≤5.8 |
| journeys-through-the-radiant-citadel | 4.46 | 4.10 | 130 / 7 | ≤1.3 |
| keys-from-the-golden-vault | 15.81 | 15.50 | 68 / 41 | ≤6.5 |
| storm-kings-thunder | 7.12 | 6.63 | 69 / 38 | ≤4.5 |
| the-wild-beyond-the-witchlight | 8.62 | 8.22 | 86 / 26 | ≤4.8 |
| waterdeep-dragon-heist | 15.09 | 14.70 | 67 / 26 | ≤8.3 |
| **合计** | **130.18** | **122.01** | **1,087 / 611** | **≤75.0** |

只计新 8 包。若仅替换 B，按 A1–A3 平均 1,526 B 估算，合计 `(136507240 − 40904041 + 1087×1526) / 2²⁰ ≈ 92.76 MiB`，core 为 `(70364994 − 20464701 + 544×1526) / 2²⁰ ≈ 48.38 MiB`，尚未计入新增元数据、例外保图和索引差额。core 达 42 还需净省约 6.38 MiB，先复核两版 DMG 的 A 类（约 25.57 MiB）。报告中的 428/183、56 MiB、27–35 MiB 来自比例与均值假设。benchmark_poc.py 用 WebP 文件长度对比紧凑 JSON 的 zlib 长度，不能直接作为 ZIP 节省量。

### 1.2 试点复核与裁切修复队列

依据 `.local/img-digitize-poc/` 下 `CLEANUP-AND-IMG-POC-REPORT.md`、`render_map_svg.py` 及 `samples/` 全部 5 个 JSON 和 4 个 SVG。v0.1 只作迁移及负例。

| 样本 | 证据 | 必须关单 |
|---|---|---|
| A1 / A2 / A3 | visual_prompts.json 三例压缩约 1,665 / 1,652 / 1,261 B。MM25 p.38、p.198 在清单均属 A，WDH p.193 属 B。A2 `p0198-a1` 按报告主体被裁掉 | 回原页重取主体、随从、道具、构图与光色，分离图注。A1、A3 作生物和物品对照，逐项签核 |
| B1 | Keys p.20 双 WebP 合计 1,000,472 B，JSON 约 2,218 B。实际 4 层 20 房、7 个 secret portal、1 个 secret trap、10 个 alarmed portal、6 条 links。玩家 SVG 去掉了 S/T/警报字样，仍含来源、层标题及标签 | 对照原页逐边核验，补明确起点和外部出口。通风口、天窗不可当普通墙门。两种旧 ID 保持各自权限 |
| B2 | WDH p.224 JSON 约 1,894 B。五层实数 3+3+5+6+4=21 房，报告写 19。DM SVG 有 21 个 room-id，玩家 SVG 仍有 21 个 room-name。6 条 links 并非全有反向记录，floor_1 的 (10,3)–(11,3) 门未落在单条承载墙上 | 复核区域与子区口径、门墙及楼层方向，独立绘出应有邻接表。玩家 SVG 禁止房名和编号 |
| C1 | CoS p.79 保留 141,320 B 原图的可读替代和约 1,316 B 拓扑。10 节点、7 边，按原字符串比对有 13 个不同端点值未精确命中节点 | 拆复合目标，登记跨图出口与未知高差，悬空端点清零 |
| C2 | CM `p0063-a1` 标成 B/art。报告指右缘截字且底部第三副歌整段缺失，JSON 有 29 行含空行，压缩约 864 B | 回 p.63 全页双录，逐字符和分节比对，核对有意留白。禁止用 DM 解答补入原谜面，29 行仅作差异提示 |

**v1 断链队列。** 扫描 `img/[a-z0-9_-]+\.webp` 后补 `index/` 对照同书 files。正文有 1,698 个 Markdown 图引用，index.json 1,144 次中 9 次未命中，index.md 981 次中 15 次未命中。6 个 pack 内 .webp 共 1,931 次（含 index.images 974 项）。structured.json 无 .webp，实际是 version=1、source.path/content_digest、标题、页码与锚点。正则只定位疑点，6A 结构化复核，不能据此断定少了 15 张独立图片。

- 两索引共有 9 项，省略目录和扩展名。PHB14 `p0280`，DMG14 `p0212-a2`，PHB24 `p0037-a1 p0038-a1 p0038-a2 p0225-a1`，DMG24 `p0002 p0003`，MM25 `p0201-a1`。
- 仅 index.md 多出 6 项。Keys `p0020-00 p0206`，Storm `p0030-00 p0161-00 p0206-00 p0229-01`。逐项登记旧引用、原页框、现存对应项或重提 ID、理由、复核人及输出摘要。旧别名才重定向，缺图就补，确认无信息的空块才撤销坏链接并保留核销记录。

### 1.3 分级顺序

先拆同页多图、拼接跨页、核对双版本，保留来源与对象的多对多关系。低置信、复核分歧、存在无法解释的文字或符号时保图、仅 DM、待复核。按以下顺序判定。

1. **Tier 3 · verbatim_handout**。文字、顺序、藏头、留白或符号构成线索时优先。仅当逐字双录一致且版式无意义才可用纯文本。版式、印章或空间排列有意义时保 WebP + 手录文本。非文字谜图保图并登记可见符号或区域，禁止生成图补字。
2. **Tier 2 · map-25d**。可定标正投影方格、层间关系清楚、可逐点复核且进入首批名单的战术图必须精修。先 B1/B2，再按已有玩家版、已接战斗遭遇、压缩字节降序、书 ID 和页码排序补足 30–50 张。几何、连通、视觉、防剧透均通过才可去原图。独有叙事或战术细节无法保留则降 Tier 3。
3. **Tier 3 · webp + topology**。未排期网格图、斜视剖面、世界/区域图、无法定标图、关系与机关图，保留原页重提的可读位图和有依据的图结构。未知关系不补边。独立玩家地图同样保图，经新复核才能发牌。
4. **Tier 1 · visual_prompt**。其余生物、NPC、物品、场景及有意义的装饰插画全部抽取。含文字、机关或依赖精确外观解谜者先分离信息图走第 1/3 条。不可舍弃的艺术细节加保真原图。完全重复者可共享对象，逐个保留来源与页锚。语义描述无法恢复原像素，另行归档原件。

## 2. 正式数据契约与校验顺序

附录 A 提供可直接提取的 JSON Schema 2020-12，覆盖 v2 manifest 和四种新 JSON。**结构校验与以下语义断言同时成立才算有效。** 版本分别管理。旧书继续使用现有 manifest=1；新书 manifest=2，独立 JSON 各从整数 1 开始，用 kind 分派。拒绝 v0.1、未知字段/版本、重复键、错误类型和尾随数据。禁止使用宽松默认值补权限。读取前检查 UTF-8、文件长度（单个新增 JSON ≤16 MiB）、嵌套深度 ≤32、计数及整数溢出。禁止 NaN、浮点坐标、指数形式与未配对代理项。字段空值严格区分两类：**必现可空键**（`source.{legacy_id,legacy_sha256}`、`permit.image_id`、`asset.player`、`prompt.cannot_replace_reason`、`node.{level,elevation_ft,external}`、`edge.delta_ft`）必须显式给出 `null`，不得省略；**条件省略键**（`manifest.{edition,book_kind,combat_coverage}` 与 `image.{title,dm_path,player_path,native_player_path}`）无值时必须省略该键、严禁写出 `null`，Rust 对应字段必须标注 `#[serde(skip_serializing_if = "Option::is_none")]`。新 ID 采用现有 chargen::valid_id 约束，跨书以 (book_id,id) 定位。禁止路径来自自由文本。

### 2.1 book.manifest.json

- v1 的 ManifestImage.path 为必填字符串，verify_book_in_tree 核对 path、dm_path、player_path、native_player_path 都在 files 中。v2 保留 **images[] 只描述实际位图**，新增 asset_id 反链。tier 沿用 A/B，visibility 沿用 dm_only/player。实测尺寸、文件大小、WebP 解码结果须一致。成对路径必须同对象、方向正确、双向一致，单独玩家图不虚构原图。纯 JSON 对象没有 images 行，不给 path 填空串或 JSON。
- **assets[] 是逻辑目录**。id 优先沿用旧 DM ID，独立玩家图沿用原 ID。page 为第一页，sources 按阅读顺序存 1 基 PDF 页号、旋转后原页左上原点的百万分比框 [左,上,右,下]，边界严格递增。legacy_id 与 legacy_sha256 同空或同有，摘要取 v1 解压后文件，新增对象用 null。别名可映射多个对象，查询遇歧义必须选精确 ID。以来源集合覆盖 v1 的全部 (书,ID,页,摘要)，合并不得把 DM 权限赋给玩家。PDF 摘要和裁切证据保存在私有台账。
- 每个 asset.path 是相对书根的真实 JSON 文件。正文引用使用逻辑 ID，公开入口另走 player.id。位图 ID 允许和本对象的逻辑 ID 相同，跨对象冲突拒绝。image_ids 与 images.asset_id 互为全集。所有 JSON 的 book_id、asset_id、page 与清单匹配。单书 ID 唯一，页码在 1..source_pages。每个逻辑对象仅一个主表示，辅助图由 image_ids 串联。文件路径入 files，聚合 JSON 允许多对象共享且按 asset_id 精确取一条。禁止孤立记录、未声明文件、重复实物路径和跨书路径。
- rules 必须有 edition 与 book_kind，无 combat_coverage。adventure 必须有 combat_coverage，无规则书字段。保持 Keys 的 partial、10 个遭遇及其版本和缺口，其他六本 none。6 个 pack 在书目录外，只入锁。manifest 不列自己。拒绝绝对路径、空段、点段、反斜杠、冒号、控制字符、大小写冲突、Windows 保留名和尾点空格。新增路径限小写 ASCII 安全段；保留原书名含空格的旧正文路径。

| 逻辑 tier / kind | 文件（相对书根，尖括号为稳定 ID） | 额外约束 |
|---|---|---|
| 1 / visual_prompt | `index/visual-prompts.json` | 每书一份 entries 按 asset_id 排序。通常无图，cannot_replace_reason 非空必须留 DM 图。player=null |
| 2 / map-25d | `index/maps/<id>/map-25d.json` | 合格纯矢量无位图。可发牌时输出 SVG，禁止持久化双版 SVG 入包 |
| 3 / topology | `index/maps/<id>/map-topology.json` | 至少一张 `index/img/<image-id>.webp`，玩家必须有独立审核的 player 图。原生玩家图可单独存在 |
| 3 / verbatim_handout | `index/handouts/<id>/handout-text.json` | layout_required=true 必留图且玩家只可用独立玩家图，否则可发 TXT |

### 2.2 四种表示

**visual-prompts**。entity_id 为稳定的书内实体检索键，允许同实体多图，不作为路径。由试点 samples 改 entries，monster 归 creature。anatomy_and_scale、materials_and_colors、gear_and_pose、lighting_and_mood、composition 分别描述可见形态和比例、材质色彩、装备动态、光色气氛与景别空间。无可见证据用明确的“未显示”，不得臆造规则或身份。dm_narration_cn 为可由 DM 选读的中文感官描写，排除身份反转、数值、秘密和答案。reconstruction_prompt_en 供 DM 主动取用，保留主体数量、相对位置、视角和背景限制。两字段独立审核，均无自动公开权。WebDND 按实体/页码查记录，禁止自动向第三方发送提示或图像。

**map-25d**。一个 map 对象的 asset_id 即 map_id。各层独立局部坐标，左上 (0,0)，向右 x、向下 y。1 格固定 8 tick，水平距离单位为 grid_unit_ft/8 英尺，north_dir 指北，z 为相对基准的有符号英尺。层高为净高，不能代替楼层高差。未量得尺度或关键高度则回 Tier 3，禁止默认全是 5 ft。层内坐标落在 [0,8×cols] × [0,8×rows]。层、房间、墙、门、物件与连接均用稳定 ID。每个可绘对象强制 secret，笔记和自由标签始终私有。

- rooms.polygon 省略首尾重复点，屏幕坐标顺时针，非零面积、无自交、同层内部不重叠，允许共边；房间 `id` 禁止使用保留值 `outside`。复杂孔洞拆成相邻子区。墙为完整线段，先画连续墙；**公开墙体（`secret=false`）不得延伸覆盖隐藏房（`secret=true`）外轮廓，须在公开/私室交界处分段拆分（公开段 `secret=false`、密室段 `secret=true`）**，避免玩家投影暴露隐藏密室空腔轮廓。portal 在同层 wall_id 上，两个端点共线且投影区间包含于墙，非零长、开口不重叠。rooms 为门两边房间 ID，外部用保留值 outside，禁止两端相同。开口须与两侧边界吻合。secret_door 必须 secret=true，locked、alarmed 必填；公开门（`secret=false`）禁止连接隐藏房。
- features.rect 为 [x,y,w,h]，宽高正且完全在界内。trap、alarm 强制私有，即使错标 false 也要拒绝输入。天窗用 feature，穿层通道用 link。links 归并到地图顶层，from/to 都含 level、room、pos，落点必须在对应房间内或边界。both 一条记录展开两向，forward 仅正向。禁止重复逆边和矛盾方向，跨层用实际高差，外部去向无法闭合就改拓扑。
- Rust 用扩大整数做叉积、点在多边形内及相交测试。构造房间邻接图，按门、跨层边、锁与秘密分别验证可达集。将来由只读适配器提供层、阻挡线、格心占用、门户及有向边给 WebDND 或 combat-sim 调用方。v2 不写场景 YAML、不推断视线或战斗规则，不改引擎。

**map-topology**。nodes 和 edges 的 ID 在图内唯一，端点只能引用本图节点。跨图用本地出口节点的 `external: {asset_id, node_id}` 指向同书已登记的另一资产（禁止自指）：目标为同书 `map-topology` 时 `node_id` 必须匹配目标 `nodes[].id`，目标为同书 `map-25d` 时 `node_id` 必须匹配目标任意 `levels[].rooms[].id`；复合端点拆分。未知层/海拔/高差用 null，禁止用 0 伪装未知。delta_ft=目标海拔−起点海拔，已知则逐边校验，双向反转符号，闭环已知高差和为零。孤点和分量需有原图依据，空边只允许经复核的独立地标图。无依据不算距离。dm_notes、secret 节点、边与关联关系均只供 DM，玩家端不取整个图。

**handout-text**。language 为语言标签。verbatim_text 逐行保留大小写、标点、前后空格、空行与分节，行内禁 CR/LF，禁止 trim、自动纠错及 Unicode 归一化。line_count 等于数组长度。以 LF 连接，再按 final_lf 附加一个 LF，取无 BOM UTF-8 字节的 SHA-256 为 text_sha256。dm_clue_mapping 以 1 基闭区间引用行，校验 first≤last≤line_count，仅供 DM。玩家端仅显示复核通过的文本，Web 用 textContent + pre-wrap，禁止解释为 HTML/Markdown。符号或版式不可编码时须留原图并标明依赖版式。

### 2.3 SHA-256 绑定与构建顺序

1. H 表示原始字节 SHA-256 的 64 位小写十六进制。先定稿正文和 index.json。沿用 asset.rs::compute_content_digest，收集 index/ 直接子项中**全部** `*.pages.md` 及 `index/index.json`，按书相对路径的 UTF-8 字节升序，逐项拼接 `path || 0x00 || ASCII(H(file)) || 0x0a`，再 H。v2 每本要求恰一份页码正文。
2. 仅上述输入决定 content_digest。替换 Markdown 引用或 index.json 字段必须重算；仅调提示词、几何或 WebP 且上述输入字节不变则指纹不变。structured.json.source.content_digest 必须等于重算值。index.md、structured.json、四类 JSON、图片、handouts.yaml、战斗文件、manifest、pack、ZIP、lock 均不直接参与。每个受管书文件单独入 files={相对路径:{sha256,bytes}}。
3. player 为 null 即无公开权。否则显式指定 **独立可发牌 ID**、format、renderer、image_id、input_sha256、output_sha256。SVG 用 map-svg-1，TXT 用 text-lf-1，二者 image_id=null。WebP 用 webp-clean-1，image_id 必须指同一对象的已复核 player 图。ID 不得与 DM 入口相同，独立原生玩家图可沿用本身 ID。公开 ID 只用中性编号，禁止实体名和房号。
4. 定义 frame(x) 为 UTF-8 字节长度的十进制 ASCII、单字节 0x3a、再接原字节。依次对固定串 talkdnd-player-1、book_id、asset_version、asset.id、player.id、format、renderer、image_id（null 用空串）及所有输入文件的「书相对路径、H(file)」逐字段 frame，拼接取 H。输入为主 JSON 和 image_ids 对应的所有文件，路径去重按字节升序。结果即 input_sha256。output_sha256 为实际获准公开的最终字节 H。先渲染再双人审阅，绑定二者与审核记录，最后写入许可。只改私密内容也使输入授权失效，重新审定后若公开内容相同则输出摘要应相同。禁止把许可、manifest 自身或覆盖文件纳入输入形成环。
5. 生成只读 handouts、汇总 files、写 manifest、用现有引擎重建 FULL，最后打 ZIP 并写锁。锁固定 ZIP 原始 bytes/sha256 和解压成员长度之和，逐书锁定 manifest 原始摘要及 pack 字节数与摘要。安装按相反方向验证，离线 verify 从受信锁与已装文件开始，不信本地自报摘要。私有 QA 记录另外绑定源 PDF、页框、候选文件、最终 manifest 和 ZIP 摘要，不入包、不回写被散列文件。

## 3. 客户端与开发工具改造

### 3.1 版本、安装和回退

| 组合 | 预期行为 |
|---|---|
| 1.27.0 + 随附 v1 锁 | 主分支原 URL 仍可下载 8 个 v1 包，离线目录同时有两代时依旧按名称与摘要取 v1 |
| 1.27.0 + v2 锁 | 保持锁 schema=1，min_cli_version 阻断安装。旧 manifest 解析器也拒绝 v2。不得仅替换旧程序的锁 |
| 新 CLI + 可信旧锁 | 原 v1 解析与安装测试继续通过。v1 书不被就地改写，跨版本私有覆盖不直接授权 |
| 新 CLI + v2 锁 + 旧安装 | asset list 显示 update_available，旧书与新锁不匹配时提示安装，禁止静默当已验证或退回 PDF 识别。只升级选定包，未变包可锁旧版本 |
| WebDND | 以可信 catalog 固定锁快照，服务端实现双读并验证同一组测试向量。未支持 v2 时仍固定 v1。按 manifest_schema 和 kind 分派，拒绝未知格式，浏览器只收获准结果 |

- **LetsPlay/assets-lock.json** 延续 schema_version=1，保持全局唯一 bundle、book、路径。每个包只列一个活动版本。新 catalog_version、bundle.version、book.asset_version 取实际日期加 -v2，更新 format=zip、bytes、unpacked_bytes、sha256、全部 books 摘要和规则 pack 四字段。新增可选 books[].manifest_schema，旧记录缺失只接受 1，新记录显式 2。拟以 1.28.0 为最早读写版，四 crate 同步版本及 CHANGELOG，若排期变化用实际首个兼容版本作 min_cli_version。不得以 1.27.0 标新包。
- URL 固定为 `https://raw.githubusercontent.com/ctrlshiftaltdel/TalkDND/main/assets/talkdnd-assets-<bundle-id>-v2.zip`。先把新 ZIP 以全新文件名并入同仓，再在 Actions 从最终 URL 回读、核验全部字节和离线安装，才切正式锁与程序。旧锁从基线提交按原始字节取出并核上文 SHA，避免 Windows 重新编码。**永久保留当前 v1 URL 和文件**。移除可缩小当前检出却无法释放既有 Git 历史，反而使旧客户端首次下载失效。仅在另案完成旧 URL 连续可用性与支持终止决策后再议清理。本方案不删、不覆写、不改历史、不用 LFS。已发布错误包只能回退配套程序/锁或发新后缀。
- **tools/talkdnd/src/asset.rs** 拆开共用的 SCHEMA_VERSION。LOCK=1、INSTALLED=1、BOOK={1,2}，保持 InstalledState 可读。validate_lock 检查最低版本、URL 与目标冲突。find_local_archive_in_dir 优先精确名，其余只按长度和 SHA 选择，错误精确名直接失败。verify_book_in_tree 先校验 manifest 原始字节，再分派旧类型或严格 v2 类型，统一返回 VerifiedBook。新增 `asset/visual.rs` 负责引用闭包、各类 JSON、解码、公开许可和来源校验。verify_bundle_tree 仍在暂存树要求声明集合与实际集合相等，保留 10,000 项、2 GiB 上限、链接防护、解包总长等值和冲突检查。
- **升级事务**。cmd_install 当前 all 先暂存全部再逐包提交。check_install_conflicts 主要遍历新目标，需另查 prev.files − staged.files，尤其被替换的旧 WebP。首个 v2 CLI 将经 §1 摘要核定的 v1 包 ID、版本、归档 H 和逐书 manifest/pack H 编成只读迁移表，仅用于识别旧文件，不加入活动目录也不解锁内容。按该表和旧 manifest.files 验证旧清单、归属及摘要，禁止仅按 installed.json 删除。未知、人工修改、路径冲突或链接一律停止并保留，--repair 不绕过移除保护。备份替换项、淘汰项和旧 installed.json，TxJournal 加提交阶段和旧记录摘要，日志落盘后才移动。复验再原子写 installed，写 committed 标记后清理。恢复时未提交还原文件与记录，已提交复验后清理，恢复失败冻结该包。支持旧日志先恢复。all 可部分完成到包边界，逐包列状态、可幂等续跑，禁止单包混版。回退优先独立干净根、旧程序与锁重装 v1，核对后切换，不用强卸载动存档。
- **library/books.rs 与 library/packs.rs**。scan_books 继续以 verify_managed_book 为准，保留 bundled_manifest / bundled_error 与 `bundled:<asset_version>:<manifest_sha256>` stamp。scan_and_register 禁止人工分类覆盖受管错误。读时实时验证，坏包清除陈旧授权，保留自导入和 SRD。安装记录损坏、事务未决或受管路径来历不清必须报错，禁止吞错后走普通书。start 及后台转换器继续排除受管书。直接调用 combat-sim 的并发读取无法受 CLI 写锁约束，升级期间停止该根的游玩进程。

### 3.2 查图、读描述与索引迁移

1. **制作端**以同一映射表重写 *.pages.md、index.json 的 maps/figures/art、index.md 和 handouts.yaml。保留真实图的相对 `img/…webp`，给索引项加 asset_id。仅语义/矢量的旧图链接原位改为带稳定 ID 的普通文本标记 `[asset:p0198-a1]`，保留原图注、次序与页锚，移除失效 img 键。没有旧索引项的也需由 assets 枚举。禁止把私有 JSON 当作 Markdown 图片、公开超链接或玩家载荷。正文除登记过的引用替换外按字节比较，正文修订另走 Plan A 审校。
2. **bookindex.rs** 保持 structured.json version=1，Entry 仍为 title/page/anchor，不内嵌正文、路径或提示。制作时抽取 derive 的纯函数，显式传最终两份输入，无 PDF、mtime 或临时 manifest 依赖。build_one/load_all 对受管书核对 version、书 ID/slug、source.content_digest、页界及 pN 锚，坏索引只提示 verify/install。按 manifest 的 ID 和页关联，多图同页列全，禁止取第一个。现有 index show/search 继续仅查标题。
3. **adventure.rs、bookindex.rs::Cmd、cli_dispatch.rs、cli_gate.rs**。拟增 `talkdnd adventure index assets <book> --page 198` 列 ID、页、类型、可用表示；`talkdnd adventure index describe <book> p0198-a1 --dm` 读叙述，显式 --prompt 才取英文提示，地图返回尺度、层和连接摘要。按 book ID 或 slug 精确解析，复用 index_dirs、verify_bundled_book_paths 和 load_verified_book_manifest。旧书只返回真实位图线索。冒险按页映回 sections，执行 ahead_of_progress、dm_only，歧义或进度未知也要求 --reason 并记 DM 审计。写日志命令按现有 section-write 取得 SAVE 锁，普通只读走 index-read。search 目前直接搜 Markdown，不自动把提示或隐藏笔记拼到结果。以上为 DM 操作，--reason 永远不能给玩家授权。
4. **FULL**。只读 `tools/combat-sim/src/content/full_pack.rs::read_input/collect_images` 已支持书根 book.manifest.json，存在 images 数组即优先使用且去掉 index/ 前缀，空数组也应明确保留。用无制作 manifest.json 的最终书树重建，杜绝旧路径回流。检查 rule_sections、章节、页码和正文映射前后等价，index.images 与实际保留的规则书位图集合相等，语义对象经 TalkDND 查。完整扫描 pack 内嵌 Markdown，不能只检查 index.images。

### 3.3 handout 防剧透实现

**信任边界。** 官方 ZIP 和 DM 安装目录内有私有正文。持有完整目录的人能直接读到它们。防护对象是 handout、玩家列表、日志中的揭示内容及 Web 玩家接口，禁止把 ZIP、目录、通用 CLI 输出或 DM API 暴露给玩家。WebDND 只在受信服务端校验、投影，独立玩家路由只返回当前团已揭示的公开字节。静态前端只能用预审后的分离产物，不可先下载私有数据再用 CSS 隐藏。

**注册与覆盖。** 现有 bundled_registry 从已验证 manifest.images 建表，非受管 build 才扫描目录及 player_caption。现有 show 会先调用 image_of 并可能直接 copy，mark 可借 crop 提升 DM 图。v2 必须在这些操作之前分派。

- 新增 `handout/public.rs`，受管 registry 从 assets 生成 DM 记录和单独的许可记录，使用类型区分 DmOnly、ApprovedRaster、ApprovedMap、ApprovedText。v2 的 index/handouts.yaml 建议 version=2，保留 book=slug，entries 为 {id,asset_id,page,kind,visibility}，仅位图可有相对 index/ 的 img，visibility 仍为 dm/player。不含自由备注和玩家标题。与 manifest 生成的入口集合逐项相等，否则拒绝；YAML 不能授予权限。原生玩家图只生成一条同 ID 公开记录。v1 YAML 与自导入走原解析器。禁止 --book 路径、符号链接或缺失清单绕到自导入。
- `.talkdnd/overrides/<book-id>/handouts.yaml` 的 v1 键为 id+file_sha256。保留原文件供回退，v2 用同目录 handouts-v2.yaml，键为 book_id、id、input_sha256、output_sha256、renderer。旧键仅保留 DM 备注，不直接迁移授权。已存在的降权与摘要不匹配的授权默认阻断，需 DM 在新版显式复核。无本地覆盖时仅使用本版双审许可。重复、冲突、解析失败一律拒绝。mark --dm 可降权，--player 仅能恢复已获许可的入口。**新版 CLI 对受管书两代均禁止用 crop 或 caption 将 DM 原图提升**。v1 原生 player 核验文件后可用。自导入书独立沿用 build、player_caption 和 DM 裁剪流程，保留 tests/cli.rs::handouts_player_safe_only 全部断言。仅允许确认未受管的本地书进入该流程，不能用于官方包或 Web 玩家服务。自导入玩家版由导入者负责复核。
- `handout show p0020-player` 只接受唯一公开 ID，`p0020` 必须拒绝。14 个 v1 公开入口全部重新审查，保留功能和 ID，缺一个即阻断发布。匹配失败不回显候选、路径、标题或秘密。--crop/--png 仅用于已许可的公开位图，先验源、剥元数据、再从公开像素裁剪/转码，禁止覆盖登记裁剪，检查有限数与真实尺寸。SVG/TXT 不支持这些参数时明确拒绝，不换 DM 图。新 CLI 的 v1 路径也必须防止自定义 caption、note 进入公开输出。

**纯 Rust SVG。** 新增 `tools/talkdnd/src/handout/map_svg.rs`，只用 std::fmt::Write、整数与排序容器。Python 试点的 get(secret,False)、房号 V 前缀判断、透传标题/图源/楼层和 feature.label 均不得移植。

```text
verified book + exact permit + matching override
  → bounded decode and validate complete graph
  → project_public(Map25d) -> PublicGeometry
  → render_svg_v1(&PublicGeometry) -> UTF-8 bytes
  → compare H(bytes) to approved output_sha256
  → commit handout + shown record + reveal
```

1. 验证先于筛选。secret 必填，整层私有则子元素全部私有。过滤所有 secret、trap、alarm、secret_door、私有端点连接及未批准的区域。公开门若通往隐藏房，禁止开口。仅绘经复核的公开区域边界，内部私墙、空腔轮廓、秘密连接和未公开楼层不得影响画布、间距或排序。无法证明隐藏空间无轮廓泄露时撤销 SVG 许可，改用独立复核玩家图或只供 DM。
2. 先生成连续外墙和普通隔墙，合并同一直线相接区间，消除暗门造成的切分。只在合法公开门段（`door`/`double_door`/`archway`）开口，锁与警报状态不改变公开门的颜色、宽度和形状；`portal.kind == "vent"` 若 `secret=true` 或连接隐藏房则整项过滤，若 `secret=false` 且两侧均为公开房（或 `outside`）则**不在承载墙上切普通门洞**，保持承载墙连续并以 `PublicGeometry` 专用无文本通风口符号绘制（禁止透传 `label`）。公开楼梯只留通用符号，不显示目标。只允许 cover、bar、display_case、light_source 的通用几何，其他图元默认拒绘。严禁复制任意 label、name、title、notes、编号、source、原始 ID、剩余属性、隐藏图层或透明节点。
3. PublicGeometry 类型仅含公开整数几何和封闭图元枚举，无自由字符串。每格 32 px，每 tick 4 px，公开层按高度再按公开几何字典序排列，以公开边界裁画布、固定边距 16 px、层间距 32 px。按层、图层、坐标、枚举稳定排序去重。固定 LF、属性顺序、数字和调色板，允许 svg/g/rect/line/polygon/circle/path 和限定数值属性，无 text、id、style、注释、脚本、事件、外链、字体及 metadata。DM 版另一路径，转义 XML，绝不参与玩家导出或回退。
4. 缺图、未知类型、空投影、校验失败、权限不足、超限或摘要不符，返回非零与中性错误，**零新增文件、零揭示、零日志副作用**。从已核验的同一字节缓冲渲染/写出，避免校验后再按路径重读。WebP 禁 EXIF/XMP/ICC/动画/附带载荷，审核去元数据后的精确字节。TXT 只生成约定文本。任何失败都不能 fallback 到 DM、预览、旧缓存或原始 JSON。
5. 成功才在现有 SAVE 门禁下向 Saves/<slot>/handouts/ 原子发布中性文件名。保留 ShownItem{id,caption,file,date} 和 reveal::add，caption 用固定公开词加中性公开 ID（reveal 按 fact 去重），Markdown 仅指公开产物（TXT 用链接）。同 ID 跨书冲突拒绝覆盖，已揭示旧文件保留。损坏 shown 列表不得 unwrap_or_default 后覆盖。写前预检、暂存、记录恢复点，文件/列表/reveal/日志任一步写失败则恢复本次写入，重启先恢复，不把任意写错误当成重复揭示。默认 list 只读已展示记录，list --dm、笔记和内部错误独立。历史存档内容不批量重写，也不自动同步给 Web 玩家。

**反泄露测试**。构造每个私有字段不同的哨兵、非 V 房号、隐藏整层、暗门贴墙、警报门、私有邻室、误标 trap、缺 secret、坏许可、恶意 XML 字符和混合覆盖。分别断言 DM 视图能辨认、玩家输出无哨兵、无私有坐标或缺墙、XML 元素与属性全集合规。对等公开几何下增删暗门、改警报/陷阱/笔记、打乱输入顺序，投影及 SVG 字节必须相同，三平台 H 相同。另测端到端旧许可必须失效。扫描 stdout、stderr、文件名、Markdown、shown、reveal、日志和 Web 响应。B1/B2 对照原页和独立玩家底图逐处人工复核，禁止仅靠搜索 S/T 字符通过。

### 3.4 talkdnd-dev 纯 std 门禁

`tools/talkdnd-dev/Cargo.toml` 继续零依赖。沿用 bundle.rs::run 的中央目录检查、匹配版本二进制、隔离根、安装、扫描、双版 FULL 和冒险 content check。新增以下层次，现有断言全部保留。

1. **归档与版本**。audit_zip_whitelist 保留路径、文件类型、重复与大小写冲突检查，补 EOCD 数量一致、拒绝多卷/加密/ZIP64、目录头与本地头名称一致、单包和解压限额。正式 v2 按第 2 节精确路径白名单并与清单闭包比对，禁止原 PDF、SVG、制作 manifest、review、audit、临时文件、个人数据和额外脚本。混放两代时对所有 ZIP 做安全审计，按各自锁分两轮安装，不将“目录里有 16 包”报成“已验证 16 包”。
2. **真正解析 JSON**。新增 `tools/talkdnd-dev/src/bundle/json.rs`，用 std 实现有长度、深度与节点上限的递归下降读取器，BTreeMap 拒重复键，完整处理转义与 UTF-16 代理对、数字语法、EOF。对一般旧 JSON 支持标准数值词法，新契约只取严格整数。将 parse_adventure_combat_coverage 和 lock_text.contains、verify_out.contains 的关键判断改为逐字段断言。复用同一合成正反例与 talkdnd 的 serde 结果对照，含同名嵌套字段、转义键、重复键、截断、溢出、假 ok。CLI 侧进入 Value/Map 前也要用 Visitor 拒绝重复键。
3. **独立语义检查**。新增 `bundle/visual.rs` 在隔离安装后直接读 manifest、files、各类 JSON、结构索引与 pack，按附录字段表实现封闭对象检查。用标准库集合核对 1,698 来源及 14 个公开 ID、资产与文件双向引用、prompt 非空和实体索引、整数几何/房间邻接/暗门承载墙、拓扑端点及高差、转录行数和行号。v2 的 handouts.yaml 可用 JSON 兼容的 YAML 子集写出，便于两个读取器复核，v1 YAML 由现有 serde_norway 路径检查。正式 v2 的 1,698 项来源集合和 14 个公开 ID 基准由已锁定的 v1 隔离树提取，合成试点传独立期望表，禁止切正式门禁时使用试点表。不得用字符串匹配或空数组成功代替实质验证。
4. **摘要与渲染**。在 talkdnd 的 asset verify 新增非写入审计选项 `--visual-report --json`，调用同一已验证缓冲的 SHA-256、WebP 解码和 player 导出预检路径，输出书 ID、各类型计数、成功数、输入及输出摘要、无效引用数，不打印正文。dev 端使用 std::process::Command 调用匹配版本的 CLI，按锁逐条比对结果，不链接 serde、zip、sha2 或图像库。纯 std 侧自己完成第 3 项，密码摘要、解压与真实渲染复用玩家二进制。release 模式要求顶层 ok=true、incomplete_tx=false、每项 installed=true 且 status=installed、版本和 ID 集合精确相等。当前无指定包的 verify 允许未安装，不能据总 ok 判成功。
5. **泄漏与不可变性**。leaks.rs::disallowed_assets_entry 已接受直接子项 talkdnd-assets-*.zip，无需放宽。收紧为 README.md 与 8 个已登记包 ID 的 -v<正整数>.zip。generated_tree/pdf2md_output 拦截 index 下新 JSON 与 maps/handouts 目录，book_image 补 svg/svgz，禁止散落真实样本和 .local 内容。保留现有锁路径特例。check-leaks 只管 Git 跟踪路径，不能替代包内验收。CI 用稳定基准锁校验全部旧 blob 不变、无删除重命名、无 LFS 指针，新归档逐个有候选锁记录。run_checked 失败仅报阶段、ID、错误码，避免回显正文、个人路径及子进程全文。

## 4. 从原页到成品

### 4.1 离线生产流水线

下列步骤是未来实施规格。制作根与真实 LetsPlay、Saves 分离，原 PDF 只读。Rust 负责清单、迁移、门禁和渲染；Python 只在现有 LetsPlay/tools/pdf2md 内通过 uv --locked 使用已有 PyMuPDF、Pillow、OCR、NumPy、PyYAML 和标准库。不得把试点脚本接入运行时，不加 crate、Python 包或新播放器。模型只在获准的离线环境运行，无法离线推理则转人工队列，禁止自动上传书页。Actions 不接收源 PDF 或校对中间件。

| 步骤 | 输入 → 输出 | 硬门禁与失败处理 |
|---|---|---|
| P0 冻结 | 15 PDF、v1 锁与 8 ZIP → 私有 source-ledger、原始引用表 | 逐文件 H、长度、页数、书 ID 和版本；独立校验 ZIP、manifest、files、pack，原始目录不解包。任何身份不明停止该书 |
| P1 扫页 | 全页 160–180 DPI 联系表、文本层、矢量框、OCR → 逐页候选框 | 4,623 页全部对照。13 本发行书逐页匹配 v1 全部来源，补漏图、分块、遮罩、跨页拼接与图注。候选触边、截行、孤立文字、主体低覆盖或空框自动进高风险 |
| P2 重提 | 原页按 300 DPI 合成，细字/网格 450–600 DPI 局部复核 → 无损工作图 | 先整页再裁，向外扩至少 3% 并对照周边及相邻页，检查四边、首末行、图层和比例；只用原页重编码，禁止从破损 v1 二次压缩或生成式补洞 |
| P3 分流 | 书、章节、框、前后文、冻结模型和模板 → 结构化候选 | 保存渲染器、模型权重摘要、提示模板版、参数、页框、输入 H、原答 H、执行时间与用量。按输入 H 缓存，固定解码参数，解析失败最多两次带错误码重提，再转人工。未经审核的候选不得写正式树 |
| P4 校验 | 候选 → 逐项差异、几何叠图、邻接矩阵、玩家预览 | 独立对照原页，复核者不能用同一份抽取反推期望值。失败回 P2/P3，修订带旧新 H、原因和双签。修改后重跑依赖项并撤销旧许可 |
| P5 合书 | 已审定候选、v1 正文及战斗内容 → 13 棵干净书树、6 pack | 按 §2.3 顺序重写索引，重算 H，校验每个引用与页锚。书内单写者合并，跨书可并行。禁止从用户目录递归打包 |
| P6 封包 | 白名单树 → 8 个 -v2.zip、候选锁和私有核销表 | 固定构建器及压缩库版本，按 UTF-8 路径升序、固定时间 1980-01-01、权限 0644、无注释/额外时间戳，文本 DEFLATE 9，WebP 比较 STORE 与 DEFLATE 取小者，平局 STORE。由冻结审定输入独立构建两次，清单、pack、ZIP、锁逐字节一致 |
| P7 验收 | 只读候选 → 三平台结果、报告和发布决策 | 审校台账绑定最终 H，与候选不符则拒绝发布。CI 仅输出计数、错误码、版本与摘要。生产环境重跑是内容核销，跨平台行为全部交 GitHub Actions |

私有台账每行至少含 book_id、PDF H、页、框、原 ID/路径/H、逻辑 ID、类型、风险、处置、依据、校验器版本、复核者、状态、输出 H。状态为发现、已提取、校验通过、已复核、已封包或阻塞。每次变更从最早受影响节点失效重算，禁止按文件存在跳过。未关闭项数量按书和风险汇总。提取可按 25–50 个插画对象或 5–10 张地图一批，单页对象同批。两版 DMG、两版 MM、两版 PHB、Keys/WDH、其余冒险分队，合并以书为单位。

### 4.2 验收阈值与超限动作

| 检查 | 必须达到 |
|---|---|
| 零删减 | 15/15 输入可追溯，13/13 连续唯一页锚，所有原始 1,698 项都有去向，所有新增和合并逐项核销。未解释正文差异、丢失图注/表格/规则数字、坏链接、空引用、孤儿文件、未决 P0/P1 均为 0。6 个 FULL 逐版实际加载，7 本冒险覆盖不回退 |
| 复核 | 全页联系表人工逐页扫，所有图由一人核主体/四边；P0/P1、裁切异常、双版、纯图页、机关、文字线索与所有公开材料必须独立复核。普通插画按书与章抽 ≥5% 向上取整，每章至少 1，按 H(锁摘要+书 ID+对象 ID) 升序抽取。任一实质错误扩同章同模板 100%，跨章复现扩整书，修复后重跑，记录分母和剩余抽检风险 |
| Tier 1 | 关键外形、主体数量、装备、颜色、姿态、相对位置六项逐项判“符合/无依据/错误”，无依据不得编造。复核样本错误 0，描写泄密 0，A2 主体完整，无法用语义表达的独有信息保图 |
| Tier 2 | 每层至少 4 个分散控制点，另留独立核验点。相对原页网格的墙角/门端点最大误差 ≤0.5 格、P95 ≤0.25 格，按最近秩。比例尺、可通行格、阻挡、关键掩体、房间、门、跨层方向与人工基准逐项一致，连通误差 0。试点 ±1 格不直接通过；修两轮仍超限转 Tier 3 |
| Tier 3 | 每图必查节点、边、方向、已知高差、出口和原始地标，漏项/错项 0。纯文本两人从原页独立录入，字符、行、空白、分节和 H 完全一致，分歧由第三人对原页裁定再双签。C2 右界及第三副歌必查 |
| 位图 | q65、长边 1600 px 只是首轮候选，和 q80/84、原分辨率及无损版并排比较。默认最小关键字高 ≥12 px、网格间距 ≥16 px、线宽 ≥1 px，原件不足时回高 DPI 全分辨率并人工判读。100% 解码，按 100% 与 200% 查看全部细字/符号，误读 0。优先保清晰，禁止为过线牺牲线索 |
| 玩家输出 | 现有 14 个公开 ID 功能全部延续，新许可 100% 双审，负例拒绝率 100%，可见秘密 0，隐形 XML/属性残留 0，跨系统公开摘要差异 0。未获许可的对象不得出现在玩家 API 或公开目录 |
| 体积 | 按 ZIP 最终文件长度逐包报 v1/v2、各表示压缩字节、解包与升级峰值。超 §1 预算须逐项列最大 20 个成员、实测差额和保留理由，经复核记录预算例外。任何新增单 ZIP ≥50 MiB 直接阻断，core 无例外。优先纠正误分、去除经验证的双图冗余、精修大图，仍超限则推迟，禁止拆包绕线或放宽质量 |

### 4.3 可重算成本与排期

**示例容量模型，不作分类承诺。** 暂以合并唯一显式图对后的 1,697 项为批量占位。6A 后用实际对象数、首次 50 项插画和 10 项各类高信息图的吞吐与返工率重算。输入估算含图像等效 token，实际依模型计量。整页盘点用本地渲染/OCR 和人工，不假设免费额外 VLM 调用。

| 作业 | 假设数量 | 每项输入 / 输出 token | 人工 QA 假设 |
|---|---:|---:|---|
| 插画 | 1,087 | 2,500 / 700 | 每项 0.5 分钟初审，另按至少 55 项 × 3 分钟复审 |
| 网格精修 | 40 | 8,000 / 3,000 | 每张 15 分钟校正 + 5 分钟独立复核 |
| 保图拓扑 | 550 | 3,500 / 900 | 每张 6 分钟含逐项核图与复核 |
| 线索 | 20 | 3,000 / 800 | 每张两人各 8 分钟 |
| 全页盘点与玩家复审 | 4,623 页、至少 14 份 | 不计额外模型 | 每页 0.5 分钟，每份两人各 4 分钟 |

- 单轮输入 5,022,500、输出 1,391,900，含 20% 重试约 7.70M token。等效费用按 `6.027 × 输入每百万单价 + 1.67028 × 输出每百万单价` 算，示例单价 1/4 美元约 12.71 美元，仅用于比较。离线实账按 GPU 小时×小时成本计，不重复计 API。若实测总吞吐 30k token/min，约 4.3 小时，不含渲染、人工和排队。报告的 25 分钟只对应其插画假设。
- 人工约 11.8 + 13.3 + 55.0 + 5.3 + 38.5 + 1.9 = 125.8 小时，预留 25% 返工约 157 小时。每新增一份公开输出另加 8 分钟，每张拓扑改精修净加 14 分钟。两名 QA 各每天 6 有效小时，约 14 工作日，若触发扩审逐项追加。试点的 55–65% 自动坐标准确率与 8–18 分钟校正支持分批实施，不能估作全自动。
- 工程估算 6A 3–4、6B 8–12、6C 5–7、6D 3–5 人日，共 19–28 工程人日。两名开发、两名 QA 并行，6A 冻结后即可分书提取，6B 客户端与制作工具并行，6C 合并后串行发布。计划 4–5 周至发布，再加 §5 的 14 日观察期。缺人、抽检扩围、备份恢复失败或核心超限都按实际增时，日期不能替代门禁。

## 5. Phase 6A → 6D 与验收矩阵

### 5.1 分阶段交付

| 阶段 | 输入与负责人 | 可交付物 | 退出条件 |
|---|---|---|---|
| 6A 盘点和冻结 | 资产负责人接收 15 PDF、8 v1 包及旧锁、7 样本、Plan A | 15 本原件 H 清单、全页台账、原始 ID/引用快照、裁切工单、分层计数、双读契约、合成正反例、重估预算 | 15/15、3,856+767 页对账，1,698 项来源、14 个公开 ID、15 个索引疑点均有责任人。B2 计数和 C1 引用差异有核查计划。Actions 三平台 v1 及负例基线可重放 |
| 6B 契约与试产 | CLI、dev 和制作负责人用 6A 冻结字段，私有试做 MM25、Keys、WDH、CoS、CM 相关页 | 双读、升级事务、确定性渲染、四类数据验证、查图和防剧透测试，7 样本修订稿及投影 H、首轮体积和吞吐 | 7/7 独立复核，A2/C2 关单，B1/B2 负例拒绝、修订版几何达标，C1 无悬边。公开 CI 使用等价合成样本，三平台全绿。达不到则保图重估，禁止切正式锁 |
| 6C 全量与候选 | 制作团队按优先级跑 P0–P6，维护者复核 13 棵书树 | 8 新 ZIP、候选锁、6 pack、所有旧 ID 去向、14 玩家兼容用例、双构建报告、分包质量表 | §4 所有硬门禁通过；旧包与在用锁不变；候选锁在隔离根生成、严禁写入 `assets/` 或公开仓库。因本仓库为公开仓且 6C 严禁提前发布真实书页/候选包，**6C 阶段门禁分为两层**：(a) 三平台 GitHub Actions 全绿验证在用 v1（`verify-bundle` / `release-root` / `53-EU`）与合成 v2 契约/升级故障回退/跨平台 `visual-golden` / `v1_reconciliation`；(b) 本地完全隔离根全量实测真实 554-entry 候选 v2 的混放 16 包双代 `verify-bundle`（含 `--v1-lock` 与 `--writeoffs`）、真实 v1→v2 升级/故障注入精确回滚/修改保护/干净根回退 v1、断网零 Python `BA-01..BA-09` 与 Clean-Root `53-EU`（`53/0/0`）。真实 v2 归档的三平台双代矩阵与 `BA-10` 远端 URL 回读列为 **6D 切锁发布前阻断门禁** |
| 6D 发布与观察 | 发布负责人接收已验候选和实际 SHA | 先归档、后 URL 核验、再合正式锁和兼容程序，发布说明、WebDND 合同测试报告、回退演练及删源决议 | 同一候选字节在最终主分支 URL、程序包锁、离线安装和三平台真实双代矩阵（保留 `LetsPlay/assets-lock-v1.json`、双轮 `verify-bundle` 含 `--v1-lock`/`--writeoffs`、真实升级回退、无 PDF `release-root`、真实 v2 `53-EU`）全部一致并全绿后方可合入 `main` 与发布 Release。观察期无未结阻断项。删源另按 §5.3 决定 |

**始终执行的仓库红线**。LetsPlay/AGENTS.md 当前 150 行，最多 150 行，补充文档放游玩根内 docs/。tools/combat-sim/src 当前可写文件数 0，全程不编辑、不解锁。Git 不保存 Unix 写位，Actions 新检出后先设置只读（Unix 清所有写位，Windows 设 ReadOnly），再在构建前后逐文件检查、对基准 commit 比对源码零差异。talkdnd-dev 外部依赖 0，cargo metadata 检查 dependencies 为空，deny.toml 不变、cargo deny check 通过。无 LFS、无新增未批准依赖、不弱化任何测试。STATE_SCHEMA_VERSION=1、主存档 10、Linux ext4 协议档 11、CharFile.version 1/2 不变。资产命令不写 Saves/，玩家主动发牌仅沿用现有记录结构。保护所有个人存档、手工 FULL、rulings 与自导入书。主 Release 仍由 git archive HEAD LetsPlay 和两个玩家二进制构建，禁止把 assets/、授权散件、源 PDF 或私有材料放入程序包。

### 5.2 GitHub Actions 验收

只允许 GitHub 托管 Actions，矩阵 **ubuntu-latest / windows-latest / macos-15**，fail-fast=false。沿用 .github/workflows/ci.yml 的 lint、test、verify-bundle、pdf2md，新增 upgrade、visual-golden、release-root 作业。build-artifacts.yml 已使用 macos-15，release.yml 的 macos-latest 在实施时同步固定为 macos-15。禁止真实/远端测试机、SSH、自托管 runner 或以本地单平台代替矩阵。私有离线制作与人审只提交核销汇总，不在 CI 暴露 PDF、真实样本、完整 stdout、缓存或未发布正文。CI 仅消费允许发布的归档和合成夹具。**分阶段执行约定（公开仓隔离修订）**：在 6C 获准归档切锁前，CI 在三平台消费在用 v1 归档与合成 v2 夹具（真实 554-entry 候选 v2 的全量双代验收与 Clean-Root `53-EU` 在本地隔离根完成并留证）；进入 6D 发布分支归档真实 `-v2.zip`、保留 `LetsPlay/assets-lock-v1.json` 与经准许的核销表后，三平台 CI 必须自动激活双轮 `verify-bundle`（v1 锁 + v2 锁配 `--v1-lock`/`--writeoffs`）及真实 v2 `release-root`/`53-EU` 并全绿，未全绿严禁合并 `main` 或发布 Release。

| ID | 在三个 OS 各自执行 | 通过判据 |
|---|---|---|
| V01 | 旧 CLI+旧锁+v1；新 CLI+旧锁；旧 CLI+新锁；新 CLI+新锁 | 兼容表全部符合，旧 URL 全部可取，错锁、未知版本、同名伪包均拒绝 |
| V02 | 干净根两代分别 install all、单装、重复装、verify、scan、packs | 8 包、13 书、6 pack、7 冒险、对应版本集合准确。未安装或空注册表不得冒充成功 |
| V03 | 无 PDF、无 Python/uv 的 PATH，断网启动 SRD、双版 FULL、逐本冒险，另测默认 start | 不触发转换进程，SRD 隔离。两版各 3 个 FULL 对应准确，content pack verify 非空、content check 零错，Keys 遭遇逐个解析 |
| V04 | v1→v2、双 ZIP 同目录、同名自导入、旧 WebP 被人工修改、--repair、卸载保护、回退 | 无误删，旧图仅按已验归属淘汰。覆盖失效不提权。保留旧存档和手工文件的相对路径及 H |
| V05 | TALKDND_ASSET_TEST_FAIL_AFTER_MOVES 在首/中/末段注错，补淘汰、写记录前后崩溃、空间不足、并发与下载中断 | 单包完整恢复或可证明已提交，未决事务拒读，不解锁半包。重复恢复幂等 |
| V06 | 篡改 ZIP、manifest、正文、索引、pack、提示、地图、拓扑、转录、许可；构造穿越、链接、大小写碰撞、未知字段、重复键与超限 | 分别测试旧摘要失效和重签合成夹具后的语义拒绝，防止全被外层摘要短路。错误输出无私有文本 |
| V07 | 同页多图、章节超前、未知进度、损坏 structured、只变 JSON、只变正文、旧索引搜索 | 授权边界及 --reason 审计有效，派生指纹变化符合 §2.3，受管目录零写回 |
| V08 | 14 个发牌入口、所有新增许可、§3.3 负例、撤权、旧 crop、公开缓存、保存中断 | 所有获准文件逐字节匹配，拒绝无副作用。独立汇总作业按同一输入比对 3 个平台 SVG 与文本 H，任何缺项失败 |
| V09 | WebDND 导入固定 v1/v2 锁与同一合成向量，验证未揭示访问、管理员/玩家分离 | 双读结果与 CLI 对齐，玩家无原始 JSON、DM 图、答案和私有错误信息。未取得实际消费端结果则保留 v1 固定入口，禁止宣称完成切换 |
| V10 | 最终主程序归档白名单、锁/URL 重下载、体积、泄漏检查、干净根 53-EU | 只含获准程序内容、8 包回读一致、原 v1 未变。total=53, fails=0, not_run=0，记录 S 与逐项差异，不跳过、不过滤 |

**执行入口**。以下为实施后的 CI 步骤，从仓库根运行。基础检查保留现有 workflow 分工，平台相关用例必须三份通过。旧锁及候选锁放独立目录，verify-bundle 通过 --lock 显式选择。下例展示正式切锁后的命令，候选阶段替换锁参数。不得把检出目录的 LetsPlay 直接作为安装根。

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --package talkdnd-dev -- check-leaks
cargo run --package talkdnd-dev -- check-letsplay
uv run --locked --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests
cargo build --locked --package talkdnd --package combat-sim
cargo run --package talkdnd-dev -- verify-bundle assets --lock LetsPlay/assets-lock.json
```

制作根中每本规则书按清单枚举 edition、book_kind、书根，调用既有 `combat-sim content pack build --edition <edition> --book <book_kind> --index <书根>/index --out <暂存根>/Rules/packs`。6 份报告逐项复核 gaps，unsafe_images=0。另按 Plan A BA-01 至 BA-10 全跑，保留默认启动与 --no-pdf2md 两条路径。

53-EU 使用 tools/talkdnd-dev/tests/acceptance.rs 已有的 bundled_assets 路径。通过 Actions step.env 设置 TALKDND_ACCEPT_ROOT 为独立解压程序根（两个二进制同版、无 FULL，Saves 只有 README.md），TALKDND_ACCEPT_BUNDLED_ASSETS 为单独目录（内有原字节 assets-lock.json 和 archives/ 下对应 ZIP）。不设 ONLY、KEEP 或 FULL_PACKS。运行 `cargo test --package talkdnd-dev --test acceptance -- --ignored --nocapture`，先保留 A9-04 缺包失败断言，再由测试安装 core。核验清理与根恢复。最终证据以 commit、OS、CLI 版本、锁 H、ZIP H、用例 ID 为键，仅存汇总。缺平台、缺输入或 NOT_RUN 均不通过。

### 5.3 何时可以删除仓库工作区的 15 本 PDF

**唯一放行点为 6D 发布后，以下条件全部成立并另获明确删除授权。** 本计划没有删除授权。原件是被忽略的本地文件，Git 无法恢复。v1/v2、提示、重编码图和文字均不能还原源 PDF。删除只限仓库内这 15 个副本。

- [ ] 私有清单逐项冻结 15 条相对路径、书 ID、原始字节、SHA-256、页数与授权保管责任人，合计 1,377,213,159 B。包含不进资产包的两本 SRD。任何数量或摘要变化重新盘点。
- [ ] 仓库外两份独立、受控、可恢复的原始 PDF 备份，至少一份离线，另存最终制作输入、页框、审核台账、冻结工具版本及锁。分别在空目录完整恢复，逐本 H、长度、页数和可打开性 15/15 一致。由恢复件重跑 A2、B1、C2 及两本 SRD 的抽页，并从冻结审定输入复建 8 包验证 H。没有可用备份或恢复密钥就永久保留工作副本。
- [ ] 6A–6C 证据齐备，零未决裁切/缺字/断链、零未核销对象、零防剧透失败，13 本书和 6 pack 均可无源运行，SRD 不依赖 PDF，14 个旧玩家入口保全。
- [ ] 6D 正式锁、URL 回读、双代安装、离线启动、WebDND 兼容验证、升级回退、全部三平台矩阵与 53-EU 通过。发布后连续 14 天没有未决数据丢失、授权泄露、查图或回退阻断问题。补发影响内容时重新计时。
- [ ] 资产负责人和发布负责人分别签署清单摘要与恢复报告。确认没有转换任务、个人工作流依赖或路径冲突。另行批准后仅逐项处理白名单内、非链接、未跟踪且 H 仍一致的普通 PDF，禁止通配符、递归清目录或 git clean。
- [ ] 清理后复点只少这 15 项，按字节复核个人存档与覆盖层未变、两代 ZIP 未变、工作树无新增改动，留私有处置记录。发现差异立即停下，从验证过的备份还原受影响副本。

任一框缺证据就保留原件。PDF 工作副本清理与 v1 归档生命周期分开决策。

## 附录 A · 机器可读 JSON Schema

下面是一个完整 JSON 文档，已抽出为独立契约文件 [bundled-assets-v2.schema.json](schemas/bundled-assets-v2.schema.json)（配套纯合成正反例测试夹具位于 `docs/schemas/fixtures/bundled-assets-v2/`）。顶层 oneOf 区分五类文件，按文件名还要指定预期分支 manifest、visual、map、topology 或 text，防止同构文件放错路径。图内引用、内容摘要、跨文件一致性和几何约束执行 §2 的 Rust 语义门禁。只在制作/开发侧使用此定义，游玩端无需在线获取 Schema。旧清单走独立 v1 解析分支。

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "oneOf": [
    {
      "$ref": "#/$defs/manifest"
    },
    {
      "$ref": "#/$defs/visual"
    },
    {
      "$ref": "#/$defs/map"
    },
    {
      "$ref": "#/$defs/topology"
    },
    {
      "$ref": "#/$defs/text"
    }
  ],
  "$defs": {
    "id": {
      "type": "string",
      "pattern": "^[a-z0-9][a-z0-9-]{0,79}$"
    },
    "sha": {
      "type": "string",
      "pattern": "^[0-9a-f]{64}$"
    },
    "point": {
      "type": "array",
      "items": {
        "type": "integer",
        "minimum": 0,
        "maximum": 4096
      },
      "minItems": 2,
      "maxItems": 2
    },
    "file": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "sha256",
        "bytes"
      ],
      "properties": {
        "sha256": {
          "$ref": "#/$defs/sha"
        },
        "bytes": {
          "type": "integer",
          "minimum": 1,
          "maximum": 2147483648
        }
      }
    },
    "coverage": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "status",
        "editions",
        "encounters",
        "gaps"
      ],
      "properties": {
        "status": {
          "enum": [
            "none",
            "partial",
            "complete"
          ]
        },
        "editions": {
          "type": "array",
          "items": {
            "enum": [
              "2014",
              "2024"
            ]
          },
          "minItems": 0,
          "maxItems": 2,
          "uniqueItems": true
        },
        "encounters": {
          "type": "array",
          "items": {
            "type": "string",
            "maxLength": 8192,
            "minLength": 1
          },
          "minItems": 0,
          "maxItems": 10000
        },
        "gaps": {
          "type": "array",
          "items": {
            "type": "string",
            "maxLength": 8192,
            "minLength": 1
          },
          "minItems": 0,
          "maxItems": 10000
        }
      }
    },
    "source": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "page",
        "box",
        "legacy_id",
        "legacy_sha256"
      ],
      "properties": {
        "page": {
          "type": "integer",
          "minimum": 1,
          "maximum": 100000
        },
        "box": {
          "type": "array",
          "items": {
            "type": "integer",
            "minimum": 0,
            "maximum": 1000000
          },
          "minItems": 4,
          "maxItems": 4
        },
        "legacy_id": {
          "oneOf": [
            {
              "$ref": "#/$defs/id"
            },
            {
              "type": "null"
            }
          ]
        },
        "legacy_sha256": {
          "oneOf": [
            {
              "$ref": "#/$defs/sha"
            },
            {
              "type": "null"
            }
          ]
        }
      },
      "allOf": [
        {
          "if": {
            "properties": {
              "legacy_id": {
                "const": null
              }
            },
            "required": [
              "legacy_id"
            ]
          },
          "then": {
            "properties": {
              "legacy_sha256": {
                "type": "null"
              }
            }
          },
          "else": {
            "properties": {
              "legacy_sha256": {
                "$ref": "#/$defs/sha"
              }
            }
          }
        }
      ]
    },
    "permit": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "format",
        "image_id",
        "renderer",
        "input_sha256",
        "output_sha256"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "format": {
          "enum": [
            "svg",
            "webp",
            "txt"
          ]
        },
        "image_id": {
          "oneOf": [
            {
              "$ref": "#/$defs/id"
            },
            {
              "type": "null"
            }
          ]
        },
        "renderer": {
          "$ref": "#/$defs/id"
        },
        "input_sha256": {
          "$ref": "#/$defs/sha"
        },
        "output_sha256": {
          "$ref": "#/$defs/sha"
        }
      },
      "allOf": [
        {
          "if": {
            "properties": {
              "format": {
                "const": "webp"
              }
            },
            "required": [
              "format"
            ]
          },
          "then": {
            "properties": {
              "image_id": {
                "$ref": "#/$defs/id"
              },
              "renderer": {
                "const": "webp-clean-1"
              }
            }
          },
          "else": {
            "properties": {
              "image_id": {
                "type": "null"
              }
            }
          }
        },
        {
          "if": {
            "properties": {
              "format": {
                "const": "svg"
              }
            },
            "required": [
              "format"
            ]
          },
          "then": {
            "properties": {
              "renderer": {
                "const": "map-svg-1"
              }
            }
          }
        },
        {
          "if": {
            "properties": {
              "format": {
                "const": "txt"
              }
            },
            "required": [
              "format"
            ]
          },
          "then": {
            "properties": {
              "renderer": {
                "const": "text-lf-1"
              }
            }
          }
        }
      ]
    },
    "asset": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "page",
        "tier",
        "kind",
        "path",
        "image_ids",
        "sources",
        "player"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "page": {
          "type": "integer",
          "minimum": 1,
          "maximum": 100000
        },
        "tier": {
          "type": "integer",
          "minimum": 1,
          "maximum": 3
        },
        "kind": {
          "enum": [
            "visual_prompt",
            "map-25d",
            "topology",
            "verbatim_handout"
          ]
        },
        "path": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "image_ids": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/id"
          },
          "minItems": 0,
          "maxItems": 10000,
          "uniqueItems": true
        },
        "sources": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/source"
          },
          "minItems": 1,
          "maxItems": 10000,
          "uniqueItems": true
        },
        "player": {
          "oneOf": [
            {
              "$ref": "#/$defs/permit"
            },
            {
              "type": "null"
            }
          ]
        }
      },
      "allOf": [
        {
          "if": {
            "properties": {
              "kind": {
                "const": "visual_prompt"
              }
            },
            "required": [
              "kind"
            ]
          },
          "then": {
            "properties": {
              "tier": {
                "const": 1
              },
              "player": {
                "type": "null"
              }
            }
          }
        },
        {
          "if": {
            "properties": {
              "kind": {
                "const": "map-25d"
              }
            },
            "required": [
              "kind"
            ]
          },
          "then": {
            "properties": {
              "tier": {
                "const": 2
              },
              "image_ids": {
                "maxItems": 0
              },
              "player": {
                "oneOf": [
                  {
                    "type": "null"
                  },
                  {
                    "type": "object",
                    "properties": {
                      "format": {
                        "const": "svg"
                      }
                    },
                    "required": [
                      "format"
                    ]
                  }
                ]
              }
            }
          }
        },
        {
          "if": {
            "properties": {
              "kind": {
                "const": "topology"
              }
            },
            "required": [
              "kind"
            ]
          },
          "then": {
            "properties": {
              "tier": {
                "const": 3
              },
              "image_ids": {
                "minItems": 1
              },
              "player": {
                "oneOf": [
                  {
                    "type": "null"
                  },
                  {
                    "type": "object",
                    "properties": {
                      "format": {
                        "const": "webp"
                      }
                    },
                    "required": [
                      "format"
                    ]
                  }
                ]
              }
            }
          }
        },
        {
          "if": {
            "properties": {
              "kind": {
                "const": "verbatim_handout"
              }
            },
            "required": [
              "kind"
            ]
          },
          "then": {
            "properties": {
              "tier": {
                "const": 3
              },
              "player": {
                "oneOf": [
                  {
                    "type": "null"
                  },
                  {
                    "type": "object",
                    "properties": {
                      "format": {
                        "enum": [
                          "txt",
                          "webp"
                        ]
                      }
                    },
                    "required": [
                      "format"
                    ]
                  }
                ]
              }
            }
          }
        }
      ]
    },
    "image": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "asset_id",
        "page",
        "tier",
        "kind",
        "path",
        "visibility",
        "width",
        "height",
        "bytes"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "asset_id": {
          "$ref": "#/$defs/id"
        },
        "page": {
          "type": "integer",
          "minimum": 1,
          "maximum": 100000
        },
        "tier": {
          "enum": [
            "A",
            "B"
          ]
        },
        "kind": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "path": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "visibility": {
          "enum": [
            "player",
            "dm_only"
          ]
        },
        "width": {
          "type": "integer",
          "minimum": 1,
          "maximum": 16384
        },
        "height": {
          "type": "integer",
          "minimum": 1,
          "maximum": 16384
        },
        "bytes": {
          "type": "integer",
          "minimum": 1,
          "maximum": 2147483648
        },
        "title": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "dm_path": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "player_path": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "native_player_path": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        }
      }
    },
    "manifest": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "schema_version",
        "id",
        "slug",
        "category",
        "title",
        "asset_version",
        "license",
        "source_pages",
        "content_digest",
        "files",
        "assets",
        "images"
      ],
      "properties": {
        "schema_version": {
          "const": 2
        },
        "id": {
          "$ref": "#/$defs/id"
        },
        "slug": {
          "$ref": "#/$defs/id"
        },
        "category": {
          "enum": [
            "rules",
            "adventure"
          ]
        },
        "title": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "asset_version": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "license": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "source_pages": {
          "type": "integer",
          "minimum": 1,
          "maximum": 100000
        },
        "content_digest": {
          "$ref": "#/$defs/sha"
        },
        "edition": {
          "enum": [
            "2014",
            "2024"
          ]
        },
        "book_kind": {
          "enum": [
            "phb",
            "dmg",
            "mm"
          ]
        },
        "combat_coverage": {
          "$ref": "#/$defs/coverage"
        },
        "files": {
          "type": "object",
          "minProperties": 1,
          "maxProperties": 10000,
          "additionalProperties": {
            "$ref": "#/$defs/file"
          },
          "propertyNames": {
            "type": "string",
            "minLength": 1,
            "maxLength": 8192,
            "pattern": "^[^\\\\:\\u0000-\\u001f]+$",
            "not": {
              "anyOf": [
                {
                  "const": "book.manifest.json"
                },
                {
                  "pattern": "^/"
                },
                {
                  "pattern": "/$"
                },
                {
                  "pattern": "//"
                },
                {
                  "pattern": "(^|/)\\.{1,2}(/|$)"
                }
              ]
            }
          }
        },
        "assets": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/asset"
          },
          "minItems": 1,
          "maxItems": 10000
        },
        "images": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/image"
          },
          "minItems": 0,
          "maxItems": 10000
        }
      },
      "allOf": [
        {
          "if": {
            "properties": {
              "category": {
                "const": "rules"
              }
            },
            "required": [
              "category"
            ]
          },
          "then": {
            "required": [
              "edition",
              "book_kind"
            ],
            "not": {
              "required": [
                "combat_coverage"
              ]
            }
          },
          "else": {
            "required": [
              "combat_coverage"
            ],
            "not": {
              "anyOf": [
                {
                  "required": [
                    "edition"
                  ]
                },
                {
                  "required": [
                    "book_kind"
                  ]
                }
              ]
            }
          }
        }
      ]
    },
    "prompt": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "asset_id",
        "page",
        "entity_id",
        "subject_type",
        "anatomy_and_scale",
        "materials_and_colors",
        "gear_and_pose",
        "lighting_and_mood",
        "composition",
        "dm_narration_cn",
        "reconstruction_prompt_en",
        "cannot_replace_reason"
      ],
      "properties": {
        "asset_id": {
          "$ref": "#/$defs/id"
        },
        "page": {
          "type": "integer",
          "minimum": 1,
          "maximum": 100000
        },
        "entity_id": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "subject_type": {
          "enum": [
            "creature",
            "npc",
            "item",
            "scene"
          ]
        },
        "anatomy_and_scale": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "materials_and_colors": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "gear_and_pose": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "lighting_and_mood": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "composition": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "dm_narration_cn": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "reconstruction_prompt_en": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "cannot_replace_reason": {
          "oneOf": [
            {
              "type": "string",
              "maxLength": 8192,
              "minLength": 1
            },
            {
              "type": "null"
            }
          ]
        }
      }
    },
    "visual": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "schema_version",
        "kind",
        "book_id",
        "entries"
      ],
      "properties": {
        "schema_version": {
          "const": 1
        },
        "kind": {
          "const": "visual-prompts"
        },
        "book_id": {
          "$ref": "#/$defs/id"
        },
        "entries": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/prompt"
          },
          "minItems": 1,
          "maxItems": 10000
        }
      }
    },
    "room": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "secret",
        "name",
        "polygon",
        "floor_type",
        "light",
        "dm_notes"
      ],
      "properties": {
        "id": {
          "allOf": [
            {
              "$ref": "#/$defs/id"
            },
            {
              "not": {
                "const": "outside"
              }
            }
          ]
        },
        "secret": {
          "type": "boolean"
        },
        "name": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "polygon": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/point"
          },
          "minItems": 3,
          "maxItems": 1024
        },
        "floor_type": {
          "enum": [
            "stone",
            "wood",
            "marble",
            "other"
          ]
        },
        "light": {
          "enum": [
            "bright",
            "dim",
            "dark",
            "unknown"
          ]
        },
        "dm_notes": {
          "type": "string",
          "maxLength": 8192
        }
      }
    },
    "wall": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "secret",
        "from",
        "to",
        "kind"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "secret": {
          "type": "boolean"
        },
        "from": {
          "$ref": "#/$defs/point"
        },
        "to": {
          "$ref": "#/$defs/point"
        },
        "kind": {
          "enum": [
            "exterior",
            "interior",
            "pillar",
            "railing"
          ]
        }
      }
    },
    "portal": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "secret",
        "from",
        "to",
        "wall_id",
        "rooms",
        "kind",
        "locked",
        "alarmed",
        "label"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "secret": {
          "type": "boolean"
        },
        "from": {
          "$ref": "#/$defs/point"
        },
        "to": {
          "$ref": "#/$defs/point"
        },
        "wall_id": {
          "$ref": "#/$defs/id"
        },
        "rooms": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/id"
          },
          "minItems": 2,
          "maxItems": 2,
          "uniqueItems": true
        },
        "kind": {
          "enum": [
            "door",
            "double_door",
            "archway",
            "secret_door",
            "vent"
          ]
        },
        "locked": {
          "type": "boolean"
        },
        "alarmed": {
          "type": "boolean"
        },
        "label": {
          "type": "string",
          "maxLength": 8192
        }
      },
      "allOf": [
        {
          "if": {
            "properties": {
              "kind": {
                "const": "secret_door"
              }
            },
            "required": [
              "kind"
            ]
          },
          "then": {
            "properties": {
              "secret": {
                "const": true
              }
            }
          }
        }
      ]
    },
    "feature": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "secret",
        "rect",
        "kind",
        "label"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "secret": {
          "type": "boolean"
        },
        "rect": {
          "type": "array",
          "prefixItems": [
            {
              "type": "integer",
              "minimum": 0,
              "maximum": 4096
            },
            {
              "type": "integer",
              "minimum": 0,
              "maximum": 4096
            },
            {
              "type": "integer",
              "minimum": 1,
              "maximum": 4096
            },
            {
              "type": "integer",
              "minimum": 1,
              "maximum": 4096
            }
          ],
          "items": false,
          "minItems": 4,
          "maxItems": 4
        },
        "kind": {
          "enum": [
            "cover",
            "bar",
            "display_case",
            "light_source",
            "trap",
            "alarm",
            "skylight",
            "other"
          ]
        },
        "label": {
          "type": "string",
          "maxLength": 8192
        }
      },
      "allOf": [
        {
          "if": {
            "properties": {
              "kind": {
                "enum": [
                  "trap",
                  "alarm"
                ]
              }
            },
            "required": [
              "kind"
            ]
          },
          "then": {
            "properties": {
              "secret": {
                "const": true
              }
            }
          }
        }
      ]
    },
    "level": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "secret",
        "name",
        "elevation_ft",
        "floor_height_ft",
        "cols",
        "rows",
        "rooms",
        "walls",
        "portals",
        "features"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "secret": {
          "type": "boolean"
        },
        "name": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "elevation_ft": {
          "type": "integer",
          "minimum": -100000,
          "maximum": 100000
        },
        "floor_height_ft": {
          "type": "integer",
          "minimum": 1,
          "maximum": 100000
        },
        "cols": {
          "type": "integer",
          "minimum": 1,
          "maximum": 512
        },
        "rows": {
          "type": "integer",
          "minimum": 1,
          "maximum": 512
        },
        "rooms": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/room"
          },
          "minItems": 1,
          "maxItems": 10000
        },
        "walls": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/wall"
          },
          "minItems": 1,
          "maxItems": 10000
        },
        "portals": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/portal"
          },
          "minItems": 0,
          "maxItems": 10000
        },
        "features": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/feature"
          },
          "minItems": 0,
          "maxItems": 10000
        }
      }
    },
    "end": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "level",
        "room",
        "pos"
      ],
      "properties": {
        "level": {
          "$ref": "#/$defs/id"
        },
        "room": {
          "$ref": "#/$defs/id"
        },
        "pos": {
          "$ref": "#/$defs/point"
        }
      }
    },
    "link": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "secret",
        "from",
        "to",
        "kind",
        "direction",
        "dm_notes"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "secret": {
          "type": "boolean"
        },
        "from": {
          "$ref": "#/$defs/end"
        },
        "to": {
          "$ref": "#/$defs/end"
        },
        "kind": {
          "enum": [
            "stairs",
            "hatch",
            "chute",
            "ladder",
            "shaft",
            "vent"
          ]
        },
        "direction": {
          "enum": [
            "both",
            "forward"
          ]
        },
        "dm_notes": {
          "type": "string",
          "maxLength": 8192
        }
      }
    },
    "map": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "schema_version",
        "kind",
        "book_id",
        "asset_id",
        "page",
        "title",
        "grid_unit_ft",
        "ticks_per_cell",
        "north_dir",
        "levels",
        "links"
      ],
      "properties": {
        "schema_version": {
          "const": 1
        },
        "kind": {
          "const": "map-25d"
        },
        "book_id": {
          "$ref": "#/$defs/id"
        },
        "asset_id": {
          "$ref": "#/$defs/id"
        },
        "page": {
          "type": "integer",
          "minimum": 1,
          "maximum": 100000
        },
        "title": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "grid_unit_ft": {
          "type": "integer",
          "minimum": 1,
          "maximum": 1000
        },
        "ticks_per_cell": {
          "const": 8
        },
        "north_dir": {
          "enum": [
            "up",
            "down",
            "left",
            "right"
          ]
        },
        "levels": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/level"
          },
          "minItems": 1,
          "maxItems": 64
        },
        "links": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/link"
          },
          "minItems": 0,
          "maxItems": 10000
        }
      }
    },
    "node": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "secret",
        "name",
        "level",
        "elevation_ft",
        "external",
        "dm_notes"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "secret": {
          "type": "boolean"
        },
        "name": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "level": {
          "oneOf": [
            {
              "$ref": "#/$defs/id"
            },
            {
              "type": "null"
            }
          ]
        },
        "elevation_ft": {
          "oneOf": [
            {
              "type": "integer",
              "minimum": -100000,
              "maximum": 100000
            },
            {
              "type": "null"
            }
          ]
        },
        "external": {
          "oneOf": [
            {
              "type": "object",
              "additionalProperties": false,
              "required": [
                "asset_id",
                "node_id"
              ],
              "properties": {
                "asset_id": {
                  "$ref": "#/$defs/id"
                },
                "node_id": {
                  "$ref": "#/$defs/id"
                }
              }
            },
            {
              "type": "null"
            }
          ]
        },
        "dm_notes": {
          "type": "string",
          "maxLength": 8192
        }
      }
    },
    "edge": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "secret",
        "from",
        "to",
        "kind",
        "direction",
        "delta_ft",
        "dm_notes"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "secret": {
          "type": "boolean"
        },
        "from": {
          "$ref": "#/$defs/id"
        },
        "to": {
          "$ref": "#/$defs/id"
        },
        "kind": {
          "enum": [
            "passage",
            "stairs",
            "route",
            "portal",
            "relation",
            "other"
          ]
        },
        "direction": {
          "enum": [
            "both",
            "forward"
          ]
        },
        "delta_ft": {
          "oneOf": [
            {
              "type": "integer",
              "minimum": -100000,
              "maximum": 100000
            },
            {
              "type": "null"
            }
          ]
        },
        "dm_notes": {
          "type": "string",
          "maxLength": 8192
        }
      }
    },
    "topology": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "schema_version",
        "kind",
        "book_id",
        "asset_id",
        "page",
        "projection",
        "nodes",
        "edges",
        "dm_notes"
      ],
      "properties": {
        "schema_version": {
          "const": 1
        },
        "kind": {
          "const": "map-topology"
        },
        "book_id": {
          "$ref": "#/$defs/id"
        },
        "asset_id": {
          "$ref": "#/$defs/id"
        },
        "page": {
          "type": "integer",
          "minimum": 1,
          "maximum": 100000
        },
        "projection": {
          "enum": [
            "isometric",
            "regional",
            "grid",
            "diagram",
            "other"
          ]
        },
        "nodes": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/node"
          },
          "minItems": 1,
          "maxItems": 10000
        },
        "edges": {
          "type": "array",
          "items": {
            "$ref": "#/$defs/edge"
          },
          "minItems": 0,
          "maxItems": 10000
        },
        "dm_notes": {
          "type": "string",
          "maxLength": 8192
        }
      }
    },
    "text": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "schema_version",
        "kind",
        "book_id",
        "asset_id",
        "page",
        "language",
        "verbatim_text",
        "final_lf",
        "line_count",
        "text_sha256",
        "layout_required",
        "dm_clue_mapping"
      ],
      "properties": {
        "schema_version": {
          "const": 1
        },
        "kind": {
          "const": "handout-text"
        },
        "book_id": {
          "$ref": "#/$defs/id"
        },
        "asset_id": {
          "$ref": "#/$defs/id"
        },
        "page": {
          "type": "integer",
          "minimum": 1,
          "maximum": 100000
        },
        "language": {
          "type": "string",
          "maxLength": 8192,
          "minLength": 1
        },
        "verbatim_text": {
          "type": "array",
          "items": {
            "type": "string",
            "maxLength": 8192,
            "pattern": "^[^\\r\\n]*$"
          },
          "minItems": 1,
          "maxItems": 10000
        },
        "final_lf": {
          "type": "boolean"
        },
        "line_count": {
          "type": "integer",
          "minimum": 1,
          "maximum": 10000
        },
        "text_sha256": {
          "$ref": "#/$defs/sha"
        },
        "layout_required": {
          "type": "boolean"
        },
        "dm_clue_mapping": {
          "type": "array",
          "items": {
            "type": "object",
            "additionalProperties": false,
            "required": [
              "first",
              "last",
              "note"
            ],
            "properties": {
              "first": {
                "type": "integer",
                "minimum": 1,
                "maximum": 10000
              },
              "last": {
                "type": "integer",
                "minimum": 1,
                "maximum": 10000
              },
              "note": {
                "type": "string",
                "maxLength": 8192,
                "minLength": 1
              }
            }
          },
          "minItems": 0,
          "maxItems": 10000
        }
      }
    }
  }
}
```
