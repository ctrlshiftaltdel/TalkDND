# Web P0 · 手机竖屏交互原型（#396）

本目录是 [#396](https://github.com/ctrlshiftaltdel/TalkDND/issues/396) 交付的**静态设计样例**，为 [#351](https://github.com/ctrlshiftaltdel/TalkDND/issues/351) 的 P0 与 [#376](https://github.com/ctrlshiftaltdel/TalkDND/issues/376) 提供可审阅的目标容器。它只有 HTML 与 CSS：没有框架、脚本、服务、认证、持久化或网络恢复实现；提交、权限、事务权威与真实恢复都留在 #351 的对应任务。

- 场景沿用 [#355](https://github.com/ctrlshiftaltdel/TalkDND/issues/355) 的合成 SRD 场景「法师的飞弹」（Shield 待决、显式 take/pass、原骰续跑、资源与伤害至多一次）。
- 自动化边界沿用 [#358](https://github.com/ctrlshiftaltdel/TalkDND/issues/358)：`player_choice` 与 `reaction` 禁止 `auto`，玩家选择不得自动代做。
- 素材全部取自 [#386](https://github.com/ctrlshiftaltdel/TalkDND/issues/386) / [#391](https://github.com/ctrlshiftaltdel/TalkDND/issues/391) 的已归档公开样张，无新增素材、无版权文本。
- 视觉基准是 [WEB-ASSET-STYLE.md](../WEB-ASSET-STYLE.md) 的「山间观星台」；旧版 390 px 布局只作历史记录，不再是目标容器。

## 入口

| 页面 | 状态 | 内容 |
| --- | --- | --- |
| [index.html](index.html) | —— | 状态索引、容器尺寸、素材来源、缺图回退、长中文样例 |
| [states/turn.html](states/turn.html) | 普通回合 | 无待决反应；建议行动 + 自由输入可用 |
| [states/shield-pending.html](states/shield-pending.html) | 护盾待决 | 两个选项都未选中、无预选、不自动选择；自由输入暂停但保留位置 |
| [states/shield-take.html](states/shield-take.html) | 明确使用 | 已选择并结算：法术位 2→1、反应消耗、飞弹伤害 0（展示数据，非实测） |
| [states/shield-pass.html](states/shield-pass.html) | 明确放弃 | 已选择并结算：资源保留、3 枚飞弹合计 12 点（展示数据，非实测） |
| [states/disconnected-unverified.html](states/disconnected-unverified.html) | 断线 · 结果待核对 | 无自动选择、无盲重试；文字明确「不是已结算，也不是失败」 |

打开方式（两种都已实测，环境见「四档视口实测证据」）：

1. **直接打开**：用本机浏览器打开 `docs/web-p0-prototype/index.html`（`file://`）。页面没有脚本、`fetch`、模块导入或服务端路径，素材全部是相对链接，因此不需要服务器。
2. **本地静态服务（必须在仓库根目录启动）**：在仓库根目录运行 `uv run --no-project python -m http.server 8137`，访问 `http://127.0.0.1:8137/docs/web-p0-prototype/index.html`。

> 不要把 `docs/web-p0-prototype/` 当作服务根。页面里的素材是 `../../images/web-assets/...`，以本目录为根启动后这些请求会落到服务根之外；实测 `http://127.0.0.1:8138/index.html` 的 10 张图全部 404（CSS 仍生效，页面看似正常但无图）。本目录依赖仓库根作为服务根。

所有页面之间用底部「状态预览」互相跳转，可逐一查看。

## 素材引用

源文件都在 `docs/images/web-assets/`（下文路径相对 `docs/`）；本原型只读取，不复制、不派生、不新增。

| 用途 | 文件 | 原始尺寸 | 本原型显示 |
| --- | --- | --- | --- |
| 场景舞台背景 | `images/web-assets/character-hud/web/observatory-banner.webp` | 1200×600 WebP | 全宽，`.stage` 高 `clamp(220px, 58vw, 300px)`，`object-fit: cover`，焦点 `50% 46%` |
| 玩家头像 | `images/web-assets/encounter-p1-p3/encounter/player-avatar.png` | 1254×1254 PNG | 圆形 44×44（队伍卡），`object-fit: cover` |
| 敌方法师头像 | `images/web-assets/encounter-p1-p3/encounter/enemy-mage-avatar.png` | 1254×1254 PNG | 圆形 44×44，红色描边区分敌方 |
| 护盾术图标 | `images/web-assets/encounter-p1-p3/encounter/shield-icon.png` | 1254×1254 PNG | 容器 56×56，图 48×48，留 4px 安全边 |
| 魔法飞弹图标 | `images/web-assets/encounter-p1-p3/encounter/magic-missile-icon.png` | 1254×1254 PNG | 仅说明页展示；24 CSS px 简化轮廓未单独导出，见「已知缺口」 |
| 状态图标 | `images/web-assets/character-hud/icons/hud/turn-current.svg`、`images/web-assets/encounter-p1-p3/icons/ui/reaction.svg`、`images/web-assets/encounter-p1-p3/icons/ui/offline.svg`、`images/web-assets/encounter-p1-p3/icons/ui/check.svg`、`images/web-assets/character-hud/icons/feedback/result-unverified.svg`、`images/web-assets/character-hud/icons/feedback/empty.svg` | SVG `0 0 24 24` | 状态行 22×22，按钮与徽标 16–24 |
| 品牌标 | `images/web-assets/brand/brand/brand-mark-light.svg` | SVG `0 0 64 64` | 24×24 |
| 竖屏主视觉 | `images/web-assets/character-hud/web/observatory-portrait.webp` | 1080×1920 WebP | 说明页画廊，未进入状态页 |

授权与可见性：这些文件由 #386 / #391 归档，均为原创合成样张，公开可分发；原型不引用任何真实存档、DM 秘密或规则书文本。

## 容器与裁切

全部尺寸单位是 CSS px，宽度上限 430。token 与类名集中在 [`assets/prototype.css`](assets/prototype.css)：

| 容器 | 类名 | 尺寸 | 裁切 / 回退 |
| --- | --- | --- | --- |
| 场景舞台 | `.stage` | 宽 = 视口宽（≤430），高 `clamp(220px, 58vw, 300px)` → 320/360/390/430 分别为 220/220/226/249 | 1200×600 横幅 `cover`，`object-position: 50% 46%`，叠加上下渐变幕保证标题可读 |
| 队伍头像 | `.hud__card img` | 44×44 圆形 | 1254² 源图 `cover` + `border-radius: 50%` |
| 法术图标 | `.reaction__icon` / `img` | 容器 56×56，图 48×48 | `contain`，4px 安全边 |
| 状态图标 | `.state-line img` | 22×22 | SVG `currentColor`，随文字色变化 |
| 行动选项 | `.option` | 最小高 44 | 文字 `overflow-wrap: anywhere`，不截断 |
| 反应按钮 | `.reaction-btn` | 双列，最小高 56 | 未选 = 虚线无填充；已选 = 2px 实线青边 + 对勾 + 「已选择」文字 |
| 输入与发送 | `.free-input__field` / `__send` | 最小 44×44 | 禁用时保留位置与占位文字 |
| 状态导航 | `.state-nav a` | 最小高 44 | 两列，5 项时末项整行 |

缺图回退：素材缺失时使用同尺寸容器 `.art-fallback`（虚线框 + 图标 + 文字），不请求任何文件、不改变布局。说明页给出头像缺失与场景缺失两个示例。页面图片全部带 `alt`，头像另有 `width`/`height` 防止布局抖动。

## 数值口径

结果页台账把两层信息分开，不能混读：

| 层级 | 内容 | 来源 |
| --- | --- | --- |
| 行为依据 | Shield 窗口在任何伤害骰之前逐个去重目标提出；take 消耗反应与 1 环法术位并施加 `shielded`（带 magic-missile 标记的伤害为 0）；pass 只对放弃者按重放骰结算；资源与伤害至多一次；飞弹待决的骰前缀为空 | #355 的 CLI 合成回归（已 VERIFIED） |
| 展示数据 | 冒险者 18 / 18 HP、法术位 2、灰发法师 22 HP；pass 后 18 → 6、飞弹 3 / 4 / 5 = 12 | 本原型自拟，只用于排版与状态对照；**不是实测，也不承诺运行时数值** |

#355 回归里的角色常量（Hero AC 14 / 40 HP、Bystander 20 → 15–18、Source 法术位 2）没有搬进原型，避免把测试夹具当成产品数值。两个结果页在台账上方标了「以下为合成展示数据，不是 #355 的实测数值」，页尾再说明 #355 提供的是行为依据。

## 从 #355 / #358 继承的限制

原型必须与已验收的基线一致，不能顺手做出基线不支持的能力：

- **#355 · 待决窗口**：Shield 的 `on_targeted_spell` 窗口在任何飞弹伤害骰掷出之前逐个去重目标提出，待决期间状态写命令被拒，确认后才按原 seed/nonce 重放并逐枚结算。原型据此在待决页暂停自由输入并保留位置。
- **#355 · 原骰语义**：飞弹场景的待决骰前缀为空，伤害骰在确认后的重放中掷出；原型在待决页写「已冻结的骰前缀：无」，不暗示伤害已预掷。
- **#355 · 至多一次**：take / pass 的资源与伤害只结算一次——这是 #355 提供的行为依据。两个结果页的台账数字（法术位 2→1、HP 18→6、飞弹 3/4/5）是原型自拟的合成展示数据，不是 #355 的实测值，见「数值口径」。
- **#355 · 结果判定**：现有 CLI 没有请求级回执与命令标识，`status`/`log` 只能回答「权威状态现在是 X」。因此断线页用「结果待核对」并列出两种可能，不给成功/失败断言、不提供盲重试。
- **#355 · 可见性**：`--player` 名称遮罩不是 Web 权限边界；原型只展示玩家可见字段（如不展示敌方法术位），可见性过滤本身仍待 #351 定义。
- **#358 · 禁止 auto**：`player_choice` 与 `reaction` 在写入与加载两侧都被拒绝设为 `auto`；原型因此固定「无预选、无自动选择」，两个选项都 `aria-pressed="false"`。
- **#358 · 没有请求—应答台账**：现有工具没有「已询问 / 等待中 / 明确拒绝 / 结果未知」的事件载体；原型只做状态文字，不声称这些控制点已实现。

## #376 复用入口

#376 需要「手机原型提供目标容器」来验收导出规格，可直接复用：

1. **容器与尺寸**：`assets/prototype.css` 顶部的 `:root` token（配色、`--tap: 44px`、`--stage-h`、圆角）与 `.stage`、`.reaction__icon`、`.hud__card img`、`.state-line img` 四组固定容器。导出时按「容器尺寸 + `object-fit`」对齐，不要按图片原始像素对齐。
2. **状态枚举**：五个状态页就是 #376 要覆盖的「普通 / 待决 / 使用 / 放弃 / 结果待核对」，组件状态清单可直接引用页面名。
3. **图标格位**：`.state-line img`（22）、按钮内 20、导航 24、法术容器 48。24 CSS px 的简化轮廓是 #376 的待补导出项。
4. **回退演示**：`.art-fallback` 给出缺图时的同尺寸文字容器，#376 可把它当作「缺省素材」验收对象。

## 四档视口实测证据

环境：Windows 11（10.0.26100）x64、Git Bash、ZCode 内置浏览器（In-app Browser，Chromium 内核，视口经 Playwright `setViewportSize` 设定）、仓库根目录的 `uv run --no-project python -m http.server 8137`。**这是浏览器模拟，不是真机。**

打开方式分别验证：

- **静态服务**：内置浏览器访问 `http://127.0.0.1:8137/docs/web-p0-prototype/index.html`，四档测量与截图都在这条路径上完成。
- **直接打开**：内置浏览器禁止 `file:` 导航（`Blocked URL`），改用系统安装的 Google Chrome 无头模式渲染 `file:///…/docs/web-p0-prototype/index.html`，CSS 与素材正常加载，见 [evidence/direct-open-file-wide.png](evidence/direct-open-file-wide.png)。该截图是 1024 CSS px 宽窗口的桌面取景，**不用作 390 档度量**；它只证明 `file://` 下相对素材可用。无头 Chrome 在 Windows 上不接受小于约 440 CSS px 的窗口，所以没有用它做窄屏测量。
- **服务根反例**：以 `docs/web-p0-prototype/` 为根启动 `python -m http.server 8138` 后访问 `/index.html`，实测 10 张图全部 `naturalWidth = 0`（404），CSS 正常；因此 README 只保留仓库根启动这一种服务方式。

每个状态、每个宽度都用页面内 JavaScript 读取 `document.documentElement.clientWidth / scrollWidth`、逐元素 `getBoundingClientRect()` 与 `img.naturalWidth`，结果如下（2026-11-30，head 见 PR）：

| 视口 CSS px | clientWidth（含 15px 滚动条后） | 横向溢出 | 关键触控目标最小值 | 破图 |
| --- | --- | --- | --- | --- |
| 320 | 305 | 无（scrollWidth = clientWidth） | 44×44 | 0 |
| 360 | 345 | 无 | 44×44 | 0 |
| 390 | 375 | 无 | 44×44 | 0 |
| 430 | 415 | 无 | 44×44 | 0 |

- 覆盖页面：`index.html` 与五个状态页，共 6 页 × 4 宽度 = 24 组，全部 `horizOverflow=false`、`badElements=0`、`smallTargets=[]`、`brokenImages=0`。
- 关键触控目标统计范围：`a[href]`、`button`、`input`；说明页最初的两处行内文本链接高度不足 44，已改为块级按钮后复测通过。
- 视口宽 320 时 `clientWidth` 为 305（含滚动条），比目标更窄，仍无溢出；此时 HUD 由两列改为单列（`@media (max-width: 359px)`），避免数值被挤断。
- 长中文：说明页「长中文与最窄视口」段落是无空格连续中文，320 档逐行断行、无溢出。
- 缺图回退：说明页用 `.art-fallback` 演示头像与场景缺失；实测所有状态页 `img.naturalWidth > 0`（无破图），回退容器不请求文件。

截图（本机浏览器模拟，均为 1900 CSS px 高的单屏截图，宽度即目标宽度）：

| 文件 | 视口 | 说明 |
| --- | --- | --- |
| [evidence/shield-pending-320.png](evidence/shield-pending-320.png) | 320×1900 | 最窄档，HUD 单列 |
| [evidence/shield-pending-360.png](evidence/shield-pending-360.png) | 360×1900 | |
| [evidence/shield-pending-390.png](evidence/shield-pending-390.png) | 390×1900 | |
| [evidence/shield-pending-430.png](evidence/shield-pending-430.png) | 430×1900 | |
| [evidence/turn-390.png](evidence/turn-390.png) | 390×1900 | 普通回合 |
| [evidence/shield-take-390.png](evidence/shield-take-390.png) | 390×1900 | 使用护盾术 |
| [evidence/shield-pass-390.png](evidence/shield-pass-390.png) | 390×1900 | 放弃护盾术 |
| [evidence/disconnected-unverified-390.png](evidence/disconnected-unverified-390.png) | 390×1900 | 断线 · 结果待核对 |
| [evidence/index-390.png](evidence/index-390.png) | 390×1900 | 说明页首屏（整页高 3844，截图只覆盖前 1900） |
| [evidence/direct-open-file-wide.png](evidence/direct-open-file-wide.png) | 1024×2200 | `file://` 直接打开（系统 Chrome 无头，桌面取景，非窄屏度量） |

真机证据：**未执行**。本次没有任何实体手机、移动 Safari/Chrome 或真实触控采样；软键盘弹出、地址栏收放、`dvh` 实际值、触摸精度都未验证。按 #396 要求，模拟与真机分开记账——上表与截图只代表桌面浏览器模拟。

## 检查命令与结果

在本目录所在分支、仓库根目录执行（实际退出码见 PR 证据矩阵）：

```bash
uv run --no-project python scripts/validate_kit.py --project-ready
cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- check-leaks
cargo run --manifest-path tools/talkdnd-dev/Cargo.toml -- check-letsplay
```

离线链接检查由 CI 的 `markup` job（`lychee --offline`）与 `scripts/validate_kit.py` 的相对链接扫描覆盖；本机无 `lychee`，以同 head CI 为准。

## 已知缺口与范围外

- 24 CSS px 的魔法飞弹简化轮廓未导出；当前用通用法术轮廓 SVG 占位，记为 #376 待补项。
- 真机、软键盘、`dvh`、网络恢复、断线重连全部未实测，属 #351 的运行时任务。
- 页面内按钮不连接任何服务；「使用 / 放弃」由两个独立页面表达，点击按钮不会改变状态。
- 自由输入只保留位置与禁用态，没有输入法、软键盘与长文本提交的实现。
- 回退方式：本目录是新增文件集合，撤回即 `git revert` 本 PR 的单个提交，无代码、schema 或 CI 影响。
