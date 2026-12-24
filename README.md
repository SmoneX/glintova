# Glintova

[![CI](https://github.com/SmoneX/glintova/actions/workflows/ci.yml/badge.svg)](https://github.com/SmoneX/glintova/actions/workflows/ci.yml)

<p align="center"><img src="assets/logo.png" alt="Glintova" width="128"></p>

**一眼即开、离线全能的视频 / 音频 / 图片播放器** —— 为 Windows 与 Linux（Ubuntu）打造，以 GPL-3.0-or-later 开源。

Glintova 把播放器做成“打开即看”的轻量工具：选择视频、音频或图片即可播放，**空格键播放 / 暂停**，
关窗即释放文件占用 —— 播放中也可以直接删除文件。

> 名称「Glintova」由 *glint*（闪光、一瞥）+ *-ova* 组成；命名调研记录见 [`docs/naming.md`](docs/naming.md)。

## 界面预览

> 以下截图来自 Windows 版（主窗 1280×720），演示媒体为合成的测试视频 / 音频 / 图片；Linux 版界面一致（标题栏由桌面环境绘制）。

| 欢迎页（空状态） | 主界面（播放列表 + 控制栏） |
|---|---|
| ![欢迎页](docs/screenshots/welcome.png) | ![主界面](docs/screenshots/player.png) |
| **竖向音量条**（悬停扬声器按钮，向上增大） | **设置面板**（音量 / 音轨 / 播放历史 / 语言…） |
| ![竖向音量条](docs/screenshots/volume.png) | ![设置面板](docs/screenshots/settings.png) |
| **纯音频可视化场景** | 支持中文 / English 界面切换（跟随系统默认） |
| ![音频可视化](docs/screenshots/audio-visualizer.png) | |

## 特性

- **格式覆盖广**：内核为 libmpv（FFmpeg 解码 + libplacebo `gpu-next` 渲染），支持 MKV / MP4 / MOV / WebM / AVI / TS / FLV / MP3 / FLAC / AAC / Opus 等常见视频、音频、图片与字幕格式。
- **10-bit / 4:2:2 优化**：Windows 使用 D3D11 设备 + 10-bit `R10G10B10A2_UNORM` 交换链与 D3D11VA/DXVA2 硬解（不可硬解时显式回退软解，不降采样）；Linux 使用 OpenGL 渲染，由 mpv 探测 VAAPI/NVDEC 并回退软解。
- **空格快速预览（Windows，默认开启）**：安装后默认启动常驻代理（隐藏热窗口 + 托盘图标 + 资源管理器空格钩子）并写入开机自启；资源管理器中选中媒体文件按 **空格** 即可弹出无边框预览（再次按空格 / Esc 关闭，预览窗可拖动，点击其他文件自动跟随切换）。可在设置面板「空格快速预览」关闭（停止代理并移除自启，之后启动不再自动拉起），托盘右键「退出并禁用空格预览」也会关闭并记住选择；`--agent` / `--quit-agent` 可手动启动 / 停止代理。代理与同机其它 Glintova 窗口通过**仅当前用户可访问的命名管道**通信，不监听任何网络端口。
- **快速预览窗口（`--peek`）**：无边框 Quick Look 式预览；空格 / Esc 关闭并释放文件，Enter 转为正式窗口，← / → 切换同目录媒体。
- **多开窗口（Windows）**：设置面板「多开窗口」开启后，每次打开媒体（双击文件 / 命令行启动）都会新开一个独立的播放器窗口，可同时播放多个媒体；关闭后恢复单实例转发（常驻代理秒开）。
- **关窗即释放 / 播放中可删除**：应用自己持有共享删除句柄并通过私有 `glintova://` 流喂给 libmpv，播放中可直接删除 / 移动文件。
- **播放列表与最近播放**：打开文件自动扫描同目录媒体；支持添加、排序、清空、循环模式（列表 / 单曲 / 不循环）、倍速、全屏自动隐藏侧栏；可选的本地「最近播放」（最多 50 条，关闭即清空并删除历史文件）。
- **外挂字幕与音轨**：自动加载同名字幕（`.srt .ass .ssa .vtt .sub .idx .sup`）、`V` 循环字幕轨、`A` 循环音轨；设置面板可查看并切换多音轨（含音轨名与声道）。
- **图片、GIF、PSD 与 RAW 预览**：支持常见图片格式、动态 GIF 循环、PSD 合成图（必要时回退纯 Rust 解码）、相机 RAW 内嵌 JPEG 预览（26 种扩展名，自动按 EXIF 方向转正）。
- **纯音频可视化**：无视频轨时显示渐变封面卡片 + 动态均衡器场景。
- **无损截图**：相机按钮把当前帧按视频原始分辨率保存为 PNG（保留高位深），保存目录可在设置中修改。
- **界面与交互**：暗色侧栏 + 底部自动隐藏控制栏，全矢量自绘；扬声器悬停弹出竖向音量滑条（位于控制栏上方，不与进度条重叠）；设置面板的「快进 / 快退」「音量」行支持鼠标点击 / 拖动滑块双向调节，也可用键盘 ← / →；全屏切换；Windows 标题栏图标 / 文字可点出「打开文件… / 打开文件夹…」菜单；支持中文 / English（默认跟随系统）；Windows 可一键注册为默认播放器（打开系统默认应用设置确认）。
- **纯离线**：无联网、无更新器、无遥测；配置与历史仅以纯文本保存在本地用户目录。

## 使用方法

```text
glintova [选项] [文件 | 文件夹]
```

不带参数启动显示欢迎页：点击「打开」按钮、左上角 / 欢迎页 LOGO、`Ctrl+O` 或拖入文件即可打开。

| 选项 | 说明 |
|---|---|
| `-h, --help` / `-V, --version` | 显示帮助 / 版本 |
| `--gl` / `--8bit` | Windows：强制 OpenGL 后端 / 使用 8-bit 交换链（默认 D3D11 10-bit） |
| `--hwdec <mode>` / `--no-hwdec` | mpv 硬解模式（`auto-safe` 默认、`auto`、`no`） |
| `--peek` | 以无边框预览窗打开文件 |
| `--agent` / `--quit-agent` | Windows：启动 / 停止常驻空格预览代理（安装与启动时自动管理） |
| `--volume <0-200>` / `--mute` / `--start <秒>` | 初始音量 / 静音 / 起始播放位置 |
| `--log <文件>` | 把引擎日志追加写入文件（排查硬解 / 格式问题） |

### 按键

| 按键 | 作用 |
|---|---|
| **空格** / P | 播放 / 暂停（末帧暂停时从头重播） |
| Esc | 关闭设置 / 菜单 / 退出全屏 |
| PageUp / PageDown | 上一首 / 下一首 |
| S | 打开 / 关闭设置面板 |
| L / R | 显示 / 隐藏侧栏；在「播放列表」与「最近播放」间切换 |
| Tab / H | 切换控制栏：自动隐藏 → 常显 → 隐藏 |
| F / F11 | 全屏（自动隐藏侧栏，退出恢复） |
| ← / → · ↑ / ↓ | 快退 / 快进（1–30 秒可调） · 音量 ±5 |
| A / V / M | 切换音轨 · 切换字幕轨 · 静音 |
| Home | 回到开头 |
| Ctrl+O | 打开并追加媒体文件 |
| 拖放 | 拖入媒体追加播放；拖入字幕加载到当前媒体 |
| Alt+F4 / 标题栏 × | 关闭窗口并立即释放文件 |

预览窗口（`--peek` 或资源管理器空格预览）：**空格 / Esc** 关闭预览，**Enter** 转为正式窗口，**← / →** 切换同目录媒体。设置面板内用 ↑ / ↓ 选择、← / → 或 Enter 调整、Esc / S 关闭。

### 鼠标

| 操作 | 作用 |
|---|---|
| 单击 / 拖动进度条 | 跳转（悬停显示时间气泡） |
| 单击画面 | 播放 / 暂停 |
| 悬停扬声器 | 竖向音量滑条（0–200%，向上增大，可点击 / 拖动） |
| 控制栏按钮 | 设置 / 播放列表 / 最近播放 / 截图 / 上一首 / 播放暂停 / 下一首 / 循环 / 音量 / 倍速 / 全屏 |
| 侧栏 `＋` `↻` `↕` `🗑` | 添加文件 / 重新探测时长 / 名称升·降序 / 清空（保留当前项） |
| 侧栏单击 · 视频区滚轮 | 切换播放该文件 · 上一个 / 下一个 |

## 构建

依赖 Rust stable（Windows 需 MSVC 生成工具）；运行时需要 libmpv 2.x（客户端 API ≥ 2.2）。

### Windows（x64）

```powershell
# 1. 下载 libmpv-dev（来自 zhongfly/mpv-winbuild，自动校验 SHA256），解包到 third_party\mpv
powershell -ExecutionPolicy Bypass -File scripts\fetch-mpv.ps1

# 2. 编译
cargo build --release

# 3. 复制 exe + libmpv-2.dll 到 dist\glintova-win-x64（可选 -Zip 生成 zip）
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1 -Zip

# 4. 生成安装包（需 Inno Setup 6；输出 dist\Glintova-Setup-<版本>-x64.exe）
powershell -ExecutionPolicy Bypass -File scripts\package-installer.ps1
```

开发时也可把 `third_party\mpv\libmpv-2.dll` 复制到 `target\release\` 后直接运行。安装包未签名，其他电脑首次运行可能出现 SmartScreen 提示（「更多信息 → 仍要运行」）。

### Linux（Ubuntu 24.04+，x64）

```bash
sudo apt install libmpv2 fonts-noto-cjk          # 运行时引擎 + 中文字体
sudo apt install xdg-desktop-portal xdg-desktop-portal-gtk zenity   # 文件对话框（桌面通常已自带）

cargo build --release
./target/release/glintova --log run.log ~/Videos/clip.mp4

# 打包（dist/glintova-linux-x64/ 与 dist/glintova-linux-x64.tar.gz，不捆绑 libmpv）
bash scripts/package-linux.sh
```

## 目录结构

```text
crates/
  glintova-core/   引擎库：libmpv 动态加载与 FFI、共享删除文件流、播放器生命周期与事件泵、时长探测、外挂字幕查找
  glintova-app/    可执行程序：CLI、窗口与输入、D3D11 / OpenGL 渲染、矢量 HUD 界面、播放列表/截图/RAW 预览、本地偏好、Windows 常驻代理与文件关联
docs/
  screenshots/     README 界面截图
  analysis.md      技术方案、设计权衡与开发记录
  naming.md        命名调研记录
assets/            LOGO 与多尺寸图标（由 scripts/make-icon.ps1 矢量生成）
scripts/           构建/打包/下载 libmpv/图标与测试素材生成脚本
```

## 已知限制

- **平台差异**：资源管理器空格预览（常驻代理）、标题栏打开菜单、设为默认播放器仅 Windows；Linux 支持 `--peek` 预览窗口与其余播放功能。
- **Linux 桌面**：在 Ubuntu 24.04.5（GNOME 46 Xorg，libmpv 0.37）与 26.04.1（GNOME 50 Wayland）验证；24.04 的 libmpv 0.37 在空状态不创建空闲视频输出，欢迎页保持黑底；小屏幕下窗口会被窗口管理器压到工作区宽度。
- **图片 / RAW**：PSD 仅显示合成图（不支持图层编辑与 PSB）；相机 RAW 只提取内嵌 JPEG 预览，不做真 RAW 解码；AVIF/HEIC/JXL 支持取决于自带 FFmpeg 构建。
- **视频输出**：libmpv render API 目前只面向 SDR 输出，暂无 HDR 直通；截图不包含字幕与界面。
- **音频可视化**：为动画效果而非真实频谱；暂停冻结。
- **空状态 / 历史**：欢迎页在 libmpv 0.37 下不可见；播放历史仅在设置中开启后写入 `history.txt`，为明文绝对路径。
- **安装包**：未做代码签名；卸载会清理文件、自启项与默认播放器注册表项。

更多技术细节、设计取舍与验证记录见 [`docs/analysis.md`](docs/analysis.md)。

## 许可

Glintova 以 **[GPL-3.0-or-later](LICENSE)** 发布。分发修改版时须以同一许可提供完整对应源码；参与贡献即表示同意以 GPL-3.0-or-later 授权你的贡献（详见 [`CONTRIBUTING.md`](CONTRIBUTING.md)）。

第三方组件与许可要点见 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)：libmpv / mpv / FFmpeg 为 GPL/LGPL 兼容许可（Windows 包内 `libmpv-2.dll` 来自 zhongfly/mpv-winbuild，Linux 使用系统 `libmpv2`）；Rust 依赖均为宽松许可（精确版本见 `Cargo.lock`）；字体与构建工具不随应用分发。安全问题请按 [`SECURITY.md`](SECURITY.md) 私下报告。
