# P0 素材导出 · 验收样例（#376）

本目录是 [#376](https://github.com/ctrlshiftaltdel/TalkDND/issues/376) 的验收产物：一份四档预览板、四张 1:1 截图、两枚 24 CSS px 派生图标和一份机器可读清单。视觉基准与导出规则写在 [WEB-ASSET-STYLE.md](../../../WEB-ASSET-STYLE.md)，这里只放产物、复现方式和实测记录。

素材全部来自 `docs/images/web-assets/` 的公开归档（#386 / #391），只读引用，不复制、不重编码。目标容器是 [#396](https://github.com/ctrlshiftaltdel/TalkDND/issues/396) 已合并的手机原型（`docs/web-p0-prototype/`）。本目录不含存档、DM 秘密、规则书或冒险书文本。

## 文件

| 文件 | 内容 |
| --- | --- |
| [board-4width.png](board-4width.png) | **四档预览板**：320 / 360 / 390 / 430 CSS px 四列 1:1 并排，1600×2160 |
| [preview.html](preview.html) · [preview.css](preview.css) | 板内单档页面：背景裁切、透明人物、24 px 图标、组件状态、缺图回退、玩家可见性 |
| [board.html](board.html) | 用四个固定宽度 iframe 组装预览板；iframe 高 2040 |
| [viewport-320.png](viewport-320.png) | 320 档整页截图，320×2006 |
| [viewport-360.png](viewport-360.png) | 360 档整页截图，360×1939 |
| [viewport-390.png](viewport-390.png) | 390 档整页截图，390×1906 |
| [viewport-430.png](viewport-430.png) | 430 档整页截图，430×1929 |
| [icons/spell/magic-missile-24.svg](icons/spell/magic-missile-24.svg) | 派生：魔法飞弹 24 px 简化轮廓（三枚斜向光矢） |
| [icons/spell/shield-24.svg](icons/spell/shield-24.svg) | 派生：护盾术 24 px 简化轮廓（盾形） |
| [manifest.json](manifest.json) | 稳定 ID → 路径、格式、尺寸、源母版与 SHA-256 |

## 复现

必须在仓库根目录启动静态服务，页面里的素材是 `../…` 相对路径：

```bash
uv run --no-project python -m http.server 8140
```

- 单档：`http://127.0.0.1:8140/docs/images/web-assets/p0-export/preview.html`，把视口宽度设为 320 / 360 / 390 / 430 CSS px。
- 预览板：`http://127.0.0.1:8140/docs/images/web-assets/p0-export/board.html`，视口 1600×2160。
- 页面无脚本、无 `fetch`、无服务端路径；图标是 SVG，背景与立绘是相对路径的归档文件。

**整页截图的采集方式**：用同宽 iframe（无滚动条）承载 `preview.html`，把 iframe 高度设为内容高度，再以「视口截图」保存。不要用浏览器的 `fullPage` 截图：本机 Chromium 在页面高于视口时会把首屏重复拼成图块（2026-11-30 的四张旧图就是这样损坏的，已在本分支替换）。

## 四档实测（2026-11-30，浏览器模拟）

环境：Windows 11 10.0.26100 x64、Git Bash、ZCode 内置浏览器（Chromium 内核，视口经 `setViewportSize` 设定）。**这是浏览器模拟，不是真机**：没有实体手机、移动 Safari/Chrome、软键盘或真实触控采样。

| 视口宽 | clientWidth | scrollWidth | 横向溢出 | 破图 | 小命中区（<44） | 页高（截图高） | 舞台 | 图标 | 头像 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 320 | 320 | 320 | 无 | 0 | 0 | 2004（2006） | 278×220 | 24×24 | 44×44 |
| 360 | 360 | 360 | 无 | 0 | 0 | 1937（1939） | 318×220 | 24×24 | 44×44 |
| 390 | 390 | 390 | 无 | 0 | 0 | 1903（1906） | 348×226.2 | 24×24 | 44×44 |
| 430 | 430 | 430 | 无 | 0 | 0 | 1927（1929） | 388×249.4 | 24×24 | 44×44 |

- 破图判定：`img.naturalWidth === 0` 计数；小命中区判定：`a[href]`、`button`、`input` 的 `getBoundingClientRect()` 任一边 < 44 计数。
- 舞台宽 = clientWidth − 卡片外边距 20 − 内边距 20 − 边框 2；高按原型 token `clamp(220px, 58vw, 300px)`。
- 预览板本身：`clientWidth 1600 = scrollWidth 1600`，无横向溢出；四个 iframe 内容高 2004 / 1937 / 1903 / 1927，均在 2040 内完整显示。
- 320 档按钮高 60.5（最小高 56，文字换成两行），360/390/430 档 56；状态行均 45，缩放行 80.8。
- 页高是 `body` 高度；截图比它多 2 px，用来避免 iframe 出现滚动条。

截图宽 = 视口宽 = clientWidth（iframe 无滚动条）；预览板与单档截图同宽，可直接对照。

## 24 CSS px 图标结论

- 13 枚图标在 24×24 实际尺寸下均可区分：形状优先，颜色只作辅助。
- 魔法飞弹（三枚斜向光矢）与护盾术（盾形）此前只有 1254² 的细节母版，24 档没有专门轮廓；本批按母版形状补两枚简化 SVG，删掉浅青光效填充，保留识别形状。
- 细节母版留在 48 容器使用，不做 24 档的光栅缩放：光栅细线在 24 px 下会糊成一片。

## 已知限制与范围外

- **真机未测**：没有实体手机、移动浏览器、软键盘、`dvh` 或触控采样；以上全部是桌面浏览器模拟。
- 本批只新增两枚矢量图标，不产出背景/立绘的光栅派生（避免第二套编码与额外工具链）；裁切由容器 `object-fit` 完成，母版保持原样。
- 页面不连接任何服务，按钮不提交状态；状态由五个独立区块并列展示，对应原型的五个状态页。
- 回退：本目录是新增文件集合，撤回即 revert 对应提交；不改产品代码、schema 或 CI。

## 授权

归档素材由项目所有者批准公开（2026-11-29，见 [章程决策记录](../../../PROJECT-CHARTER.md) 与 [#386](https://github.com/ctrlshiftaltdel/TalkDND/issues/386) / [#391](https://github.com/ctrlshiftaltdel/TalkDND/issues/391)），均为原创合成样张。新素材沿用同一决定；新的媒体承诺、依赖或权限变化由所有者另行确认。
