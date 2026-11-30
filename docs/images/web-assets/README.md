# TalkDND Web 素材归档

归档包含 334 份唯一图像（155 PNG、156 SVG、23 WebP），对应十六批打样及两张补充截图中的 369 个来源条目。沿用「山间观星台」确认的写实奇幻基准，包含母版、导出变体和合成界面截图。项目使用这些文件作为设计参考。 [风格基准](../../WEB-ASSET-STYLE.md) · [用途、目标尺寸与生成顺序](../../WEB-ASSET-PLAN.md)

| 批次目录 | 主要用途 |
| --- | --- |
| `style/` | 概念板、场景背景和角色立绘，作为色彩、材质和构图基准 |
| `encounter-p1-p3/` | 遭遇场景、战役封面、角色、玩家资料、反应与选项图形 |
| `tactical-p5/` | 战术底图、地图道具、贴图、棋子和叠加图形 |
| `class/` | 建卡的职业图标、立绘和小屏预览 |
| `origins/` | 建卡的背景场景、族裔肖像和选项图形 |
| `low-level/` | 低等级遭遇的地点、角色和玩家资料 |
| `creatures/` | 生物肖像、棋子和战术图 |
| `items-spells/` | 物品与法术的母版、小图和界面图标 |
| `brand/` | 标志、网站图标、分享图和合成发布截图 |
| [`exploration/`](exploration/README.md) | 密林古道、海岸渡口和荒原营地，用于探索、旅途和休整。附 WebP 导出与竖屏裁切 |
| `character-hud/` | 歌利亚和半身人头像、缺省图、观星台裁切与 24 px HUD 和状态图标 |
| `forest-crossroads/` | 林间岔路无网格底图、分块、地表图块和石阶 |
| `regional-floor/` | 林谷区域、驿道石堡玩家楼层及木桥 |
| `creature-expansion/` | 怪异生物与邪魔的原创详图、棋子及揭示状态 |
| `ferry-items-spells/` | 医师工具包、侦测魔法、河谷渡牌及鉴定回退 |
| `terrain-door/` | 土路至草地、浅水至泥岸四向过渡与同锚点门状态 |

[机器可读清单](manifest.json) 为每份图像记录归档路径、文件字节数、SHA-256，以及 PNG、WebP 的像素尺寸和 alpha 通道或 SVG 的 `viewBox`。`aliases` 列出各批次的原始相对名称。按原名查找时，使用对应记录里的 `path`。字节完全相同的文件只保留一份。位图的 alpha 字段表示文件带透明通道，具体留白和透明范围随构图而定。

## 5.5e 补充批次

- **建卡与 HUD。** 头像以脸部为中心，可裁为 128 px 圆形。缺省图用于无图的战役、地点或资料。HUD 图标配状态文字，SVG 按 24 CSS px 样例核对。 [建卡与 HUD 预览](character-hud/review/390.png)
- **林间岔路。** 玩家可见整图由四个 12×8 格的无损分片组成。全图 24×16 格，格距 128 px，左上角为原点。石阶摆件覆盖 2×2 格，使用中心锚点。网格、路径和地形规则是独立图层。 [网格示意](forest-crossroads/review/grid-preview.png) · [三种地表](forest-crossroads/review/terrain-repeat.png)
- **林谷与驿道石堡。** 区域图只叠加已知地标和路线，楼层图面向已探索区域。木桥摆件为 2×3 格，使用中心锚点。 [区域与楼层预览](regional-floor/review/mobile-390.png)
- **生物家族与渡口。** 家族未揭示时使用通用棋子。家族或特定个体已识别后才选择对应图，实战占格取自引擎。渡牌在已鉴定状态显示专图，其他状态保留通用外观和文字。医师工具包与侦测魔法沿用其图标类别处理缺图。 [家族预览](creature-expansion/review/family-known.png) · [未鉴定预览](ferry-items-spells/review/unidentified.png) · [已鉴定预览](ferry-items-spells/review/identified.png)
- **过渡与门。** 过渡的方位指草地或泥岸在图块的哪一侧。透明图块叠在同相位的土路或浅水底材上，128 和 256 px 各覆盖一格，缺图时回退到对应实底。两态木门共用 128×128 px、1×1 格、中心锚点 (64,64)，门柱东西排列，开门扇朝南。已揭示且已知状态时显示对应图片，缺图时用状态文字。未揭示时省略图和状态。通行和掩护来自引擎。 [平铺](terrain-door/review/terrain-repeat.png) · [地图叠加](terrain-door/review/forest-overlay.png) · [木门切换](terrain-door/review/door-swap.png)

两张早期合成预览展示 390 px 视口下的场景和战术棋盘。 [P3 场景](encounter-p1-p3/mobile-preview-390.png) · [P5 战术棋盘](tactical-p5/mobile-preview-390.png)

[生成母版提示词](source-prompts.json)记录这六批中使用 ImageGen 生成的母版。静态样张用于设计和资产核对，实际资源请求、权限、交互和手机真机验收仍由对应 Web 任务验证。 [归档任务 #391](https://github.com/ctrlshiftaltdel/TalkDND/issues/391)

## 样张

概念板展示场景、角色立绘、法术图标与反应选项如何共用一套视觉语言。

![山间观星台四格概念板](style/concept-board.png)

旅店背景把琥珀灯光留给室内局部，并为叠加角色与对话留出低细节空间。

![低等级遭遇旅店场景](low-level/assets/inn-room.png)

蓄水池俯视底图表现水面、石墙和走道，供战术布局预览。

![蓄水池战术底图](creatures/art/cistern-tactical-base.png)

分享图用同源观星台画面展示品牌与标题的横版排布。

![TalkDND 分享图](brand/share/talkdnd-share-1200x630.png)
