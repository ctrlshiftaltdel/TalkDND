# TalkDND 官方版本化资产归档

本目录存放 TalkDND 授权数字资产的官方不可变版本归档（含永久保留的 `talkdnd-assets-*-v1.zip` 与当前在用的 `talkdnd-assets-*-v2.zip`），供客户端 `talkdnd asset install` 按 `LetsPlay/assets-lock.json` 中锁定的 URL、字节数与 SHA-256 校验下载，或通过 `--from-dir assets` 离线导入。

## 打包与隔离约定

- 主程序 GitHub Release（`.github/workflows/release.yml`）仅从 `git archive HEAD LetsPlay` 打包，**绝不**将本目录的 ZIP 归档或基线元数据打入玩家程序压缩包。
- 本目录不启用 Git LFS，并受 `talkdnd-dev check-leaks` 白名单守卫约束：仅允许 `assets/README.md`、CI 双代对账基线文件（`assets/assets-lock-v1.json`、`assets/assets-v1-writeoffs.json`）以及直接位于 `assets/` 下且匹配 `talkdnd-assets-<已登记ID>-v<正整数>.zip` 的正式归档文件；禁止存放子目录、源 PDF、散落图片或其他未授权文件。

## 不可变升级约定

- 已发布的归档文件名视为不可变资产，**禁止**就地覆写已有版本文件（例如覆写 `*-v1.zip` 或已发布的 `*-v2.zip`）。
- 资产内容更新时，必须使用新的版本后缀文件名（例如 `talkdnd-assets-core-v2.zip`），并同步更新 `LetsPlay/assets-lock.json` 中的 `catalog_version`、对应包 `version`、`url`、`bytes`、`unpacked_bytes`、`sha256` 与 `books[]` 清单摘要，以便旧版程序与回退路径保持可用。
