# 命名调研（2026-12-22）

目标：找一个**没有被使用**的产品名与 GitHub 仓库名，要求：

1. GitHub 上没有同名仓库（`search/repositories?q=<name> in:name` 为 0），也没有同名用户/组织；
2. npm、crates.io、PyPI、Homebrew 上均未占用；
3. 全网没有同名的软件/应用/品牌，避免商标与认知冲突；
4. 好读、好拼、能在命令行里直接敲：`glintova <file>`。

> 说明：名称可用性随时会变化，正式创建仓库前请再跑一次 `scripts/check-name.ps1`。
>
> 2026-12-24 复检（GitHub REST API 经代理查询 + curl）：`/users/glintova` 404、`/repos/glintova/glintova` 404、仓库搜索 `glintova in:name` 为 0；npm / crates.io / PyPI / Homebrew formula 与 cask 均 404 —— **GitHub 用户/组织与仓库名仍未被占用**。变化：`glintova.com` 已出现 Cloudflare NS 记录（域名已被注册/启用，与此前「无 NS」不同；不影响 GitHub 仓库名，但如果计划使用该域名需另行确认归属与商标风险）。最终公开仓库使用已登录账号 `SmoneX` 下的 `https://github.com/SmoneX/glintova`（未注册 `glintova` 组织）。

## 候选名称检查记录

检查方式：GitHub REST API（`/search/repositories`、`/users/<name>`、`/repos/<name>/<name>`）、
`registry.npmjs.org/<name>`、`crates.io/api/v1/crates/<name>`、`pypi.org/pypi/<name>/json`、
`formulae.brew.sh/api/{formula,cask}/<name>.json`、DNS NS 查询、通用网页搜索。

| 候选名 | GitHub 用户/组织 | GitHub 仓库搜索（命中数） | npm | crates.io | PyPI | Homebrew | 全网/商标 | 结论 |
|---|---|---|---|---|---|---|---|---|
| vidra | 200 存在 | 734 | 200 | 404 | 404 | — | 多个同名项目 | ❌ |
| lumora | 200 存在 | 3220（LumoraPlayer/Lumora 79★） | 200 | 200 | 200 | — | 多个同名产品 | ❌ |
| ocelli | 超时未确认 | 29（Netflix/ocelli） | 200 | 404 | 200 | — | — | ❌ |
| velora | 200 存在 | 6742 | 200 | 200 | 200 | — | — | ❌ |
| framiq | 200 存在 | 3 | 404 | 404 | 404 | — | 已有 Framiq | ❌ |
| glintra | 404 可用 | 7 | 404 | 404 | 404 | — | App Store 有同名 App；中国有「锦驳 GLINTRA」商标（25/35 类）；印度有同名药品 | ❌ |
| lumence | 200 存在 | 7 | 404 | 404 | 404 | — | 已有 lumenceapp | ❌ |
| vantle | 200 存在 | 12 | 404 | 404 | 404 | — | 已有 Vantle | ❌ |
| spaceglint | 200 存在 | — | 404 | 404 | 404 | 404 | — | ❌ |
| glintora | 404 可用 | 3 | 404 | 404 | 404 | 404 | Google Play 有同名 App「Glintora: Diamond Painting Art」，另有同名公司域名 | ❌ |
| vidmora | 404 可用 | 5 | 404 | 404 | 404 | 404 | 有同名产品「VidMora AI」 | ❌ |
| skivra | 404 可用 | 2 | 404 | 404 | 404 | 404 | — | ❌ 已有同名仓库 |
| vidglim | 404 可用 | 1（VidGlimpse，拼写不同） | 404 | 404 | 404 | 404 | 无 | 🥈 备选 |
| **glintova** | **404 可用**（`/users/glintova` 404） | **0** | **404** | **404** | **404** | **404**（formula 与 cask 均无） | 无同名产品；`glintova.com` 无 NS 记录；仅在无关网页（街道名、评论昵称）里偶然出现 | ✅ **采用** |

## 最终命名

| 项目 | 值 |
|---|---|
| 产品名 | **Glintova** |
| 命名含义 | *glint*（闪光、一眼瞥见）+ *-ova*，暗示“一眼即看、瞬间点亮”，与“选中文件按空格秒开”的产品定位一致 |
| GitHub 仓库 | `https://github.com/SmoneX/glintova`（在账号 `SmoneX` 下创建的公开仓库；未使用 `glintova` 组织） |
| 可执行文件名 | `glintova`（Windows `glintova.exe`） |
| 包名 | Rust crate：`glintova-core` / `glintova-app`；可执行 crate 名 `glintova` |
| 许可证 | GPL-3.0-or-later（libmpv 为 GPLv2+，GPLv3 与其兼容；如改用 mpv 的 LGPL 构建可再评估） |