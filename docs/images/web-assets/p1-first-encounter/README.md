# P1 首个遭遇素材包 · 「法师的飞弹」（#377）

本目录是 [#377](https://github.com/ctrlshiftaltdel/TalkDND/issues/377) 的交付物：五件母版**只读引用**公开归档，按 [#376](https://github.com/ctrlshiftaltdel/TalkDND/issues/376) 的导出规范补齐消费尺寸、机器可读清单、静态状态预览与四档实测截图。母版不复制、不重编码；`derived/` 是本批唯一新增的图像文件。

视觉基准是 `docs/WEB-ASSET-STYLE.md` 的「山间观星台」。预览容器、状态语义和设计 token 沿用 [#396](https://github.com/ctrlshiftaltdel/TalkDND/issues/396) 已合并的原型（`docs/web-p0-prototype/assets/prototype.css`，只读 `@import`）。本目录不含存档、DM 秘密、规则书或冒险书文本。

## 文件

| 文件 | 内容 |
| --- | --- |
| [index.html](index.html) · [preview.css](preview.css) | 静态预览：素材消费位、六个状态、两项回退演示。无脚本、无 `fetch`、无状态提交。 |
| [manifest.json](manifest.json) | 机器可读清单：稳定 ID、来源、授权、尺寸、透明通道、哈希、玩家可见性与缺图回退。 |
| [derived/](derived/) | 9 份派生位图：背景缩略图 1、头像 512²/128² 各 2、法术图标 256²/64² 各 2。 |
| [evidence/viewport-320.png](evidence/viewport-320.png) | 320 CSS px 整页截图，320×7641。 |
| [evidence/viewport-360.png](evidence/viewport-360.png) | 360 CSS px 整页截图，360×7192。 |
| [evidence/viewport-390.png](evidence/viewport-390.png) | 390 CSS px 整页截图，390×6993。 |
| [evidence/viewport-430.png](evidence/viewport-430.png) | 430 CSS px 整页截图，430×6795。 |

## 五件母版与消费尺寸

| 用途 | 稳定 ID | 归档母版（只读） | 母版尺寸 / 透明 | 派生与消费尺寸 | 玩家可见性 | 缺图回退 |
| --- | --- | --- | --- | --- | --- | --- |
| 场景背景 | `p1.scene.observatory-banner.stage` | `character-hud/web/observatory-banner.webp` | 1200×600 / 无 | 舞台 100% 宽（≤430），高 `clamp(220px, 58vw, 300px)`，`cover` 焦点 50% 46%；另出 480×270 缩略图 | 玩家可见 | `p1.fallback.scene` |
| 玩家头像 | `p1.character.player.avatar-1254` | `encounter-p1-p3/encounter/player-avatar.png` | 1254² / 无 | 512² 详情、128² 列表、44×44 圆形 CSS 裁切 | 玩家可见 | `p1.fallback.portrait` |
| 敌方法师头像 | `p1.character.enemy-mage.avatar-1254` | `encounter-p1-p3/encounter/enemy-mage-avatar.png` | 1254² / 无 | 512² 详情、128² 列表、44×44 圆形 CSS 裁切 | **识别后**玩家可见；未识别单位改用通用占位 | `p1.fallback.portrait` |
| 魔法飞弹图标 | `p1.spell.magic-missile.icon-1254` | `encounter-p1-p3/encounter/magic-missile-icon.png` | 1254² / 有 | 256²、64²、24 CSS px SVG（`p1.spell.magic-missile.icon-24`） | 玩家可见 | `p1.fallback.spell` |
| 护盾术图标 | `p1.spell.shield.icon-1254` | `encounter-p1-p3/encounter/shield-icon.png` | 1254² / 有 | 256²、64²、24 CSS px SVG（`p1.spell.shield.icon-24`） | 玩家可见 | `p1.fallback.spell` |

两张 24 CSS px 图标直接引用 #376 的简化矢量产物（`p0-export/icons/spell/*-24.svg`），不重复提交；细节母版只用于 48–56 容器。多目标回归需要第三张头像时，使用已登记的通用占位 `p1.fallback.unknown`（`creatures/silhouettes/unknown.svg`），不加载任何专图。

## 派生文件与透明通道

| 稳定 ID | 文件 | 尺寸 | 字节 | SHA-256（前 16 位） | 透明 / 半透明像素 |
| --- | --- | --- | --- | --- | --- |
| `p1.scene.observatory-banner.thumb-480` | `derived/scene/observatory-banner-480x270.png` | 480×270 | 315,876 | `f59c28d93e8769bc…` | 0 / 0（RGBA 但完全不透明） |
| `p1.character.player.avatar-512` | `derived/avatars/player-512.png` | 512² | 504,749 | `7b2e352eba82bbd6…` | 0 / 0 |
| `p1.character.player.avatar-128` | `derived/avatars/player-128.png` | 128² | 32,909 | `bd73e490db1e0903…` | 0 / 0 |
| `p1.character.enemy-mage.avatar-512` | `derived/avatars/enemy-mage-512.png` | 512² | 469,788 | `9e33676f6fdcfe77…` | 0 / 0 |
| `p1.character.enemy-mage.avatar-128` | `derived/avatars/enemy-mage-128.png` | 128² | 31,004 | `49e50455ff24c750…` | 0 / 0 |
| `p1.spell.magic-missile.size-256` | `derived/icons/magic-missile-256.png` | 256² | 37,361 | `bfe7649f0c03f878…` | 54,995 / 9,459 |
| `p1.spell.magic-missile.size-64` | `derived/icons/magic-missile-64.png` | 64² | 3,360 | `4457b59a821c1621…` | 3,305 / 566 |
| `p1.spell.shield.size-256` | `derived/icons/shield-256.png` | 256² | 54,141 | `f64cb62a9df2be0b…` | 46,561 / 18,456 |
| `p1.spell.shield.size-64` | `derived/icons/shield-64.png` | 64² | 4,388 | `f38faca1b01a1eba…` | 2,853 / 1,119 |

- 背景与头像的源图本身没有 alpha 通道；派生 PNG 写成 RGBA 但每个像素 alpha 都是 255（`transparent=0`、`partial=0`），圆形头像靠 CSS 裁切，不靠透明边。
- 两张法术图标保留母版的透明背景：256² 的 `magic-missile` 有 54,995 个全透明像素，`shield` 有 46,561 个；64² 仍可辨认。
- **交叉校验**：`magic-missile-256.png` 与 `magic-missile-64.png` 的 SHA-256 与归档 `items-spells/icons/png/spell-magic-missile-256.png` / `-64.png` 完全一致，说明本批的重采样参数与既有导出批次一致。`shield-256/64` 是首次导出。
- 派生方式：8 张 PNG 用 Windows System.Drawing（`HighQualityBicubic`、`SourceCopy`、`TileFlipXY`、96 dpi）从 1254² 源图重采样；480×270 缩略图的源是 WebP，本机 GDI+ 无法解码，改用 Chromium 画布 `drawImage`（`imageSmoothingQuality=high`）一次性转换。两者都是一次性本机转换，转换脚本不入库。

完整哈希、来源母版、派生参数与每项用途见 [manifest.json](manifest.json)。**校验口径**：全部 26 条 `sha256` / `bytes` 都按 Git blob 的原始字节（`git cat-file blob HEAD:<path>` / `git cat-file -s HEAD:<path>`）计算，不是 Windows 工作树字节；顶层 `hash_basis` 记录同一口径。`core.autocrlf=true` 的检出会把文本文件（HTML、CSS、SVG）换成 CRLF，直接对工作树跑 `sha256sum` 或看文件字节数会与清单不同；PNG/WebP 不受影响。

## 清单字段

`manifest.json` 的每个条目记录：

| 字段 | 含义 |
| --- | --- |
| `id` | 稳定 ID，格式 `p1.<类别>.<对象>.<变体>` |
| `path` | 相对本目录的路径；`source-reference` 用 `../` 指向公开归档，只读引用 |
| `kind` | `source-reference` / `derived` / `fallback-reference` / `style` / `evidence` |
| `source` | 母版路径、格式、像素尺寸、alpha 通道与 SHA-256 |
| `derivation` | 派生方式（仅 `derived`） |
| `consumption` | 消费位与显示尺寸 |
| `license` | 公开归档授权依据 |
| `visibility` | 玩家可见性；敌方头像标注「识别后才可见」 |
| `fallback` | 缺图时使用的已登记回退 ID |
| `size` / `bytes` / `sha256` / `alpha_channel` | 文件自身的尺寸、**Git blob 字节数**、blob SHA-256 与透明通道；派生 PNG 另记 `transparent_px` / `partial_px` |

## 哈希与字节的校验口径

本批 26 条记录全部按**提交后的 Git blob 原始字节**核对，而不是 Windows 工作树文件：

```bash
git cat-file -s HEAD:<path>
git cat-file blob HEAD:<path> | sha256sum
```

`core.autocrlf=true` 的检出会把文本文件（`index.html`、`preview.css`、SVG）转换为 CRLF。工作树中的这些文件因此比 blob 多出换行字节，`sha256sum <path>` 的结果也不同；PNG/WebP 是二进制，工作树与 blob 完全一致。不要用 `Get-FileHash` 或直接 `sha256sum` 核对文本记录。

26/26 条核对结果（2026-11-30，`git cat-file`）：0 条记录不符；9 个被多条记录共享的 `source` 路径全部一致，且 `source.sha256` 等于该文件的 blob 哈希。修正的四条文本 SVG：

| 稳定 ID | 路径 | blob 字节 | blob SHA-256 |
| --- | --- | --- | --- |
| `p1.spell.magic-missile.icon-24` | `../p0-export/icons/spell/magic-missile-24.svg` | 299 | `8e3828efa5a901c8f354c894cb84873d90f30091bcec22b8eb254d441b9f12e5` |
| `p1.spell.shield.icon-24` | `../p0-export/icons/spell/shield-24.svg` | 285 | `5fa4e599a89c7fbedfc50f96fdceae4ee3008f9167562cc3e9cf50dd86fd129c` |
| `p1.fallback.portrait` | `../class/marks/portrait-fallback.svg` | 280 | `9cc308911dd8d7339d8d188a2be2f90d70d924b73a5533c479284c60455029c2` |
| `p1.fallback.spell` | `../encounter-p1-p3/icons/ui/spells.svg` | 324 | `66de67de63b6c0441418abde3a58c1bf2690f1420c9f34ee85d8c5e2c9de12bb` |

前三条的 blob 哈希与 #376 的 `p0-export/manifest.json` 对同一文件的记录一致；`spells.svg` 不在该清单内，按同一 blob 方法核对。工作树 CRLF 版本分别是 303 / 289 / 281 / 328 字节，不能用来核对清单。

## 预览：六个状态与两项回退

[index.html](index.html) 用 #396 的手机竖屏容器按顺序展示：

1. **普通回合**：建议行动与自由输入可用，无待决反应。
2. **护盾待决**：两个选项都未选中（`aria-pressed="false"`、虚线边、无填充），页面不预选；自由输入保留位置但暂停。
3. **明确使用护盾术**：已选择、法术位 2→1、反应消耗、飞弹伤害为 0（合成展示值）。
4. **明确放弃**：已选择、资源保留、3 枚飞弹合计 12 点伤害（合成展示值）。
5. **断线 / 重连**：重连只恢复订阅与状态查询，不自动重发输入、不提供盲重试；自由输入暂停。
6. **结果待核对**：文字明确「不是已结算，也不是失败」；只提供只读记录与状态核对两个动作。
7. **未识别敌人**：通用占位 + 「外观未知 / HP 未知」，不显示真名、数值或弱点；行动区仍可用。
8. **缺图回退**：场景用通用场景图，头像用通用占位；连回退图也缺失时只留文字块，不出现破图；行动与自由输入保持可读、可操作。

所有数值与状态都是**合成示例**，不是 #355 的实测值。实际 Web 请求、网络恢复、权限与真机验收留给后续运行时任务。

## 复现与实测

在仓库根目录启动静态服务（本页素材全部是相对路径）：

```bash
uv run --no-project python -m http.server 8141
```

打开 `http://127.0.0.1:8141/docs/images/web-assets/p1-first-encounter/index.html`，把视口宽度设为 320 / 360 / 390 / 430 CSS px。

位图派生哈希复核（二进制，工作树与 blob 一致；已在本机执行，退出码 0）：

```bash
sha256sum docs/images/web-assets/p1-first-encounter/derived/*/*.png
```

文本文件（HTML、CSS、SVG）按 blob 校验，例如：

```bash
git cat-file -s HEAD:docs/images/web-assets/p1-first-encounter/index.html
git cat-file blob HEAD:docs/images/web-assets/p1-first-encounter/index.html | sha256sum
```

**四档实测（2026-11-30，浏览器模拟）**：

| 视口宽 | clientWidth | scrollWidth | 横向溢出 | 破图 | 小命中区（<44） | 页面高 | 截图高 | 截图 SHA-256（前 16 位） |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 320 | 320 | 320 | 0 处 | 0 | 0 | 7640 | 7641 | `3e1710a5659e8807…` |
| 360 | 360 | 360 | 0 处 | 0 | 0 | 7191 | 7192 | `b4e1ec59f87cf80b…` |
| 390 | 390 | 390 | 0 处 | 0 | 0 | 6992 | 6993 | `002278b935750b74…` |
| 430 | 430 | 430 | 0 处 | 0 | 0 | 6795 | 6795 | `01d90b8c93854007…` |

- 测量方法：`document.documentElement.clientWidth/scrollWidth`；逐区检查 `.options`、`.reaction`、`.free-input`、`.actions`、`.hud`、`.state-line`、`.panel`、`.asset-row`、`.fallback-scene`、`.text-fallback` 的 `scrollWidth ≤ clientWidth` 且右边界不超过 `clientWidth`；破图按 `img.naturalWidth === 0` 计数；小命中区按 `button`、`input`、`a[href]` 的 `getBoundingClientRect()` 任一边 <44 计数。
- 预览页用 CSS 隐藏滚动条（模拟移动端覆盖式滚动条），横向溢出仍由 `scrollWidth` 实测，不用 `overflow-x: hidden` 掩盖。
- 截图高与页面高的差值：320 / 360 / 390 多 1 px，430 相同。采集前把 `body` 的 `min-height` 取整，避免最大滚动位置落在半像素上；多出的 1 px 是页面底色。

## 截图方法

- 用 1800 CSS px 高的视口分段截图，段边界取在面板之间的 12 px 间隔中点（纯背景行），再按实际 `scrollY` 拼接；不使用浏览器 `fullPage`。
- 每个分段连续截两张，要求字节完全一致才接受，避免本机 Chromium 偶发的首帧空白或旧帧；同一位置重复截图已验证字节一致。
- 拼接后逐张检查：**无重复 120 行块**；顶部 900 行块在下方最多只有 16–19 行相同（均为重复的背景行，不是重复图块）；底部无空白填充；每个拼接缝的切行在相邻两张截图中**逐像素相同**。
- 本机 `fullPage` 会重复首屏（#376 已记录），所以本批不使用；四张截图都是拼接结果。

## 授权

归档素材是项目所有者批准公开的原创合成样张（2026-11-29，见 `docs/PROJECT-CHARTER.md` 的 Decision Log、[#386](https://github.com/ctrlshiftaltdel/TalkDND/issues/386) 与 [#391](https://github.com/ctrlshiftaltdel/TalkDND/issues/391)）。本批只引用这些文件并派生小图，沿用同一决定；新的媒体承诺、依赖或权限变化由所有者另行确认。

## 回退与移除

- 素材缺失时按 `fallback` 链降级：专图 → 通用场景 / 通用头像 / 通用法术图标 → 纯文字块；尺寸与舞台高度不变，行动区保持可读、可操作。
- 撤回本批：删除本目录即可，不改产品代码、schema、规则数据或 CI。

## 已知限制与范围外

- **真机未测**：没有实体手机、移动 Safari/Chrome、软键盘或触控采样；以上全部是 Windows 11 + ZCode 内置 Chromium（IAB）的桌面浏览器模拟。
- 预览是静态页面：按钮不提交状态，断线、重连、权威状态核对与请求回执都属于后续 Web 运行时任务。
- 本批不产出 WebP 派生（除既有归档外），不制作动效、音频或 PWA 图标；这些按 `docs/WEB-ASSET-PLAN.md` 的后续批次处理。
- 480×270 缩略图由 Chromium 画布转换；若后续需要统一工具链，可在 Web 构建管线中重新生成并更新清单哈希。
