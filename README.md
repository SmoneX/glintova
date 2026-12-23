# Glintova

[![CI](https://github.com/SmoneX/glintova/actions/workflows/ci.yml/badge.svg)](https://github.com/SmoneX/glintova/actions/workflows/ci.yml)

<p align="center"><img src="assets/logo.png" alt="Glintova" width="128"></p>

**一眼即开、离线全能的视频 / 音频 / 图片播放器** —— 为 Windows 与 Linux（Ubuntu）打造，以 GPL-3.0-or-later 开源。

Glintova 把播放器做成“打开即看”的轻量工具：选择视频、音频或图片即可播放，**空格键播放 / 暂停**，
关窗即释放文件占用 —— 播放中也可以直接删除文件。

> 名称「Glintova」由 *glint*（闪光、一瞥）+ *-ova* 组成；命名调研与仓库名可用性记录见 [`docs/naming.md`](docs/naming.md)。

## 目录

- [界面预览](#界面预览) · [特性](#特性) · [使用方法](#使用方法) · [构建](#构建) · [目录结构](#目录结构) · [验证状态](#验证状态) · [已知限制与路线图](#已知限制与路线图) · [许可](#许可)
- [第三方组件与许可](THIRD_PARTY_NOTICES.md) · [参与贡献](CONTRIBUTING.md) · [安全策略](SECURITY.md) · [技术分析与开发记录](docs/analysis.md)

## 界面预览

> 以下截图来自 Windows 版 v0.5.8（主窗 1280×720），演示媒体为合成的测试视频 / 音频 / 图片；Linux 版界面一致（标题栏由桌面环境绘制）。

| 欢迎页（空状态） | 主界面（播放列表 + 控制栏） |
|---|---|
| ![欢迎页](docs/screenshots/welcome.png) | ![主界面](docs/screenshots/player.png) |
| **竖向音量条**（悬停扬声器按钮，向上增大） | **设置面板**（音量 / 音轨 / 播放历史 / 语言…） |
| ![竖向音量条](docs/screenshots/volume.png) | ![设置面板](docs/screenshots/settings.png) |
| **纯音频可视化场景** | 支持中文 / English 界面切换（跟随系统默认） |
| ![音频可视化](docs/screenshots/audio-visualizer.png) | |

## 特性

- **格式覆盖广**：内核为 libmpv（FFmpeg 解码 + libplacebo `gpu-next` 渲染），
  MKV / MP4 / MOV / WebM / AVI / TS / FLV / MP3 / FLAC / AAC / Opus / 图片 / 字幕等由 FFmpeg 全量支持。
- **重点优化 10-bit 4:2:2**：全链路高位深渲染，不降采样；硬解自动选择（Windows 下为 `d3d11va,dxva2`；Linux 下把 `auto-safe` 交给 mpv 自行探测 VAAPI/NVDEC 并回退软解），无硬解时多线程软解 + GPU 渲染兜底。
  - Windows 不把裸 `auto-safe`/`auto` 交给 mpv：遇到 GPU 不支持的规格（如消费级 AMD/NVIDIA 的 4:2:2 10-bit）时 mpv 会去探测 CUDA，在无 NVIDIA 驱动的机器上该探测会卡死内核；显式命名 D3D11 解码器后回退干净（D3D11VA/DXVA2 → 纯软解）。
  - Windows：自建 D3D11 设备 + DXGI flip-model 交换链，交给 mpv D3D11 render API（D3D11VA 零拷贝）。
  - Linux：glutin OpenGL render API（X11 GLX/EGL 或 Wayland EGL），8-bit RGBA8 输出。
  - 本机实测（RX Vega，无 4:2:2 硬解）：ProRes 422 / HEVC Main422-10 / H.264 High 4:2:2 10-bit 的 1080p 片源均自动回退为软解 + GPU 渲染（`VO: [libmpv] 1920x1080 yuv422p10`），按 25 fps 实时播完不卡顿。
- **10-bit 输出（SDR）**：Windows 下 D3D11 交换链默认使用 10-bit `R10G10B10A2_UNORM`（设备不支持时自动回退 8-bit `B8G8R8A8_UNORM`，`--8bit` 可强制 8-bit）；mpv 看到 10-bit FBO 后由 `gpu-next` 直接 dither 到 10 bit，暗部渐变更平滑。注意 libmpv render API 目前只面向 SDR 输出（mpv 对客户端 FBO 固定使用 `pl_color_space_monitor`），真正的 HDR 直通需等 mpv 侧支持。
- **跨平台**：Windows 用 D3D11（10-bit 交换链）；Linux（Ubuntu）用 OpenGL render API（X11 GLX/EGL 或 Wayland EGL，由 winit 按会话自动选择）；核心引擎、私有 `glintova://` 流协议、播放列表与自绘界面两端共用同一份代码。
- **秒开**：纯 Rust + winit，无 Electron/WebView；本机（Windows 11，热缓存）实测进程启动到 `media loaded` 约 **0.33 s**，到首帧出画约 0.4 s（硬件解码）或 0.6–0.7 s（4:2:2 需先探测硬解再回退软解）。其中约 0.56 s 花在窗口 + D3D11 设备/交换链 + `mpv_render_context_create`（gpu-next/libplacebo）初始化上 —— v0.5.0 的常驻热引擎把这部分一次性摊掉：热态下从打开请求到 `media loaded` 实测 **4–110 ms**。
- **关窗即释放 / 播放中可删除**：不经 FFmpeg 的 `file:` 协议，而是自持句柄（Windows 以 `FILE_SHARE_READ | WRITE | DELETE` 打开），
  通过 `mpv_stream_cb_add_ro` 注册私有协议 `glintova://` 喂给 libmpv；实测播放中 `Remove-Item` 直接成功。
- **快速预览窗口（`--peek`，Quick Look 式）**：无边框预览窗（只显示画面，无标题栏/边框），**空格 / Esc 关闭**（同时停止播放、清空流注册表并释放文件句柄，文件可立即删除），**Enter 转为正式播放器窗口**，**← / → 同目录上一个 / 下一个**。常驻代理热引擎下关闭预览后窗口与渲染上下文保持热态，下次预览即时复用。
- **空格快速预览（Windows，强制常驻）**：核心功能，无需开关。安装程序安装完成时立即以 `--agent` 启动常驻代理（隐藏热窗口 + 托盘图标 + `WH_KEYBOARD_LL` 空格钩子 + Shell COM 读取资源管理器选中项 + 本地回环 TCP `127.0.0.1:47823` 单实例转发）；每次启动 Glintova 都会把 HKCU `Run\GlintovaQuickPreview` 重写为 `"<当前 exe>" --agent`（随升级 / 移动安装目录自愈），普通启动若发现代理不在线（如被托盘退出或异常结束）会立即重新拉起代理，因此资源管理器空格预览始终可用；旧版 `settings.conf` 中的 `space_preview=0` 被忽略，设置面板该行显示「已开启（常驻）」且不再提供关闭（点击该行可重新确保代理与自启项）。资源管理器中选中媒体文件按 **空格** 即弹出无边框预览（无选中项 / 非媒体文件不拦截，行为与原来一致；在资源管理器之外按空格不受影响）；再次按空格或 Esc 关闭预览并回到隐藏常驻，只释放文件不退出进程。常驻代理运行期间，普通启动 `glintova.exe <文件>`（或 `glintova.exe`）会通过回环 IPC 转发给热引擎并立即退出，实现单实例与秒开；卸载程序先调用 `glintova.exe --quit-agent` 停止代理再删除文件并清理自启项。
- **最近播放（默认关闭）**：设置面板「播放历史」开启后记录打开过的媒体（绝对路径，最多 50 条，最新在前，去重前移）；`R` 或控制栏左侧时钟按钮在「播放列表」与「最近播放」侧栏间切换，点击记录直接打开，`🗑` 清空历史；**关闭开关会立即清空并删除本地历史文件**。未开启时不写任何历史文件，历史侧栏显示「未开启播放历史」提示。**时钟按钮再点一次（关闭最近播放视图）会连侧栏一起隐藏，只留视频主界面**（再点时钟重新打开最近播放；`R` 仍保持播放列表 / 最近播放互切；`L` 或列表按钮仍控制侧栏显隐）。
- **截图（无损原画，v0.5.4 / v0.5.5）**：控制栏时钟图标右侧的相机按钮，把当前视频帧按**视频原始分辨率无损保存为 PNG**（mpv `screenshot-to-file <文件> video`：纯视频帧，不含字幕与界面；`screenshot-format=png`，`screenshot-high-bit-depth=yes` 让 10-bit 片源保留 16-bit PNG），命名为 `原文件名_screenshot_N.png`（自动递增防覆盖），完成后 toast 提示文件名，音频 / 无画面时提示无法截图。**保存位置（v0.5.5）**：默认 `图片\Glintova`（Windows `%USERPROFILE%\Pictures\Glintova`，Linux `$XDG_PICTURES_DIR` 或 `~/Pictures/Glintova`），可在设置面板「截图保存位置」用文件夹选择框更改并写入 `settings.conf` 的 `screenshot_dir=`（自动创建目录）。截图仅在点击时调用一次 mpv 命令，平时播放路径零额外工作、不影响速度。
- **图片预览（v0.5.5）**：支持 JPG / JPEG / PNG / APNG / WebP / BMP / TIFF / TGA / ICO / QOI / AVIF / HEIC / HEIF / JXL / PCX / PPM / PGM / PBM / PNM / SGI / DDS，以及 **PSD（合成图）** 与 **动态 GIF**。图片与视频、音频一起参与目录扫描、播放列表、拖放与空格快速预览；侧栏用图片图标并标注「图片」；mpv 选项 `image-display-duration=inf` 让静态图常驻屏幕（不自动翻页、不产生解码开销）。**PSD** 优先交给 mpv/FFmpeg 原生解码（实测 Windows mpv 0.41 与 Ubuntu 24.04 libmpv 0.37 均可直接显示 480×300 PSD）；若引擎拒绝该文件，自动回退到纯 Rust `psd` crate 解码合并图层并以 PNG 编码到系统临时目录再交给 mpv（仅合成图，多图层/PSB 不支持；临时文件在切换文件与退出时清理）。**动态 GIF** 由 mpv 按视频帧播放，播完一轮自动从头重播（列表循环 / 单曲循环模式），不会一秒就跳到下一个文件；不循环模式下按普通条目处理。
- **相机 RAW 内嵌预览（A 方案，v0.5.7）**：支持主流相机 RAW 扩展名（`cr2 cr3 crw nef nrw nefx arw sr2 srf raf orf rw2 raw pef srw dng rwl 3fr fff iiq x3f erf kdc mef mos mrw`）——**不开发 RAW**，只提取文件内嵌的相机 JPEG 预览供挑片（构图/表情/清晰度预览，秒开、无额外依赖、对视频播放零影响）。`crates/glintova-app/src/raw.rs` 纯标准库实现：TIFF/变体（CR2/NEF/ARW/ORF/RW2/PEF/DNG/SRW 等）遍历 IFD0/IFD 链与 SubIFD 选最大基线 JPEG（Compression=6 且非 CFA/LinearRaw）；Fuji RAF 读头部偏移；Canon CR3 解析 ISO-BMFF `PRVW`/`THMB` 盒；其余（CRW/MRW/X3F 等）有限范围扫描最大合法 JPEG。选中 RAW 时由 `glintova-raw` 线程提取（不经 mpv，避免 FFmpeg 误把未压缩 TIFF 原始数据当图片解出马赛克），写入临时 `.jpg` 后按普通图片加载，读取内嵌 JPEG 的 EXIF Orientation（缺省回退 RAW IFD0）并通过 mpv `video-rotate` 自动转正竖拍，切换其他文件时旋转复位；无可用预览（长边 < 640px 或损坏）时 toast 并跳到下一项。许可：仅 GPL-3.0-or-later 自有代码，不引入 LibRaw/rawler/dcraw，无新增第三方许可义务。
- **音轨选择（v0.5.7）**：设置面板新增「音轨」行（显示 `当前/总数 · 音轨名 · 声道`，如 `1/2 · 中文配音 · mono`；无音频显示「无音频」），点击行或按 `Enter`/`→` 切到下一条、`←` 上一条，`A` 键循环切换；通过 mpv `cycle audio up/down` 切换并用 `track-list` 属性（`MPV_FORMAT_NODE` 解析，含 title/lang/demux-channels，常见语言代码本地化）读取轨道列表，切完 toast「音轨 2/2：日语原声」；单音轨提示「当前文件只有一条音轨」。
- **界面语言（v0.5.7）**：简体中文 / English 即时切换，**默认跟随系统**（Windows `GetUserDefaultUILanguage` 主语言为中文（0x04）→中文，其余→English；Linux 依次看 `LC_ALL` / `LC_MESSAGES` / `LANG`，以 `zh` 开头→中文，否则 English）。设置面板末行「语言 / Language」循环 跟随系统 / 中文 / English，选择写入 `settings.conf` 的 `language=zh|en`（跟随系统不写该键）；切换立即重绘全部界面（控制栏气泡、侧栏、空状态、设置面板、toast、文件对话框标题/过滤器、标题栏与托盘菜单、`--help` 文本、默认播放器注册描述，托盘提示通过 `NIM_MODIFY` 即时更新）；引擎日志保持英文。语言表集中在 `i18n.rs`（`Lang`、`tr(lang, zh, en)`、`pref_label`、`lang_name`），音轨元数据 `title/lang/channels` 由内核原样提供、界面按当前语言拼装显示名。
- **空格预览增强 + 空格钩子修复（v0.5.7）**：① **预览窗可拖动**：在预览窗画面空白处按住并移动 >6 px 即拖动无边框窗口（移动调用 winit `drag_window()`），位移不足仍按单击播放/暂停；② **Quick Look 式跟随切换**：预览打开时回到资源管理器点击另一个媒体文件，预览窗原地切换并自动播放（不抢回焦点，资源管理器保持可点选；预览窗以 `SWP_NOACTIVATE` 临时置顶再恢复普通层级，建议先把预览窗拖到一旁；非媒体选中保持当前预览）；③ **空格失效修复**：Shell COM 选中项查询从钩子线程移到独立 COM STA 监视线程（每 ~130 ms 仅当资源管理器在前台时刷新缓存，钩子回调只读原子变量，不再阻塞 `WH_KEYBOARD_LL` 触发系统超时摘钩）；选中项变化日志 `agent: selection:`；用 `KBDLLHOOKSTRUCT.time` 1.5 s 超时替换可能卡死的 `SPACE_DOWN` 锁存；焦点在编辑框（地址栏/重命名）或选中非媒体时不吞空格、交还系统；`explorer_selection` 支持 `GetAncestor(GA_ROOT)` 匹配（Win11 标签页）；关闭预览后把前台显式交还上次的 Explorer 窗口（`SetForegroundWindow`），立即再按空格可重新打开；托盘/钩子行为不变。
- **界面与窗口（v0.5.7）**：**全屏**（F/F11/按钮）自动隐藏右侧播放列表并保存状态，退出全屏恢复；全屏中仍可按 `L` 手动显示/隐藏。**取消自动适配窗口**：加载任何视频/图片/RAW 不再改变窗口大小，主窗口固定默认 1280×720（手动拖动边框可调），空格预览窗固定 800×450（Enter 转为正式窗口时恢复 1280×720 并居中）。**初始欢迎页**只保留大 LOGO +「Glintova 万能播放」+ 居中的蓝色「打开」按钮（悬停高亮，点击弹出「打开文件… / 打开文件夹…」菜单）；**删除窗口内左上角 LOGO 按钮及其菜单**，改为点击 Windows 标题栏的应用图标或标题文字（含 Glintova）弹出原生菜单「打开文件…」「打开文件夹…」（窗口子类拦截 `WM_NCLBUTTONDOWN`，其余标题栏仍可拖动/双击最大化；Linux 标题栏由窗口管理器绘制无法拦截，继续用「打开」按钮、`Ctrl+O` 或拖放）。
- **纯音频可视化（v0.5.5）**：仅音频文件（无视频轨）播放时，不再是一张黑底，而是全窗口矢量动画场景：深蓝→墨绿渐变背景、玻璃质感「封面」卡片（品牌矢量标志 + 呼吸光晕）、文件名与格式标签（如 `WAV · 音频`）、以及 44 根对称包络的蓝→青渐变均衡器柱（`time_pos` 驱动，中心高两侧低；暂停即冻结，HUD 自动隐藏后动画仍保留）。先探测当前 libmpv 是否提供原生 `audio-visualizer`（频谱）属性，有则交给 mpv；实测 Windows mpv 0.41 与 Ubuntu 24.04 libmpv 0.37 均无此属性，自动回退到自绘动画。动画帧率节流到约 18 fps（每次 `osd-overlay` 命令完成会唤醒事件泵，若不节流会形成 ~250 Hz 反馈洪泛导致画面滞后数秒）；实测单核占用约 17%（1280×720，llvmpipe 与 D3D11 均同量级），暂停/切换视频后无额外开销，视频播放路径完全不经过该场景。
- **左上角 LOGO 导入菜单 + 欢迎空窗（v0.5.5）**：非空画面且 HUD 可见时，左上角显示 2 倍 LOGO 按钮（悬停高亮），点击弹出毛玻璃菜单「导入文件…」「导入文件夹…」；空状态欢迎画面中央的大 LOGO 同样可点击（菜单显示在欢迎文字下方）。导入的文件/文件夹**追加**到当前播放列表、自动切到播放列表视图并展开侧栏，空闲时立即开始播放第一项，文件夹为空时 toast 提示；`Esc` 或点击菜单外任意处关闭菜单。**不带文件启动不再弹出文件选择框**：直接显示空状态欢迎窗口（LOGO + 提示），等待点击 LOGO、`Ctrl+O` 或拖入文件；常驻代理收到 `SHOW` 时也保持空窗口，不再自动弹框。
- **设为默认播放器（Windows，v0.5.5）**：设置面板新增「设为默认播放器」行，点击后向 `HKCU\Software\Classes` 注册 `Glintova.Media` ProgID（图标 + `shell\open\command`）、全部支持扩展名的 `OpenWithProgids`、`Applications\glintova.exe`（`SupportedTypes`）、`Software\Glintova\Capabilities\FileAssociations` 与 `RegisteredApplications\Glintova`，然后打开系统 `ms-settings:defaultapps` 页面并 toast 提示「已注册，请在系统「默认应用」中选择 Glintova」。Windows 8+ 禁止程序静默修改 UserChoice（哈希保护），所以由用户在系统设置中确认；卸载程序会清理上述 HKCU 键值与 `OpenWithProgids` 项。Linux 无此概念，不显示该行。
- **常驻代理空闲内存释放（v0.5.5）**：空格快速预览代理（`--agent`）在启动就绪后、以及每次关闭预览 / 关闭窗口回到隐藏待命约 0.6 秒后调用 `SetProcessWorkingSetSize(当前进程, -1, -1)` 把工作集交还系统（引擎线程、句柄、渲染上下文保持热态）。实测代理空闲工作集从播放预览时的约 78 MB 降到 **4 MB 左右**（日志 `working set trimmed (ok)`），下次空格预览仍可立即复用，消除“常驻后台占 200 MB 内存”的观感。
- **完全离线**：不联网、无更新器、无遥测；mpv 禁用脚本/控制台/ytdl/缓存配置。默认不读写任何配置文件——只有「播放历史」开关、「截图保存位置」（v0.5.5）以及开启期间的历史列表以纯文本保存在用户配置目录（Windows `%APPDATA%\Glintova`，Linux `$XDG_CONFIG_HOME/glintova` 或 `~/.config/glintova` 下的 `settings.conf` / `history.txt`）；空格快速预览为强制常驻，不写配置。
- **Windows 原生窗口**：原生标题栏与边框，标题显示当前文件名（`xxx.mov - Glintova`），系统自带的最小化 / 最大化 / 关闭、拖动、双击标题栏、边框缩放全部有效；
  仅把标题栏切成 Windows 11 深色（`DWMWA_USE_IMMERSIVE_DARK_MODE`）。全屏走系统全屏（F / F11 / 控制栏按钮）。
- **界面（iQIYI 万能播放器风格，暗色主题，全矢量自绘）**：
  - **右侧播放列表侧栏**：标题“播放列表 + 共 N 项”、`＋`（添加文件）、`↻`（重新探测时长）、`↕`（按名称升/降序）、`🗑`（清空，保留当前项）；
    每行 = 类型图标（视频胶片 / 音频音符 / 图片画框，v0.5.5）+ 文件名 + 右侧时长（图片显示「图片」，动态 GIF 显示时长）；当前播放行深灰底 + 品牌绿文字与绿色均衡器图标；滚轮滚动。`L` 或控制栏按钮可收起/展开。`R` 或控制栏时钟按钮切换到「最近播放」视图（标题、计数「共 N 条记录」、空状态提示随之切换；`＋/↻/↕` 会自动切回播放列表，`🗑` 清空历史）；点击控制栏时钟按钮在最近播放视图下再点一次会收起整个侧栏，仅保留主界面。
  - **左上角 LOGO 按钮与导入菜单（v0.5.5）**：非空画面且 HUD 显示时，左上角绘制 2 倍品牌矢量标志按钮（约 46 px，悬停有圆角高亮），点击展开毛玻璃两行菜单「导入文件…」「导入文件夹…」（`icon_file` 文档图标 / `icon_folder` 文件夹图标）；导入即追加到播放列表并切到播放列表视图 + 展开侧栏，空闲时开始播放第一项。空状态欢迎页中央的大 LOGO 同样可点击，菜单出现在欢迎文字下方。
  - **底部控制栏**（半透明黑渐变，自动隐藏）：进度条 + 左右时间（`00:00` / `总时长`），进度条悬停时轨道加粗并弹出气泡（`当前时间  播放(Space)/暂停(Space)`），单击/拖动跳转；
    左侧 设置 / 播放列表 / 最近播放(时钟) / 截图(相机) 四个按钮；中间 `⏮ 上一首 / ▶⏸ 播放暂停 / ⏭ 下一首 / ↻ 循环模式`；右侧 `音量(悬停竖向滑条，向上增大) / 倍速 / 全屏`。
  - **打开文件即建播放列表**：扫描所选文件所在目录内的媒体与图片（≤3000 个，按名称排序），后台线程用内置探测（MP4/MOV/M4A/3GP、MKV/WebM（含未知长度 Segment）、WAV、FLAC、MP3、Ogg Vorbis/Opus、AVI、FLV、ASF/WMV，不启动解码器）填时长（图片跳过探测，GIF 时长由 mpv 自行上报）；
    播完自动下一首（列表循环 → 单曲循环 → 不循环 三态，默认列表循环）；播到末尾保留末帧；加载失败 toast 提示并跳过（PSD 会先尝试回退解码器一次）。空状态或播放小尺寸视频时窗口适配仍保证宽度 ≥ 720 px，使右侧播放列表可见。
  - **外挂字幕**：打开媒体时自动查找同目录同名字幕（`movie.srt`、`movie.zh.ass`、`movie.forced.vtt` 等，精确同名优先，其余按名称排序依次加入），第一条自动选中；`V` 在所有字幕轨道间循环（关 → 各条字幕 → 关，含内嵌字幕）；也可以把字幕文件拖进窗口，或在设置面板选择「加载字幕」手动选择文件（因媒体走私有协议 `glintova://`，mpv 自带的路径自动加载字幕不生效，这里由应用自己发现并 `sub-add`）。
  - **设置面板**（`S` 或点击设置按钮）：毛玻璃圆角深色浮层（蓝色选中条、开关、迷你滑块）——硬件解码、进度条、快进/快退（1–30 秒）、音量、静音、全屏、窗口置顶、加载字幕、**音轨**、播放历史、空格快速预览（仅 Windows）、**截图保存位置**（显示左截断后的完整路径，点击弹出文件夹选择框）、**设为默认播放器**（仅 Windows，点击注册并打开系统默认应用设置）、**语言 / Language**（跟随系统 / 中文 / English）；窗口较矮时面板行高自动压缩、面板贴顶以完整容纳全部 14 行（Linux 12 行）；toast 绘制在设置面板之上，操作结果不会被面板遮住。**文字与图标比例（v0.5.1）**：界面文字整体放大并加粗（侧栏标题 19、行名 15、时长 13、时间读数 14、设置标签 16 / 取值 15、toast 15、提示气泡 13，均为粗体），矢量图标同步缩小约 14% 并加粗笔画（控制栏图标约 17–19 px、侧栏表头约 14–15 px、列表类型图标约 11–13 px），图标与相邻文字视觉重量一致。
- **进度条三档**：自动隐藏 / 常显 / 隐藏（Tab 或 H）。自动隐藏下：鼠标移动、暂停、拖动、设置面板打开、或指针停在控制栏/侧栏上时显示；播放中静止约 2.5 秒淡出。
- **快速跳转可调**：← / → 每次跳转「快进 / 快退」秒数（1–30 秒，默认 5 秒）；除「播放历史」持久化开关与「截图保存位置」外，其余设置只在本会话有效，不写配置。
- **UI 线程绝不做阻塞调用**：mpv 属性（时间/时长/暂停/音量/静音/eof）由事件泵线程每 ~50 ms 采样经 `UserEvent::State` 投递；
  命令走 `mpv_command_async` / `mpv_command_node_async`。在 `MPV_RENDER_PARAM_ADVANCED_CONTROL` 下 mpv 内核可能正等待客户端呈现下一帧，UI 线程若同步调用 mpv 会互等死锁（软解 4:2:2 10-bit 曾复现启动即无响应）。
- **文件结尾检测**：`keep-open=yes` 保留末帧，mpv 此时不发 `END_FILE`，改由观测 `eof-reached` 属性触发循环/切歌。
- **纯音频文件同样有完整界面，并带可视化场景（v0.5.5）**：加载到无视频轨的文件后，事件泵线程会开启 `force-window=yes`，让 mpv 合成一张占位帧来承载 `osd-overlay`，进度条、播放列表、设置面板照常显示；占位帧上报的尺寸会被过滤，不会触发窗口适配。事件泵同时探测 mpv 是否有原生 `audio-visualizer` 属性（默认没有），否则叠加层改用自绘场景：渐变背景 + 封面卡片 + 标题/格式 + 44 根由 `time_pos` 驱动的均衡器柱（紧凑窗口 720×270 自动缩小卡片与字号，HUD 隐藏时柱体占用更多高度）。空状态（不带文件启动、预览关闭 / 引擎停止后）也同样开启空闲视频输出，在黑底画面中央显示 **可点击的 LOGO + 欢迎提示**；此时**不会自动弹出文件选择框**。
- **LOGO 与图标（v0.5.6 新标志：现代扁平蓝→青渐变圆角方块）**：`assets/logo.png` 为品牌标志（**透明背景**）——超椭圆圆角方块 + 5 段蓝→青渐变 `#467CFF → #2A8AFF → #1CB0FC → #22D4EC → #46E8CA` + 裁剪在方块内的左上白色柔光/右下青色辉光 + 白色圆角播放三角（三次贝塞尔切角、光学居中、分层软投影）。`scripts/make-icon.ps1` 纯 GDI+ 矢量绘制 1024×1024 后再 `HighQualityBicubic` + `SourceCopy` 缩小，生成 `logo.png`（512，171 KB）、`icon-256.png`（65 KB）、`icon-128.png`（26 KB）与多尺寸 `glintova.ico`（256/128/64/48/32/24/16 PNG 帧，112 KB，exe 32 px 图标包围盒 30×30、角透明、各尺寸抗锯齿）。`assets/logo-source.png`（旧版光泽气泡源图，已不随公开仓库发布）仅作历史记录。Windows 下 `build.rs` 调用 Windows SDK `rc.exe` 把图标（资源 ID 1）和版本信息资源编译进 `glintova.exe`，资源管理器 / 任务栏 / 托盘图标均使用它；运行时 `assets/icon-128.png` 经 `png` 解码为 winit 窗口图标（标题栏小图标，Linux X11 同样生效）；空状态欢迎画面中央与音频可视化封面卡片均为同一标志的 ASS 矢量重绘（空状态常规窗口约 200 px，窗口过矮按可用高度缩小；v0.5.7 起窗口内左上角 LOGO 按钮已删除）。
- **HiDPI 友好**：界面全部按逻辑像素绘制，`osd-overlay` 的 `PlayResX/Y` 传逻辑尺寸、鼠标坐标按窗口缩放因子换算，150% / 200% 缩放屏幕上控制栏与文字大小不变。

## 使用方法

```text
glintova [选项] [文件 | 文件夹]
```

不带参数启动时显示欢迎空窗口（**不再自动弹出文件选择框**，v0.5.5）：点击窗口中的大 LOGO、左上角 LOGO 菜单、按 `Ctrl+O` 或把文件拖进窗口即可打开；带文件则打开并播放该文件（视频 / 音频 / 图片均可），同时把同目录其他媒体与图片加入播放列表。

| 选项 | 说明 |
|---|---|
| `-h, --help` | 显示帮助 |
| `-V, --version` | 显示版本 |
| `--gl` | 强制使用 OpenGL 渲染后端（Windows 调试/回退） |
| `--8bit` | 使用 8-bit 交换链（默认 Windows 下 D3D11 用 10-bit `R10G10B10A2_UNORM` 输出） |
| `--hwdec <mode>` | mpv 硬解模式：`auto-safe`（默认）、`auto`、`no`。Windows 下 `auto-safe`/`auto` 均映射为 `d3d11va,dxva2`（不可硬解即回退软解），设置面板因此只列「自动（D3D11VA/DXVA2）/ 关闭（软解）」两项 |
| `--no-hwdec` | 等同 `--hwdec no` |
| `--peek` | 以 Quick Look 式无边框预览窗打开文件（空格 / Esc 关闭并退出，Enter 转正式窗口，← / → 同目录切换） |
| `--agent` | Windows：以常驻快速预览代理启动（隐藏热窗口 + 托盘图标 + 资源管理器空格预览 + 本地回环 IPC `127.0.0.1:47823`）。一般无需手动运行：安装程序与每次启动 Glintova 都会确保它在线并写入开机自启项；Linux 上该选项报错退出 |
| `--quit-agent` | Windows：通知正在运行的常驻代理退出后立即返回（安装包卸载时使用） |
| `--volume <0-200>` | 初始音量 |
| `--mute` | 静音启动 |
| `--start <秒>` | 从指定位置开始播放 |
| `--log <文件>` | 把播放引擎日志追加写入文件（排查硬解/格式问题：搜索 `Using hardware decoding` 等行） |
| `--auto-close-ms <毫秒>` | 启动后自动关闭（冒烟测试用） |

### 按键

| 按键 | 作用 |
|---|---|
| **空格** | **播放 / 暂停**（与浏览器一致；暂停在末帧时按空格从头重播） |
| P | 同空格 |
| Esc | 设置面板打开时关闭面板；LOGO 导入菜单打开时关闭菜单；全屏时退出全屏（不关窗） |
| PageUp / PageDown | 上一首 / 下一首 |
| S | 打开 / 关闭设置面板 |
| L | 显示 / 隐藏播放列表侧栏 |
| R | 右侧栏在「播放列表」与「最近播放」之间切换 |
| Tab / H | 切换进度条：自动隐藏 → 常显 → 隐藏 |
| F / F11 | 切换全屏 |
| ← / → | 后退 / 前进「快进 / 快退」步长（默认 5 秒，设置面板 1–30 秒可调） |
| ↑ / ↓ | 音量 +5 / -5 |
| M | 静音切换 |
| Home | 回到开头 |
| V | 切换字幕轨道（关 / 已加载的各条字幕，含内嵌字幕） |
| Ctrl+O | 打开（导入）媒体文件到播放列表（自动切到播放列表视图并展开侧栏） |
| A | 循环切换音轨（配音/语言），toast 显示「音轨 N/M：名称」 |
| 点击 Windows 标题栏图标或标题文字 | 弹出「打开文件…」「打开文件夹…」菜单 |
| 拖放 | 把媒体或图片文件拖进窗口：追加到播放列表并播放；把字幕文件拖进窗口：加载到当前媒体 |
| Alt+F4 / 标题栏 × | 关闭窗口并立即释放文件 |

设置面板内：↑ / ↓ 选择行，← / → 或 Enter 调整或切换，Esc 或 S 关闭面板。

预览窗口（`--peek` 或 Windows 资源管理器空格快速预览）：**空格 / Esc** 关闭预览（释放文件句柄；独立 `--peek` 进程随即退出，常驻代理回到隐藏热态）；**Enter** 转为正式播放器窗口；**← / →** 同目录上一个 / 下一个媒体；`S` 仍可打开设置面板。

空格快速预览（Windows，强制常驻）：安装后即生效，无需开启任何开关。在资源管理器里选中一个媒体文件按空格即可弹出预览窗；无选中项、选中非媒体或焦点在地址栏/重命名框时空格仍交给资源管理器处理。预览窗无边框，**按住画面拖动可移动窗口**，单击仍播放/暂停；预览打开时在资源管理器点击另一个媒体文件会**立即跟随切换并自动播放**（资源管理器保持焦点，预览窗以不抢焦点方式置顶；先把预览窗拖到一旁体验最佳）。托盘图标双击 = 打开 Glintova 正式窗口，右键菜单 = 打开 Glintova / 退出后台预览代理（退出只停本次会话，下次启动 Glintova 或重新登录会自动恢复）。常驻代理运行期间，普通启动 `glintova.exe [文件]` 会自动转发给常驻代理。安装包安装完成即拉起代理并写入开机自启项，卸载时自动停止代理并清理自启项。

最近播放：设置面板「播放历史」默认关闭；开启后打开的每个媒体都会记入「最近播放」（`R` 切换侧栏查看，点击记录重新打开；侧栏 `🗑` 清空）；关闭开关会清空并删除历史文件。

外挂字幕：与媒体同名的字幕（`movie.srt`、`movie.zh.ass`、`movie.forced.vtt`…）打开时自动加载并选中第一条；手动加载用设置面板「加载字幕」行（支持 `.srt .ass .ssa .vtt .sub .idx .sup`），也可直接拖进窗口。

### 鼠标

| 操作 | 作用 |
|---|---|
| 单击 / 拖动进度条 | 单击即跳转；悬停显示气泡（时间 + 播放/暂停(Space)），拖动实时预览 |
| 单击画面 | 播放 / 暂停 |
| 设置面板：加载字幕 / 播放历史 / 空格快速预览 / 截图保存位置 / 设为默认播放器 | 选择字幕文件 / 开关本地历史 / 显示常驻状态（强制开启，点击重新确保代理与自启项，仅 Windows）/ 选择截图保存文件夹（默认 `图片\Glintova`）/ 注册文件关联并打开系统「默认应用」设置（仅 Windows） |
| 控制栏：设置 / 播放列表 / 最近播放(时钟) / 截图(相机) | 打开设置面板 / 显示或隐藏侧栏 / 打开最近播放视图（再次点击收起整个侧栏，仅留主界面） / 保存无损原始分辨率 PNG 截图到「截图保存位置」（默认 `图片\Glintova`） |
| 控制栏：⏮ / ▶⏸ / ⏭ / ↻ | 上一首 / 播放暂停 / 下一首 / 切换循环模式（列表循环 → 单曲循环 → 不循环，带 toast 提示） |
| 控制栏：音量 / 倍速 / 全屏 | 悬停扬声器弹出**竖向音量滑条**（向上增大、向下减小，0–200%，可点击 / 拖动，与设置面板滑块和百分比一致） / 循环 0.5× 0.75× 1.0× 1.25× 1.5× 2.0× / 全屏切换 |
| 视频区域滚轮 | 上一个 / 下一个（上滚 = 上一条，下滚 = 下一条；250 ms 防抖，快速滚动不会连跳） |
| 侧栏 `＋` / `↻` / `↕` / `🗑` | 添加文件 / 重新探测时长 / 名称升·降序切换 / 清空（保留当前播放项） |
| 侧栏单击某行 | 立即切换播放该文件 |
| 侧栏滚轮 | 滚动播放列表 |
| 移动鼠标 | 唤醒自动隐藏的控制栏 |

## 构建

依赖：Rust stable（`rustc`/`cargo`），Windows 需 MSVC 生成工具；Linux 见下文。运行时需要 **libmpv 2.x**（客户端 API ≥ 2.2）。

### Windows（x64）

```powershell
# 1. 下载 libmpv-dev（来自 zhongfly/mpv-winbuild 最新 release，自动校验 SHA256），解包到 third_party\mpv
powershell -ExecutionPolicy Bypass -File scripts\fetch-mpv.ps1

# 2. 编译
cargo build --release

# 3. 打包（复制 exe 与 libmpv-2.dll 到 dist\glintova-win-x64，可选 -Zip 生成 zip）
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1

# 4. 生成 Windows 安装包（需 Inno Setup 6 的 ISCC.exe；输出 dist\Glintova-Setup-<版本>-x64.exe）
powershell -ExecutionPolicy Bypass -File scripts\package-installer.ps1
```

安装包（Inno Setup 6）：默认按当前用户/管理员权限二选一安装到 `Program Files\Glintova`（或用户目录），包含 `glintova.exe`、`libmpv-2.dll`、`LICENSE`、`README.md`、`THIRD_PARTY_NOTICES.md`、`CONTRIBUTING.md`、`SECURITY.md`、`assets\logo.png` 与 `docs\screenshots\*.png`；创建开始菜单快捷方式与卸载项，桌面快捷方式为可选任务；安装结束可勾选立即启动；控制面板「应用和功能」可卸载并清理全部文件。安装包未做代码签名，首次在其它电脑运行可能出现 SmartScreen 提示（选择「更多信息 → 仍要运行」）。

开发时也可以直接把 `third_party\mpv\libmpv-2.dll` 复制到 `target\release\` 后运行：

```powershell
target\release\glintova.exe --log run.log "D:\videos\clip.mov"
```

### Linux（Ubuntu 24.04+，x64；主验证环境 Ubuntu 26.04 LTS）

```bash
# 运行时依赖（编译只需要 Rust 工具链；X11/Wayland/EGL/GLX 均为运行时 dlopen）
sudo apt install libmpv2              # 提供 libmpv.so.2（mpv ≥ 0.37，客户端 API ≥ 2.2）
sudo apt install fonts-noto-cjk       # 中文界面字体（缺失时 fontconfig 会回退到其他字体）
sudo apt install xdg-desktop-portal xdg-desktop-portal-gtk zenity   # 文件选择框（桌面版通常已自带）

cargo build --release
./target/release/glintova --log run.log ~/Videos/clip.mp4
# 打包（生成 dist/glintova-linux-x64/ 与 dist/glintova-linux-x64.tar.gz，含 LICENSE/README/THIRD_PARTY_NOTICES/docs/screenshots）
bash scripts/package-linux.sh
```

> 发布包（Windows zip/安装包、Linux tar）均附带 `LICENSE`、`README.md`、`THIRD_PARTY_NOTICES.md`、`CONTRIBUTING.md`、`SECURITY.md`、`assets/logo.png` 与 `docs/screenshots/`；Linux 包不捆绑 libmpv，运行时需系统 `libmpv2`。

- 版本策略：**Ubuntu 24.04 LTS 是兼容底线**（mpv 0.37，GNOME 46，保留 GNOME on Xorg 会话）；**Ubuntu 26.04 LTS 是当前 LTS 与主验证环境**（2026-04-23 发布、26.04.1 于 8 月发布，标准支持到 2031-04；GNOME 50 + Mesa 26 + Linux 7.0 + 更新的 mpv/libmpv）。CI 用显式标签同时覆盖 `ubuntu-24.04` 与 `ubuntu-26.04`（`ubuntu-latest` 已于 2026-11 迁移到 26.04，不再依赖浮动标签）。
- 桌面会话：26.04 的 GNOME **只有 Wayland 会话**（X11 应用经 XWayland 运行），Glintova 默认走 Wayland/EGL；要验证 X11 后端（GLX/EGL）可在 XWayland 下清掉 `WAYLAND_DISPLAY` 启动（`env -u WAYLAND_DISPLAY ./glintova …`），或在保留 Xorg 会话的 24.04 / Xfce 桌面上测试。
- 渲染：OpenGL render API（X11 上 GLX/EGL，Wayland 上 EGL），界面/自绘 HUD 与 Windows 完全一致；输出为 8-bit RGBA8（`--gl`、`--8bit` 为 Windows 专用开关）。
- 硬解：`--hwdec` 默认 `auto-safe` 直接交给 mpv 按其平台探测（VAAPI / NVDEC 等），失败自动回退软解；出问题可用 `--hwdec no` 排查。
- 文件占用：Linux 本就可以删除正在播放的已打开文件，`glintova://` 流同样保留该能力；关窗时同步释放全部句柄。
- 文件对话框走 rfd 的 XDG Desktop Portal 后端（D-Bus，`libdbus` 运行时 dlopen，缺失时回退 `zenity`）；无桌面环境/无 portal 时会退化为没有弹窗（直接用命令行传入文件即可）。
- **Ubuntu 22.04 不支持**：其 `libmpv1` 是 mpv 0.34（客户端 API 2.1，缺少 gpu-next render API），启动时会得到明确的版本错误；请用 24.04+ 或自备 `libmpv.so.2`。
- 已在真实 Ubuntu 桌面实测：**Ubuntu 26.04.1 LTS**（VirtualBox 虚拟机，GNOME 50 Wayland 会话 + XWayland）与 **Ubuntu 24.04.5 LTS**（VirtualBox 虚拟机，GNOME 46 **Xorg 会话**，兼容底线 / libmpv 0.37），构建、单测、打包、播放、字幕、设置面板、portal 文件框、删除播放中文件、X11 路径均通过，详见下方「v0.4.0 Ubuntu 26.04.1 LTS 虚拟机实测」「v0.4.1 Ubuntu 24.04.5 LTS（Xorg）虚拟机实测」与 [`docs/analysis.md`](docs/analysis.md) 第 19、20 节；GitHub Actions `windows-latest` / `ubuntu-24.04` / `ubuntu-26.04` 矩阵已于 2026-12-24 首次实跑全部通过（[run #2](https://github.com/SmoneX/glintova/actions/runs/51384634656)）。

### 测试素材（验证 10-bit 4:2:2）

```powershell
powershell -ExecutionPolicy Bypass -File scripts\make-test-media.ps1 -OutDir test-media
```

生成 ProRes 422 10-bit、HEVC Main 4:2:2 10-bit、H.264 High 4:2:2 10-bit、HEVC 4:2:0 8-bit 测试片与一段 WAV 音调（需要 PATH 中有 `ffmpeg`），
用 `--log run.log` 运行后在日志中查看实际走的硬解/软解路径。

## 目录结构

```text
crates/
  glintova-core/   引擎库：libmpv FFI/动态加载、共享删除文件流、Player 生命周期与事件泵、轻量时长探测 probe.rs（MP4/MOV/M4A/3GP、MKV/WebM、WAV、FLAC、MP3、Ogg Vorbis/Opus、AVI、FLV、ASF/WMV）、外挂字幕查找 subs.rs
  glintova-app/    可执行程序：CLI、winit 窗口与输入、D3D11 / OpenGL 渲染后端、overlay.rs（iQIYI 式界面 + 空状态「打开」按钮与菜单 + 音频可视化场景）、app.rs（播放列表/循环/倍速/音轨/预览与最近播放视图/图片 PSD 与 RAW 回退/截图目录）、raw.rs（相机 RAW 内嵌 JPEG 预览提取，纯 std）、store.rs（本地偏好与最近播放持久化）、agent.rs（Windows 常驻代理：托盘 + 资源管理器空格钩子 + 选中项监视缓存 + 回环 IPC + 空闲工作集回收）、assoc.rs（Windows 默认播放器注册）、titlebar.rs（Windows 标题栏图标/文字点击弹出打开菜单 + 无激活置顶）
docs/
  analysis.md      技术方案分析、设计权衡与开发过程记录
  naming.md        命名调研与可用性检查记录
  screenshots/     README 界面截图（Windows v0.5.8 实拍）
assets/
  logo.png         512×512 文档用 LOGO（README 引用）
  icon-256.png / icon-128.png  应用图标（嵌入二进制作窗口图标）
  glintova.ico     多尺寸 Windows 图标（由 build.rs 嵌入 exe 资源）
scripts/
  fetch-mpv.ps1          下载并解包 libmpv-dev（Windows，校验 SHA256）
  package-windows.ps1    生成 dist/glintova-win-x64
  package-installer.ps1  用 Inno Setup 6 生成 dist/Glintova-Setup-<版本>-x64.exe（Windows 安装包）
  installer.iss          Inno Setup 安装脚本（开始菜单/桌面快捷方式/卸载/版本信息）
  package-linux.sh       生成 dist/glintova-linux-x64.tar.gz（Linux）
  make-icon.ps1          矢量绘制品牌标志并生成 logo.png / icon-*.png / glintova.ico（GDI+ 矢量）
  make-test-media.ps1    生成 4:2:2 10-bit 测试片
  check-name.ps1         复核名称/仓库名可用性
THIRD_PARTY_NOTICES.md   第三方组件来源与许可说明
CONTRIBUTING.md          贡献指南
SECURITY.md              安全策略与漏洞报告
```

## 验证状态（2026-12-22 起，Windows 11 x64 测试机：40 线程 CPU + Radeon RX Vega；后续版本记录见各小节）

> 文档说明：以下「验证状态」与各版本小节是开发过程中的实测记录，部分自动化测试脚本依赖本地测试素材与虚拟机、未随仓库发布；更完整的技术选型、踩坑与设计权衡见 [`docs/analysis.md`](docs/analysis.md)。已审核公开内容不含账号、密钥、令牌或凭据。

| 项目 | 结果 |
|---|---|
| `cargo build --release` | 通过，`glintova.exe` ≈ 1 MB |
| D3D11 后端（`gpu-next` + D3D11 render API） | 初始化成功（feature level 11_0） |
| OpenGL 后端（`--gl`） | 初始化成功，可播放视频 |
| HEVC 8-bit 4:2:0 1080p | 硬解 `d3d11va` 零拷贝，`VO: [libmpv] d3d11[nv12]` |
| HEVC Main 4:2:2 10-bit 1080p | 本机显卡无 422 硬解 → 自动回退软解，`VO: [libmpv] yuv422p10`，实时播放 |
| H.264 High 4:2:2 10-bit 1080p | 同上：回退软解，`VO: [libmpv] yuv422p10`，实时播放 |
| ProRes 422 10-bit 1080p（1920×1080 25fps） | 软解 + GPU 渲染 `yuv422p10`，中段 00:01.88 → 00:04.60 画面与时间码正常推进，不卡顿 |
| 启动耗时（热缓存，进程起 → `media loaded`） | ≈ 0.33 s；到首帧出画 ≈ 0.4–0.7 s |
| 播放中删除文件 | 成功（`FILE_SHARE_DELETE`） |
| 原生窗口 | 样式 `WS_CAPTION | WS_THICKFRAME`，`caption=True thickframe=True`；标题 `hud_test_20s.mp4 - Glintova`；深色标题栏；最小化/最大化/关闭为系统原生按钮；WM_CLOSE → 退出码 0 |
| 空格播放/暂停 | 日志 `key pressed: Space` → `toggle play -> paused=true/false`；暂停时控制栏切为 ▶，再按继续播放 |
| 播放列表侧栏 | 6 个测试文件全部探测出时长（00:05/00:20/00:03…），类型图标、当前行深灰底 + 绿字均衡器图标正确；画面按侧栏宽度居中（`video-margin-ratio-right`）不被遮挡 |
| 进度条悬停气泡 | 悬停显示 `00:07  暂停(Space)`，轨道加粗、滑钮放大 |
| 播完自动下一首 | ProRes 5 s 播完 → `end of file (eof), loop mode: 列表循环` → `play index 5: tone_3s.wav`（标题变为 tone_3s.wav） |
| 交互回归（真实鼠标/键盘注入） | 下一首→ProRes、侧栏点行→HEVC 8-bit、循环三态（列表→单曲→不循环）、倍速→1.25x、设置面板开/Esc 关、排序降序、`L` 收起/展开侧栏、清空剩 1 项、WM_CLOSE 退出码 0 全部通过 |
| 软解 4:2:2 启动死锁修复 | UI 线程改异步命令 + 状态采样后 ProRes 启动即可交互（`responding=True`），不再卡死 |

### v0.2.0 优化回归（2026-12-22，本机 Windows 11 x64，96 DPI）

| 项目 | 结果 |
|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings`（rustc 1.99.1） | 通过（修复 probe 十六进制分组、日志宏 `$crate`、类型别名、range pattern、D3D11 冗余转换等 lint，CI 恢复绿灯） |
| `cargo test --workspace` | 17 项单测通过：probe 12（MP4 / FLAC / WAV / MP3 CBR + ID3 + Xing / Ogg Vorbis / Ogg Opus / AVI / MKV 已知与未知长度 Segment / 坏文件）、source 1、overlay 几何 5 |
| 切换视频自动重适配窗口 | 640×360 → 940×360；滚轮切到 320×240 → 620×270（<720 侧栏自动隐藏）；再切回 → 940×360（修复 `VideoSize` 只上报一次的问题） |
| 纯音频文件 HUD | 播放 WAV 时侧栏、进度条、设置面板完整渲染（`force-window=yes` 仅在加载无视频轨文件后开启；占位帧不触发窗口适配） |
| 音量悬停滑条 / 0–200% 统一 | 悬停扬声器弹出滑条；点击 75% → 日志 `volume: 150`；从 50% 拖到 100% → `volume: 200`；设置面板显示 150% 且滑块在 75% 位置 |
| 视频区域滚轮切歌 | 上滚 → 上一条（首项回卷到末项），下滚 → 下一条；60 ms 内连发两次下滚只切一次（250 ms 防抖） |
| Windows 硬解选项 | 设置面板只列「自动（D3D11VA/DXVA2）/ 关闭（软解）」，不再有两档等价的“自动” |
| 侧栏 240 px 窄布局 | 表头“共 N 个视频”放不下时自动隐藏，不再与右侧图标重叠 |
| 回归测试（真实鼠标/键盘注入 + 截图） | 空格暂停/继续、设置面板开/Esc 关、Tab 三档 HUD、WM_CLOSE 退出码 0、纯音频播放、切歌重适配全部通过 |
| `--gl` + `--hwdec no` 冒烟 | OpenGL 后端初始化成功，WAV 播放退出码 0 |
| 版本 | `glintova --version` → `glintova 0.2.0` |
| HiDPI 布局 | 已统一为逻辑像素坐标；本机 96 DPI（100%）回归通过，150% / 200% 尚未在真实高分屏上实测 |

### v0.3.0 功能批次（第三批：外挂字幕 + 10-bit 交换链 + FLV/WMV 探测，2026-12-22）

| 项目 | 结果 |
|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | 通过 |
| `cargo test --workspace` | 23 项通过：probe 14（新增 FLV onMetaData、ASF/WMV File Properties）、subs 3、source 1、overlay 6 |
| 外挂字幕自动加载 | `a_sub_clip.avi` + `a_sub_clip.srt` + `a_sub_clip.zh.ass`：`media loaded` 后日志 `sidecar subtitles: 2 found`，画面渲染 SRT 两行中文；toast「已加载 2 条同名字幕」 |
| `V` 切换字幕轨道 | 第 1 次 → 选中 `.zh.ass`（橙色高亮行显示）；第 2 次 → 关闭（画面无字幕）；第 3 次 → 回到 SRT（截图逐项确认） |
| 切到无字幕条目 | PageDown 到 `b_no_sub.wav` 后不再有 `sidecar subtitles` 日志，画面无残留字幕 |
| 设置面板「加载字幕」 | 第 8 行显示「加载字幕 / 选择文件…」，↑↓ 可选中；Enter 打开系统文件对话框（标题「加载字幕」），Esc 取消后窗口仍响应；360 px 矮窗口下 8 行自动压缩不溢出（480×270 亦有单测） |
| 10-bit 交换链 | 默认启动日志 `D3D11 renderer initialised (1280x720, R10G10B10A2_UNORM 10-bit, feature level D3D_FEATURE_LEVEL_11_0)`；`--8bit` 启动日志 `B8G8R8A8_UNORM 8-bit`；两者播放画面正常、退出码 0 |
| `--gl --hwdec no` 冒烟 | OpenGL 后端初始化成功、WAV 播放、退出码 0 |
| 真实输入回归（沿用 v0.2 脚本） | 20/20 通过（空格/音量/滚轮切歌/窗口重适配/设置面板/Tab/WM_CLOSE 退出码 0） |
| 版本 | `glintova --version` → `glintova 0.3.0` |

### v0.3.0 Linux（Ubuntu）兼容准备（2026-12-22，未在真实 Ubuntu 运行）

| 项目 | 结果 |
|---|---|
| `cargo check --target x86_64-unknown-linux-gnu --workspace --all-targets`（本机 Windows 交叉检查，rustup 目标经 rsproxy 镜像安装） | 通过 |
| `cargo clippy --target x86_64-unknown-linux-gnu --workspace --all-targets -- -D warnings` | 通过（顺带修掉 3 处非 Windows 才出现的未使用变量告警：全屏还原 `rezoom`、`force_gl`、`ten_bit`） |
| Linux 问题修复 | ① `rfd` 在 Linux 必须启用恰好一个后端 feature：改为 `default-features = false, features = ["xdg-portal"]`（此前会触发 rfd `build.rs` panic，Linux 上无法编译）；② libmpv 加载候选增加 `libmpv.so.1` / 可执行文件同目录副本，并在错误信息里给出 Linux 提示；③ 界面字体 Linux 分支改用 `Noto Sans CJK SC`；④ 帮助/文档标注 `--gl`、`--8bit` 的适用范围 |
| CI | [`.github/workflows/ci.yml`](.github/workflows/ci.yml) 增加 `ubuntu-latest` 任务：安装 `libmpv-dev`、clippy、release 构建、单测、`scripts/package-linux.sh` 打包并上传 `glintova-linux-x64.tar.gz` |
| 未验证项 | 本机无 WSL/Docker，**未实际链接/运行 Linux 二进制**：窗口创建（X11/Wayland）、OpenGL render API（EGL/GLX）、mpv 硬解/音频输出、rfd portal 对话框、libass 中文字体均待在真实 Ubuntu 24.04 桌面上用 `--log` 验证 |

### v0.4.0 平台收敛（放弃 macOS，仅支持 Windows + Ubuntu，2026-12-23）

| 项目 | 结果 |
|---|---|
| 平台范围 | 支持矩阵收敛为 **Windows x64 + Linux（Ubuntu 24.04+）**；macOS 从未在真实 Mac 上验证，移除其代码分支、CI 任务与 VideoToolbox/CGL 文档承诺；GL 渲染后端保留（Linux 使用，同时是 Windows `--gl` 回退） |
| 代码清理 | `ffi.rs` 删除 `#[cfg(target_os = "macos")]` dylib 候选（Linux 分支收敛为 `#[cfg(target_os = "linux")]`）及 macOS 安装提示；`overlay.rs` 字体表去掉 `PingFang SC`（Linux → Noto Sans CJK SC，Windows → Microsoft YaHei UI）；`painter/gl.rs`、`painter/mod.rs`、`main.rs`、`player.rs`、`source.rs`、`Cargo.toml` 注释同步；无逻辑改动 |
| CI | [`.github/workflows/ci.yml`](.github/workflows/ci.yml) 只保留 Windows 与 Linux 任务（删除 `macos-latest`、`brew install mpv` 与 macOS 产物上传） |
| 验证 | Windows：`clippy --workspace --all-targets -- -D warnings` 通过、23 项单测通过、release 构建通过（`glintova --version` → `glintova 0.4.0`）；Linux 目标：`cargo clippy --target x86_64-unknown-linux-gnu --workspace --all-targets -- -D warnings` 通过；Windows 真实窗口回归 20/20 通过、`--auto-close-ms` 冒烟退出码 0 |

### v0.4.0 Ubuntu 版本策略：24.04 兼容底线 + 26.04 主验证环境（2026-12-23）

| 项目 | 结果 |
|---|---|
| 决策 | 支持声明保持 **Ubuntu 24.04+**（兼容底线：mpv 0.37 / GNOME 46 / 保留 Xorg 会话）；新手 VM 与日常验证使用 **Ubuntu 26.04 LTS**（2026-04-23 发布、26.04.1 于 2026-08 发布、标准支持至 2031-04；GNOME 50 仅 Wayland 会话、Mesa 26、Linux 7.0、更新的 mpv/libmpv 更接近 Windows 端 zhongfly 构建） |
| CI 改动 | [`.github/workflows/ci.yml`](.github/workflows/ci.yml) 把 Linux 从浮动 `ubuntu-latest` 改为显式矩阵 **`ubuntu-24.04` + `ubuntu-26.04`**（`ubuntu-latest` 已于 2026-11 迁移到 26.04）；缓存键改用 `matrix.os` 避免两套 Ubuntu 共用同一 target 缓存；产物名分别为 `glintova-linux-x64-ubuntu24.04` 与 `glintova-linux-x64`（避免 v4 artifact 重名） |
| 会话说明 | 26.04 移除了 GNOME on Xorg；Glintova 在 26.04 上默认走 Wayland/EGL，X11 路径用 XWayland（`env -u WAYLAND_DISPLAY`）或 24.04 / Xfce 桌面补测 |
| 待做 | 在 Ubuntu 26.04.1 LTS Desktop 虚拟机（4 vCPU / 8–10 GB 内存 / 40 GB，Wayland 主测）上完成首次真实运行验证；分步安装与验证清单见 [`docs/analysis.md`](docs/analysis.md) 第 18 节（**已完成**，结果见下节） |

### v0.4.0 Ubuntu 26.04.1 LTS 虚拟机实测（2026-12-23）

在宿主机（Windows，32 GB 内存）用 **VirtualBox 7.2.24** 建 Ubuntu **26.04.1 LTS live-server** 虚拟机：4 vCPU / 10 GB 内存 / 40 GB 磁盘 / VMSVGA（3D 关闭，Mesa llvmpipe），ISO 的 SHA256 与官方 `SHA256SUMS` 一致；无人值守 autoinstall（清华源，安装 `openssh-server`，安装完断电）后加装 `ubuntu-desktop`、`libmpv2`、`fonts-noto-cjk`、`xdg-desktop-portal(-gtk)`、`zenity`、`xdotool`、`ydotool` 并配置 GDM 自动登录。

| 检查项 | 结果 |
|---|---|
| 系统 / 依赖 | Ubuntu 26.04.1 LTS，Linux 7.0.0-56-generic，GNOME Shell 50.1（**Wayland** 会话，`loginctl` Type=wayland），`libmpv2 0.41.0-2ubuntu4`（`libmpv.so.2`，含 libass / libplacebo 7.360 / FFmpeg 8.0.1） |
| 构建 / 单测 / 打包 | rustc/cargo 1.100.1（rsproxy）：`cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 23 项通过（6+17）；`cargo build --release --workspace` 通过（`glintova 0.4.0`，3.6 MB）；`bash scripts/package-linux.sh` 生成 `dist/glintova-linux-x64.tar.gz`（1.5 MB，含 `glintova`/`README.md`/`LICENSE`） |
| Wayland 冒烟 | 日志：`OpenGL renderer initialised (window 1213×720)`、`media loaded`、`VO: [libmpv] 640x360 bgr24`、`video size: 640x360`、`closing window…`，退出码 0；EGL 经 Mesa 回退到 llvmpipe 软件渲染（`libmpv_render: Suspected software renderer` 警告，符合 VM 无 GPU 预期） |
| 播放 / 界面 | Wayland 下出画 + HUD + 中文侧栏（「播放列表 / 共 N 个视频 / 时长」）+ 设置面板 8 行（含「加载字幕」）+ toast，中文（Noto Sans CJK 回退，ASS 样式字体名 `Microsoft YaHei` 也能替换渲染）无缺字 |
| 外挂字幕 | `sidecar subtitles: 2 found` 自动加载 SRT + ASS；`V`：SRT → ASS（橙色高亮标签生效）→ 关 → SRT；切到无字幕条目无残留 |
| 手动字幕（portal） | 设置面板 →「加载字幕」→ Enter：`xdg-desktop-portal-gtk` 文件框（标题「加载字幕」、字幕筛选器、工作目录）正常弹出；路径补全选中 `custom_sub.srt` 后日志 `subtitle loaded`，画面叠加「手动加载字幕 MANUAL SUB OK」；对话框开启期间事件循环保持响应（修复后不再触发 GNOME「未响应」） |
| 播放控制 | 空格暂停/继续（HUD 图标与 `toggle play` 日志对应）；`↑/↓` 音量 105/110/105；`L` 侧栏；`Tab` HUD 常显；`F` 全屏（1280×800 铺满、HUD 全宽）/ `Esc` 退出；`PgDn` 切歌；滚轮切歌（ydotool 注入滚轮 → `play index`）；`Alt+F4` 关窗退出码 0（`/run/…/live-wrap.sh` 记录） |
| 自动续播 / 循环 | AVI（20 s）EOF → 自动切到 WAV（30 s）并**真正开始播放**（HUD 00:01→00:11→…，总时长 00:30）→ WAV EOF → 回到 AVI；单曲循环改为原地 `seek 0`，手动字幕在循环后保留 |
| `glintova://` 删除播放中文件 | `rm` 后 `/proc/<pid>/fd` 显示 `victim.avi (deleted)`，画面与进度继续到 20 s EOF（随后列表循环重开失败给出「无法打开」toast，预期） |
| X11 路径（XWayland） | `env -u WAYLAND_DISPLAY` 启动：`xdotool search --name Glintova` 能找到 X 窗口，日志 `OpenGL renderer initialised (1280×720)`、`media loaded`、`VO: [libmpv]`、退出码 0 |
| 发现并修复的问题 | ① mpv **v0.41.0 发行版**的命名参数 map 用 `name` 键，而 git master/新版用 `_name`（Linux 0.41.0 下 `osd-overlay` 全部 `invalid parameter`、HUD 不显示）→ 改为跨版本稳定的位置参数数组；② `keep-open` 在 EOF 将全局 `pause` 置真且跨 `loadfile` 保留，下一首停在 00:00 → `load_path` 显式 `set pause no`；③ 切歌瞬间残留的旧 `eof-reached` 与错位 `FileLoaded` 导致连跳两首、字幕重复加载 → `FileLoaded` 携带流 id 与当前加载比对、EOF 仅在该文件加载完成后生效；④ `rfd` 同步对话框阻塞 UI 线程，GNOME 数秒后弹「未响应」→ 运行时文件对话框改到工作线程 + 事件回传；⑤ 单曲列表循环重载文件会丢手动字幕 → 单曲循环改原地 seek |
| VM 环境说明 | VirtualBox `null`/默认 WASAPI 音频后端均不驱动客户机 HDA（ALSA `hw_ptr` 恒 0，mpv 停在 00:00）；在会话内创建 PipeWire `support.null-audio-sink` 并设为默认后音频时钟正常（WAV 30 s 正常播完）。VM 不能验证：VAAPI/NVDEC 硬解与 4K/10-bit 性能、NVIDIA 专有驱动、多屏混合 DPI、真实音频硬件延迟；Ubuntu 24.04 真实桌面（Xorg 会话）与 GitHub Actions 新矩阵仍待实跑 |
| 回归 | 上述修复后 Windows 端重跑：clippy + 23 项单测通过；真实窗口回归 20/20、字幕套件（`subs.ps1` 全 PASS）、手动字幕对话框（`subdlg.ps1` 全 PASS，含 worker 线程打开/取消/仍响应）均通过 |

### v0.4.1 Ubuntu 24.04.5 LTS（Xorg 会话）虚拟机实测（2026-12-23）

在宿主机用 **VirtualBox 7.2.24** 建 Ubuntu **24.04.5 LTS live-server** 虚拟机（4 vCPU / 10 GB / 40 GB / VMSVGA 3D 关闭 → Mesa llvmpipe），ISO 的 SHA256 与官方 `SHA256SUMS` 一致，无人值守 autoinstall 后加装 `ubuntu-desktop`、`libmpv2`、`fonts-noto-cjk`、`xdg-desktop-portal(-gtk)`、`zenity`、`xdotool` 等，GDM 配置自动登录 + `WaylandEnable=false`（**强制 GNOME on Xorg**，`loginctl` Type=x11，Xorg 跑在 vt2）。

| 检查项 | 结果 |
|---|---|
| 系统 / 依赖 | Ubuntu 24.04.5 LTS，Linux 6.8.0-163-generic，GNOME Shell 46.0（**Xorg 会话**），`libmpv2 0.37.0-1ubuntu4`（`libmpv.so.2.2.0`，mpv 0.37），`xdg-desktop-portal 1.18.4`，`fonts-noto-cjk`，Mesa 25.2.8 llvmpipe（`glxinfo`：OpenGL 4.5，direct rendering Yes） |
| 构建 / 单测 / 打包 | rustc/cargo 1.100.1（rsproxy）：`clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 23 项通过（6+17）；`cargo build --release --workspace` 通过（`glintova 0.4.1`，3.6 MB）；`bash scripts/package-linux.sh` 生成 `glintova-linux-x64.tar.gz`（1.5 MB，含 `glintova`/`README.md`/`LICENSE`） |
| Xorg 冒烟 | 纯 X11（无 Wayland）：日志 `OpenGL renderer initialised (window 1280×720)`、`media loaded`、`VO: [libmpv] 640x360 bgr24`、`video size: 640x360`、`closing window…`，`--auto-close-ms` 退出码 0；llvmpipe 软渲染（`Suspected software renderer` 警告预期） |
| 播放 / 界面 | 出画 + HUD + 中文侧栏 + 8 行设置面板（硬件解码/进度条/快进快退/音量/静音/全屏/窗口置顶/加载字幕）+ toast 正常，中文字体无缺字（Noto Sans CJK 回退）；视频网格渐变画面渲染正常 |
| 外挂字幕 | `sidecar subtitles: 2 found` 自动加载 SRT + ASS；播放中 `V` 切换 ASS → SRT → 关闭 → ASS（mpv `Track switched` 与截图一致）；切换到无字幕条目（WAV）无残留 |
| 手动字幕（portal） | 设置面板 → 点「加载字幕」：`xdg-desktop-portal-gtk` 文件框（标题「加载字幕」、字幕筛选、打开在当前文件目录）弹出且主窗口保持响应；Ctrl+L 输入 `~/media/manual/custom_sub.srt` 回车 → `subtitle loaded` + toast「已加载字幕: custom_sub.srt」+ 画面叠加显示 |
| 播放控制（Xorg 原生 xdotool 注入） | 空格暂停/继续；`↑/↓` 音量 100→105→110→105→100；滚轮（按钮 4/5）在视频区上/下切歌 → `play index` 切换；`L` 侧栏开关（`playlist sidebar: false/true`）；`Tab` 三态（自动隐藏→常显→隐藏）；`F` 全屏 → 1280×800 铺满、再按还原（`fullscreen: true/false`）；`PgDn` 切歌；`Alt+F4` 关窗退出码 0（4 次实例均 0） |
| 自动续播 / 循环 | AVI（20 s）EOF → 自动切到 WAV（30 s）并实时播放（PipeWire null sink 下 00:13→00:17 约 4 秒走 4 秒，总时长 00:30）→ WAV EOF → 自动回到 AVI（重新加载 2 条同名侧车字幕 + toast）；清空列表剩单条 + 手动字幕：EOF 后 `end of file (eof)` 原地 `seek 0` 重启（无 `play index`/重新加字幕日志），循环后 00:02 仍显示手动字幕「manual custom subtitle」（修复 ⑤ 复验通过） |
| `glintova://` 删除播放中文件 | 播放 `victim.avi` 时 `rm`：`/proc/<pid>/fd` 显示 `victim.avi (deleted)`，HUD 进度继续（00:07/00:20）到 20 s EOF；单条列表循环对已删除在播 fd 原地重启继续播放，退出码 0 |
| 发现并修复的问题 | ⑥ **`autocreate-playlist` 是 mpv 0.38+ 选项**，24.04 的 libmpv 0.37 不识别 → `mpv_set_option_string` 返回 `MPV_ERROR_OPTION_NOT_FOUND`（-5），引擎初始化直接 fatal（「Failed to start the playback engine」）。修复：`BASE_OPTIONS` 里的较新选项移入 `OPTIONAL_OPTIONS`，以 `tolerate_missing=true` 仅在 `MPV_ERROR_OPTION_NOT_FOUND` 时忽略（其它错误仍报错）；0.38+ 上仍照常设置。`ffi.rs` 新增 `MPV_ERROR_OPTION_NOT_FOUND = -5` |
| VM 环境说明 | ① 24.04 live-server 无人值守 + `--no-install-recommends ubuntu-desktop` 未安装 NetworkManager，netplan 默认渲染器启动失败 → 直接用 systemd-networkd 配置 `enp0s3` DHCP（`/etc/systemd/network/10-enp0s3.network`）；② 重启后 `ssh.service` 处于 disabled/inactive（`ssh.socket` 激活未生效）→ `systemctl enable --now ssh`；③ 音频与 26.04 相同，需在会话内创建 PipeWire `support.null-audio-sink` 并设为默认，WAV 才实时走时；④ portal 文件框在无父窗口句柄时偶发于主窗口之后打开（需 `xdotool windowactivate`），且连续两次点击「加载字幕」会各开一个对话框（第一个未关闭时） |
| 回归 | Windows 端重跑：`clippy` + 23 项单测通过；真实窗口回归 20/20、`subs.ps1`、`subdlg.ps1` 全 PASS；`dist/glintova-win-x64(.zip)` 与 `dist/glintova-linux-x64.tar.gz` 均以 0.4.1 重新打包 |
| 仍未验证 | GitHub Actions `ubuntu-24.04` / `ubuntu-26.04` 矩阵首次实跑；VM 内无法覆盖 VAAPI/NVDEC 硬解、4K/10-bit 性能、多屏混合 DPI、真实音频硬件延迟 |

### v0.5.0 最近播放 + 预览模式 + 空格快速预览（常驻热引擎，2026-12-23）

针对「打开媒体最快、兼容 NVIDIA/Intel/AMD、关闭窗口即解除媒体绑定、Windows 资源管理器空格预览、借鉴 macOS Quick Look、可关闭的播放历史」这一批目标（方案 A + 历史/空格预览默认关）：

| 项目 | 结果 |
|---|---|
| 为什么 macOS Quick Look 快（借鉴点） | ① 系统级常驻热服务（`QuickLookUIService`）与框架早已在 dyld 共享缓存里驻留，无进程冷启动；② 窗口/图层与渲染管线复用；③ VideoToolbox 硬解 → IOSurface/CVPixelBuffer 零拷贝 → Metal/AVPlayerLayer；④ Apple Silicon 统一内存 + 专用媒体引擎；⑤ Finder 预先提供缩略图/元数据。Glintova 能落地的部分：**常驻热进程**（窗口 + libmpv + D3D11 设备/交换链 + `mpv_render_context_create` 一次性完成）、**复用窗口与渲染上下文**、**零拷贝 D3D11VA 硬解**（Windows 已有，NVIDIA/Intel/AMD 统一走 D3D11VA→DXVA2→软解回退，不依赖厂商私有 API）；统一内存/专用媒体引擎属硬件层面，无法在软件层复刻 |
| 启动耗时拆解（v0.4.1 冷启动日志） | `starting → windows chrome` ≈ 48 ms；`chrome → D3D11 renderer initialised` ≈ **514–560 ms**（窗口 + D3D11 设备/交换链 + mpv render 上下文 + gpu-next/libplacebo 初始化）；`opening → media loaded` ≈ 6–10 ms；`→ video size` ≈ 100 ms。瓶颈不在文件 I/O，而在每进程一次的 GPU/渲染初始化 → 常驻热引擎一次性摊掉 |
| 常驻热引擎 / 预览模式（A） | 新增 `--peek`：无边框 Quick Look 式预览窗；空格 / Esc 关闭（`Player::stop_and_release` = `stop` + 清空流注册表，立即释放文件句柄），Enter 转正式播放器窗口（恢复边框/标题/侧栏并重新适配窗口尺寸），← / → 同目录切换；`--agent` 启动时隐藏窗口并预热引擎，预览关闭后回到隐藏热态继续复用。窗口属性 `create_surface(..., visible)` 支持隐藏创建，预览/常驻均不闪正式窗口 |
| Windows 空格快速预览（默认关） | `agent.rs`：回环 TCP `127.0.0.1:47823`（`OPEN <path>` / `PEEK <path>` / `SHOW` / `QUIT`，应答 `OK`）+ `WH_KEYBOARD_LL` 钩子（前台类名 `CabinetWClass`/`ExploreWClass` + 首次空格按下 → 投递到隐藏消息窗口线程）+ Shell COM 读取选中项（`IShellWindows::Item` → `IWebBrowser2::HWND` 匹配前台窗口 → `IServiceProvider::QueryService(SID_STopLevelBrowser)` → `IShellBrowser::QueryActiveShellView` → `IFolderView2::GetSelection` → `IShellItem::GetDisplayName`）+ 托盘图标（双击打开正式窗口 / 右键菜单：打开 Glintova / 退出）+ `Shell_NotifyIconW`。非媒体或无选中项不拦截；自动重复按键仅在资源管理器仍为前台时吞掉，避免误触。单实例转发：普通启动在检测到代理在线时把 `OPEN`/`SHOW` 发给代理并立刻以 0 退出（带 `--log`/`--peek`/`--agent`/调试参数时不转发） |
| 空格快速预览 开关 | 设置面板第 10 行（仅 Windows，默认关）：开启写入 `%APPDATA%\Glintova\settings.conf`（`space_preview=1`）、写入 HKCU `Run\GlintovaQuickPreview` = `"<exe>" --agent` 并后台拉起代理（`CREATE_NO_WINDOW|DETACHED_PROCESS`）；关闭时删除自启项、保存 `space_preview=0` 并让代理退出（普通窗口内通过 IPC 发 `QUIT`；代理窗口内直接关停） |
| 最近播放（默认关，b） | 设置面板第 9 行「播放历史」：默认 `history=0`，不创建任何历史文件；开启后加载 `history.txt` 并把当前文件记入（`record_history`，`push_history` 去重前移，上限 50 条，绝对路径每行一条）；`load_file` 成功即记录。侧栏「最近播放」视图：标题「最近播放 / 共 N 条记录」、无时长列、无当前行高亮、空状态提示（未开启 / 暂无记录）；`R` 或控制栏时钟按钮切换，点击记录直接 `open_path`，`🗑` 清空历史，`＋/↻/↕` 自动切回播放列表；关闭开关立刻清空内存列表与 `history.txt` |
| 单测 / 静态检查 | `cargo clippy --workspace --all-targets -- -D warnings` 通过（Windows 与 `--target x86_64-unknown-linux-gnu` 双目标）；`cargo test --workspace` 25 项通过（新增 `store.rs` 2 项：偏好往返/默认值、历史去重与上限 + overlay 设置行断言更新） |
| Windows 真实窗口实测（`v05.ps1`，82 项全 PASS） | **预览模式**：`--peek` 无边框（外框==客户区 640×360、偏移 0,0）、标题 `w_big.avi - 预览`、→/← 切歌（`play index 1/0`）、Esc 退出码 0 且日志 `peek closed`、预览关闭后立即 `Remove-Item` 成功；Enter 转正式窗口（标题 `w_big.avi - Glintova`、外框 956×399 vs 客户区 940×360 有边框、侧栏恢复）；**常驻代理**：`agent: ready` / `ipc listening` / `explorer space hook installed` / `tray icon added`、初始隐藏（`IsWindowVisible=false`）；普通启动 `glintova.exe <文件>` 转发后退出码 0、代理日志 `agent: open` + `media loaded` 并显示带框窗口；`WM_CLOSE` → `agent: window closed, staying resident`、窗口隐藏、进程存活，重开后文件可删除；TCP `PEEK` → 无边框预览可见（`agent-peek-borderless`）→ 空格关闭 → 回隐藏热态仍存活；TCP `SHOW` → 带框窗口；TCP `QUIT` → 退出码 0；**设置**：默认无 `history.txt`；第 9 行开/关历史（`history=1` 且文件写入 → `history=0` 且文件删除）、第 10 行开/关空格快速预览（`space_preview=1`、注册表值 `"...\glintova.exe" --agent`、代理进程被拉起；关闭后 `space_preview=0`、注册表值删除、代理进程退出）；`R` 切换侧栏视图日志与截图；**历史持久化**：开历史后播两首 → `history.txt` 最新在前两条 → 重启后 `R` 进入历史视图点击第 2 行 → 打开 `x_tone.wav`（日志 `opening …x_tone.wav`） |
| 资源管理器空格实测（`hook.ps1`，12 项全 PASS） | 启动 `--agent`，`explorer.exe /select,<w_big.avi>` 打开文件夹并聚焦 → 发送空格：钩子吞掉按键、日志 `agent: explorer space -> …w_big.avi`、`peek:` 打开无边框 640×360 预览（外框==客户区）且**成为前台窗口**（`GetForegroundWindow` == 预览窗口）；预览内按空格 → `peek closed` + `agent: idle (window hidden)`；TCP `QUIT` 退出码 0 |
| 回归 | Windows：`test_focus.ps1` 20/20、`subs.ps1` 11/11（10-bit + 侧车字幕 + V 循环）、`subdlg.ps1` 8/8（设置 8 行→「加载字幕」仍在第 8 行，行号不变）全部 PASS；`subdlg.ps1` 的窗口聚焦助手补充 `AttachThreadInput`（测试脚本侧改进，非产品问题）。最终 `dist/glintova-win-x64/glintova.exe`（0.5.0）上重跑 `v05.ps1` 82/82、`hook.ps1` 12/12 |
| Linux 实测（Ubuntu 24.04.5 LTS VM，Xorg 会话） | rustc/cargo 1.100.1：`cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 25 项通过（8+17）；`cargo build --release` 通过（`glintova 0.5.0`，3,686,112 字节）；`bash scripts/package-linux.sh` 生成 `dist/glintova-linux-x64.tar.gz`（约 1.55 MB，含 0.5.0 README）。Xorg 会话内 `--peek` 冒烟（`xdotool` 注入）：日志 `OpenGL renderer initialised`、`peek:` → `media loaded`（72 ms）、`video size: 640x360`；窗口标题 `w_big.avi - 预览`、客户端 640×360 居中于 1280×800（xwininfo 左上 320,220）；`Right` → `x_tone.wav`（`play index 1`）→ `Left` → `w_big.avi`（`play index 0`）→ `Escape` → `peek closed` + `closing window…`，退出码 0；默认关闭状态下未创建 `~/.config/glintova`；`--agent` 在 Linux 报错并以退出码 2 退出 |
| 打包 | Windows：`dist/glintova-win-x64`（`glintova.exe` 0.5.0 1,385.5 KB + `libmpv-2.dll` + README/LICENSE/`glintova.cmd`）与 `glintova-win-x64.zip`（约 50.1 MB）；Linux：`dist/glintova-linux-x64.tar.gz`（约 1.55 MB，含 `glintova`/`README.md`/`LICENSE`，不捆绑 libmpv，运行时 `apt install libmpv2`） |

> 说明：实现细节与排查记录（COM `IShellBrowser` 需经 `IServiceProvider::QueryService(SID_STopLevelBrowser)` 获取、winit 无边框窗口的非客户区几何验证方式、钩子线程/消息泵分离等）见 [`docs/analysis.md`](docs/analysis.md) 第 21 节。

### v0.5.1 界面比例调整：图标收小加粗、文字放大加粗（2026-12-23）

| 项目 | 结果 |
|---|---|
| 反馈 | 用户指出图标偏大、文字偏小，两者大小不协调，且不够直观，希望图标与文字都加粗 |
| 文字（`overlay.rs`） | 侧栏计数 12 → 12.5 并加粗；行名 14 → **15 粗体**（不再只有当前项加粗）、时长 12 → 13 粗体；空状态提示 14/12 → 15/12.5 粗体并提亮；底部时间读数 13 → **14 粗体**（不透明度提高，`TIME_W` 50 → 58 防 `h:mm:ss` 溢出）、倍速 14 → 15 粗体、进度悬停气泡 12.5 → 13 粗体（气泡高度 28 → 30）、toast 14 → 15 粗体（兜底高度 38 → 40）；设置面板标题 16 → 18 粗体、快捷键提示 12 → 12.5 粗体提亮、行标签 15 → **16 粗体**（全部行）、取值 14 → **15 粗体**（含滑块行）；空窗口欢迎提示副行 15/13 → 16/14 粗体 |
| 图标（`overlay.rs`） | 全部矢量图标按约 0.86 的比例收小并加粗笔画：设置/列表/历史/循环/音量/全屏/侧栏 ＋↻↕🗑/胶片/音符/均衡器；播放/暂停/上一首/下一首改为相对尺寸（s = 10.0 / 9.9 / 8.2，笔画略加粗）；暂停双竖条、上一首/下一首竖条加宽；侧栏表头与列表类型图标不透明度上调（`3A` → `22`、`5A` → `30`）以更清晰 |
| 排版度量 | `text_width` 的 ASCII 估算系数按粗体上调（大写 0.62 → 0.64，其余 0.55 → 0.58），避免粗体文件名截断溢出；侧栏计数起点对齐新标题宽度；设置行滑块左侧为 15 号粗体取值多留 4 px |
| 验证 | Windows：clippy 双目标 0 警告、25 项单测通过、release `glintova 0.5.1`；`v05.ps1` 82/82、`hook.ps1` 12/12、`test_focus.ps1` 20/20、`subs.ps1` 11/11、`subdlg.ps1` 8/8 全部 PASS；新旧界面截图对比（主窗口/最近播放/设置面板/预览窗），布局无重叠、无误截断。测试脚本侧顺带把 `test_focus.ps1`/`subs.ps1` 的窗口聚焦助手也统一为 `AttachThreadInput` 重试版（与 `subdlg.ps1`/`v05.ps1` 一致，避免前台锁导致的假失败，非产品问题） |
| Linux / 打包 | Ubuntu 24.04.5 VM 重建：clippy / 25 项单测 / release `glintova 0.5.1` / `package-linux.sh` 通过，`--peek` Xorg 冒烟通过；`dist/glintova-win-x64(.zip)` 与 `dist/glintova-linux-x64.tar.gz` 均以 0.5.1 重新打包（README 同步） |

### v0.5.2 LOGO 与图标（2026-12-23）

| 项目 | 结果 |
|---|---|
| 素材 | 原始 LOGO（1536×1536，公开仓库不随附）当时入库 `assets/logo-source.png`；新增 `scripts/make-icon.ps1`（System.Drawing 高质量双三次缩放，白底）生成 `assets/logo.png`（512×512，README 引用）、`assets/icon-256.png`、`assets/icon-128.png`（二进制内嵌窗口图标）与 `assets/glintova.ico`（145,552 字节，7 个尺寸 256/128/64/48/32/24/16，PNG 压缩帧） |
| Exe 资源（Windows） | 新增 `crates/glintova-app/build.rs`：仅在 `target_os=windows` + `msvc` 下运行，定位 `rc.exe`（`RC` 环境变量 → `where rc.exe` → 最新 Windows Kits 10 SDK），在 `OUT_DIR` 生成 `.rc`（`1 ICON` 指向 `assets/glintova.ico` + `VERSIONINFO`：FileDescription / ProductName / FileVersion 0.5.2）并用 `rc.exe` 编译为 `.res`，通过 `cargo:rustc-link-arg-bins` 链接进 exe；找不到 `rc.exe` 时仅告警不阻断构建。实测 `ExtractAssociatedIcon` 32×32 取到 LOGO，`VersionInfo` 显示 `0.5.2 / Glintova / Glintova - instant offline media preview player` |
| 运行时窗口图标 | `painter/mod.rs`：`app_icon()` 用 `png` crate 解码 `include_bytes!("../../../../assets/icon-128.png")` 为 RGBA → `winit::window::Icon::from_rgba` → `WindowAttributes::with_window_icon`（D3D11 与 OpenGL 两条路径共用 `window_attributes`）；新增单测 `embedded_app_icon_decodes`。Windows 实测 `WM_GETICON(ICON_SMALL)` 非零（标题栏可见 LOGO），大图标由系统回退到 exe 内嵌资源（任务栏 / 资源管理器显示同一 LOGO）；Linux X11 实测 `_NET_WM_ICON` 为 128×128 |
| 托盘图标 | `agent.rs`：`LoadImageW(GetModuleHandleW(None), MAKEINTRESOURCE(1), IMAGE_ICON, 32, 32, LR_DEFAULTCOLOR)` 从自身 exe 资源加载 LOGO，失败才回退 `IDI_APPLICATION`；日志 `agent: tray icon added (embedded icon)` |
| 空状态欢迎画面 | `overlay.rs` 新增 `draw_brand_mark`：用 ASS 矢量绘制重绘 LOGO（蓝色 `ACCENT` 圆角气泡 + 左下尾巴 + 顶部白色光泽 + 白色圆角播放三角 + 投影），置于标题「Glintova 万能播放」正上方（`vr/2, h*0.42 - 92`，尺寸 92）。`app.rs` 新增 `idle_vo`：空状态（`current == None`）时发送 `force-window=yes`，让 mpv 建立空闲视频输出承载 `osd-overlay`（日志 `empty state: idle video output enabled`）——此前空窗口只有黑底，欢迎文字与 LOGO 都无法显示 |
| 打包 | `scripts/package-windows.ps1` 与 `scripts/package-linux.sh` 额外复制 `assets/logo.png` 到发布目录 `assets/`（README 相对路径图片可解析）；exe 图标已编译进二进制无需附带 ico。产物：`dist/glintova-win-x64.zip`（约 50.8 MB，含 `assets/logo.png`）、`dist/glintova-linux-x64.tar.gz`（约 1.93 MB，含 `assets/logo.png`） |
| 验证（Windows） | clippy 双目标 0 警告；单测 26 项通过（9 + 17）；release `glintova 0.5.2`（1,713,152 字节，较 v0.5.1 +295 KB：ico 资源 145 KB + png 解码）；新增 `logo-shots.ps1` 8/8（exe 图标、窗口小图标、空状态显示 LOGO、代理托盘/钩子/退出，日志确认 `embedded icon`）；回归 `v05.ps1` 82/82、`hook.ps1` 12/12；实拍截图确认空状态标志居中、标题栏与列表界面无回归 |
| 验证（Linux） | Ubuntu 24.04.5 VM：clippy 0 警告、26 项单测通过、release `glintova 0.5.2`（3,832,136 字节）、`package-linux.sh` 产出含 `assets/logo.png` 的 tar 包；`--peek` Xorg 冒烟通过；X11 窗口 `_NET_WM_ICON` 128×128 已设置，空状态日志出现 `empty state: idle video output enabled`（libmpv 0.37 空闲时不创建 VO，黑底欢迎画面临界未出图，见「已知限制」） |

### v0.5.3 控制栏间距 + 透明背景 LOGO + 主界面标志加粗（2026-12-23）

| 项目 | 结果 |
|---|---|
| 控制栏纵向布局 | 用户反馈进度条与控制键叠在一起。`overlay.rs`：`BAR_H` 78 → **88**；控制键中心由 `h - 36` 改为 `h - BAR_H + 60`（= `h - 28`），图标行整体下移 8 px；进度条/时间行保持在条顶下 24 px。两行视觉间距由约 1 px 增至 12–19 px（图标上沿距时间文字底约 19 px，悬停高亮框距进度条约 10 px），控制栏下方留白 11 px。音量悬停滑条随 `BAR_H` 自动上移到条顶上方 8 px（940×360 下弹窗 y=232、滑条中线 y=248） |
| LOGO 透明背景 | `scripts/make-icon.ps1` 内置 C# 抠底：从四边 BFS 泛洪白底/浅灰投影（到白色距离 < 0.27），并保护青色玻璃高光（`g > r+20 && b-g <= 8 && g > 180`）不被泛洪；边界 2 px 带按 `min(1, d/0.42)` 计算柔和 alpha 并反预乘颜色；GDI+ 缩放改用透明底 + `SourceCopy`。重新生成 `logo.png`（231,888 字节）、`icon-256.png`（65,350）、`icon-128.png`（18,543）、`glintova.ico`（95,973 字节，7 档）；exe 图标资源与窗口/托盘图标随之透明（实测 `ExtractAssociatedIcon` 32×32 角像素 alpha=0） |
| 主界面 LOGO 加粗 | `overlay.rs::draw_brand_mark`：空状态标志尺寸 92 → 100，整体上移 4 px 保持与标题间距；白色播放三角由 `(-12,-19)/(+16,0)/(-12,+19)` 扩至 `(-15,-23)/(+21,0)/(-15,+23)`，顶点圆角 3.6 → 4.6；气泡尾巴加宽加长（顶点 `(-44,+14)/(-40,+54)/(-6,+42)`，尾尖圆角 4.0） |
| 验证（Windows） | clippy 双目标 0 警告；26 项单测通过；release `glintova 0.5.3`（1,654,784 字节，ico 变小使 exe 减 58 KB）；`VersionInfo 0.5.3`、exe 图标透明角 alpha=0；实拍主窗口/设置/预览/空状态截图确认控制键与进度条分离、主界面标志更粗；`logo-shots.ps1` 8/8、`test_focus.ps1` 20/20（音量悬停/拖动坐标按新布局更新、首次运行被外部抢焦点后重跑通过）、`v05.ps1` 82/82、`hook.ps1` 12/12 |
| 验证（Linux）与打包 | Ubuntu 24.04.5 VM 重建：clippy 0 警告、26 项单测通过、release `glintova 0.5.3`、`package-linux.sh` 与 Xorg `--peek` 冒烟通过；`dist/glintova-win-x64.zip` 与 `dist/glintova-linux-x64.tar.gz` 以 0.5.3 重新打包（含透明 `assets/logo.png`，README 同步） |

### v0.5.4 LOGO 再放大 2 倍 + 时钟收起侧栏 + 无损原画截图（2026-12-23）

| 项目 | 结果 |
|---|---|
| LOGO 放大 | **任务栏 / 标题栏图标**：`make-icon.ps1` 新增 `LogoCut.TightSquare`——按 alpha>12 求标志包围盒，不缩放内容地裁剪成正方形（四周留 2% 边距），标志占图标面积由约 70% 提至约 96%（实测 `icon-128.png` 不透明区域 124×120 / 128，exe 32 px 图标 32×30）；重新生成 `logo.png`（427,596 B）、`icon-256.png`（120,840）、`icon-128.png`（34,303）、`glintova.ico`（176,643 B）。**主界面空状态矢量标志**：`overlay.rs` 改为按可用高度自适应 `logo_size = ((h*0.42 - 45) / 0.96).clamp(72, 200)`，常规窗口（1280×720 等）为 2 倍 **200 px**（原 100），仅在 360 px 级矮窗时自动缩到约 110 px 以免顶出窗口；位置 `mark_cy = title_y - 0.58*size - 35` 保持与标题约 20 px 间距 |
| 时钟按钮关闭隐藏侧栏 | `app.rs` 新增 `toggle_history_sidebar`（控制栏时钟 `Hit::HistoryToggle` 调用）：最近播放视图已显示时再点时钟 → `sidebar_visible=false, history_view=false`，日志 `sidebar view: hidden`，`video-margin-ratio-right` 归零使画面铺满主窗口（仅保留主界面）；未显示时点时钟 → 打开最近播放视图并显示侧栏（日志 `sidebar view: history`）。`R` 键仍为播放列表 / 最近播放互切；`L` 与列表按钮行为不变 |
| 截图功能 | 控制栏时钟右侧新增相机按钮（`Hit::Screenshot`，`icon_camera` 描边相机：取景凸台 + 圆角机身框 + 镜头环 + 中心点），`on_mouse_press` 调用 `take_screenshot`：仅在点击时向 mpv 发 `screenshot-to-file <媒体同目录>/<原名>_screenshot_N.png video`（自动递增避免覆盖），`player.rs` 选项 `screenshot-format=png`、`screenshot-high-bit-depth=yes`（10-bit 源保留 16-bit PNG）；`UserEvent::ScreenshotSaved` 由轻量看门线程（最多 40×75 ms 检查文件出现且非空）回报，成功 toast「截图已保存：文件名」并记日志 `screenshot saved: <path> (<n> bytes)`，失败 toast「截图失败」；无画面（音频 / 未出帧）时直接 toast「当前没有画面可截图」。平时播放不产生任何额外工作 |
| 验证（Windows） | clippy 双目标 0 警告；26 项单测通过；release `glintova 0.5.4`（1,765,376 字节，ico 变大 +111 KB）；新增 `v054.ps1` 21/21：图标填满画布（124×120、exe 32×30、角透明）、时钟开→关→右侧点击命中原画面触发暂停（证明侧栏确实隐藏）→再点重开、截图生成 `w_big_screenshot_1/2.png` 且 **640×360 = 视频原始分辨率**、音频文件点击截图不生成文件；`logo-shots.ps1` 8/8（空状态 200 px LOGO 实拍确认）；回归 `test_focus.ps1` 20/20、`v05.ps1` 82/82、`hook.ps1` 12/12 |
| 验证（Linux）与打包 | Ubuntu 24.04.5 VM：clippy 0 警告、26 项单测通过、release `glintova 0.5.4`（3,849,448 字节）；Xorg 会话 xdotool 实测点击相机按钮生成 `/tmp/shotmedia/w_big_screenshot_1.png`（日志 `screenshot saved`）、点击时钟 `sidebar view: history` → `sidebar view: hidden`；`package-linux.sh` 与 `--peek` 冒烟通过；`dist/glintova-win-x64.zip` 与 `dist/glintova-linux-x64.tar.gz` 以 0.5.4 重新打包（README 同步） |
| Windows 安装包 | 新增 `scripts/installer.iss` + `scripts/package-installer.ps1`（Inno Setup 6.7.3 `ISCC.exe`，LZMA2/最大压缩，版本文本取自 Cargo.toml）：`dist/Glintova-Setup-0.5.4-x64.exe`（约 38 MB），Setup 图标为透明 LOGO、`FileVersion 0.5.4.0`；包含 glintova.exe + libmpv-2.dll + LICENSE + README.md + assets/logo.png，开始菜单（Glintova + Uninstall Glintova）、可选桌面快捷方式、安装后启动勾选项、控制面板卸载。静默安装/校验/静默卸载实测通过（解压 6 个文件、exe 版本 0.5.4、快捷方式创建、卸载后目录与开始菜单项均已移除）；未签名，他机首次运行可能触发 SmartScreen 提示 |

### v0.5.5 图片预览（PSD / 动态 GIF）+ 音频可视化 + LOGO 导入菜单 + 默认播放器 + 截图目录 + 矢量 LOGO（2026-12-23）

| 项目 | 结果 |
|---|---|
| 矢量 LOGO | `scripts/make-icon.ps1` 重写为 GDI+ 矢量绘制（1024 透明画布：圆角气泡 + 贝塞尔尾巴、4 段蓝→青渐变、裁剪到气泡内的辉光/高光、内描边、圆角播放三角 + 投影），缩小生成 `logo.png` 96,288 B、`icon-256.png` 38,671 B、`icon-128.png` 14,836 B、`glintova.ico` 66,780 B（7 个 PNG 帧）；彻底消除位图抠图白边/毛边；`build.rs` 重新编译进 exe；空状态欢迎 LOGO 与左上角按钮均为矢量重绘（边缘清晰）；README/安装器/发布包同步新图标 |
| 图片预览 + PSD + GIF | `MEDIA_EXTS` 加入 26 种图片扩展名（`IMAGE_EXTS`），`is_media_path` / 扫描 / 拖放 / 预览 / 导入对话框全部接受图片；`image-display-duration=inf`（可选选项）使静态图常驻不翻页；侧栏图片图标 + 「图片」标签；图片跳过时长探测；`on_eof` 对动态 GIF 在循环模式自动重播自身。PSD 主路径 mpv/FFmpeg 原生（Windows mpv 0.41 与 Ubuntu libmpv 0.37 实测均直接识别 `psd 480x300`）；失败时 `UserEvent::EndFile(ERROR)` 触发 `convert_psd_to_png`（`psd` crate 0.3.5 解码合成图 + `png` 编码临时 PNG）回退一次并清理临时文件；显式 PSB/多图层不支持 |
| 音频可视化 | `PlayerEvent::FileLoaded` 携带 `has_video` 与 `visualizer`（泵线程读取 `audio-visualizer` 属性探测原生频谱，两端实测均不存在 → 日志 `mpv has no spectrum visualizer, using overlay equalizer`）；`overlay.rs` 新增 `draw_audio_scene`：渐变背景 + 玻璃封面卡片 + 标题/格式 + 44 根对称均衡器柱（`time_pos` 驱动，暂停冻结；720×270 紧凑布局不重叠；HUD 隐藏时仍保留场景并加大柱区）；`refresh_hud` 对播放中的场景推送节流 55 ms（~18 fps），避免 `osd-overlay` 完成 → 事件泵采样 → 再推送的 ~250 Hz 反馈洪泛（首版实测导致画面滞后约 2.5 s，节流后 0.17 s 内即显示）；实测单核约 17%（优化前 27%，去掉背景大模糊与柱体模糊层）；视频播放路径零改动 |
| LOGO 导入菜单 + 欢迎空窗 | `Hit::BrandLogo / EmptyLogo / ImportFile / ImportFolder / MenuBlank`；`brand_button_rect` (10,10,58,58) 左上角按钮（仅 HUD 可见且非空），空状态大 LOGO 共用 `empty_logo_geom` 命中与绘制；毛玻璃菜单 232×96 两行（文档 / 文件夹矢量图标），`Esc` / 菜单外点击关闭；`pick_and_add_folder` → `rfd` 文件夹选择 → `UserEvent::FolderPicked` → `scan_media_dir` → `add_files`（追加、切播放列表视图、展开侧栏、空闲即播首项、空文件夹 toast）；`pick_and_add` 改为带图片过滤的「导入媒体文件」；`resumed()` 无参数时不再弹选择框（保留欢迎空窗），`agent_open(None)` 同样不再弹框；移除 `pick_media_file`；窗口适配最小宽度 720 px 保证小视频（如 320×240）也留出侧栏 |
| 截图目录 + 设为默认播放器 | `store.rs` `Prefs` 新增 `screenshot_dir: String`（`screenshot_dir=` 读写）、`default_screenshot_dir()`（Windows `%USERPROFILE%\Pictures\Glintova`；Linux `$XDG_PICTURES_DIR`/`~/Pictures/Glintova`）、`resolve_screenshot_dir()`；`take_screenshot` 先 `create_dir_all` 再写入解析后的目录；设置行「截图保存位置」显示左截断路径，点击 `rfd` 文件夹选择（`UserEvent::ScreenshotDirPicked` → 保存偏好 + toast）。`assoc.rs`（仅 Windows，新增 `Win32_System_Registry` / `Win32_System_Threading` / `Win32_Security` feature）：注册 65 个扩展名的 `OpenWithProgids`、`Glintova.Media` ProgID（图标 + `\"exe\" \"%1\"`）、`Applications\glintova.exe`（`SupportedTypes`）、`Capabilities\FileAssociations`、`RegisteredApplications`，再 `cmd /C start "" ms-settings:defaultapps` 打开系统默认应用页；设置行「设为默认播放器」仅 Windows；`installer.iss` 新增 65 条 `[Registry]` 卸载清理 + 主键/值清理 |
| 常驻代理空闲内存 | `agent.rs` 新增 `trim_working_set()`（`SetProcessWorkingSetSize(GetCurrentProcess(), MAX, MAX)`）与 `trim_working_set_later(tag)`（延迟 600 ms 线程，等 `stop` 异步释放解码缓冲）；代理就绪、`close_peek`、`go_resident` 后各调度一次并记日志 `working set trimmed (ok)`；实测空闲工作集 4.1–4.3 MB（预览播放中 77.7 MB） |
| 验证（Windows） | clippy 双目标 0 警告；31 项单测通过（app 14 + core 17，新增 store 截图目录、overlay 导入菜单/空状态命中/音频场景、app 图片扩展名与 PSD 回退转 PNG）；release `glintova 0.5.5`（1,878,528 字节，较 0.5.4 +113 KB：`psd` crate 等）；`v055-ui.ps1` 79/79（无参数启动无弹框/单窗口、空状态 LOGO 悬停与菜单、文件夹对话框真实导入空状态开播、普通窗口左上 LOGO 菜单导入文件并追加播放、JPEG 原像素校验与静止不翻页、PSD 渐变/圆盘校验、GIF 逐帧变化 + 自循环不跳转、音频可视化动画/暂停冻结/恢复、HUD 隐藏仍显示、默认 `Pictures\Glintova` 截图、设置面板切换自定义截图目录后截图落入新目录且不再写媒体目录、设为默认播放器日志 + 注册表逐项校验 + 系统设置窗口出现 + 清理）；`v055-agent.ps1` 15/15（空闲/播放/再空闲工作集对比与日志）；回归 `v05.ps1` 82/82、`test_focus.ps1` 20/20（小视频适配改为 720×270）、`hook.ps1` 12/12、`logo-shots.ps1` 8/8 |
| 验证（Linux）与打包 | Ubuntu 24.04.5 VM（GNOME 46 Xorg）：clippy 0 警告、31 项单测通过、release `glintova 0.5.5`（4,018,856 字节）、`scripts/package-linux.sh` 通过；`linux-v055-smoke.sh` 实测：无参数空窗无弹框并启用空闲 VO、音频回退自绘可视化（VBox 截屏确认场景/侧栏/控制栏渲染正常）、PSD 原生解码 `psd 480x300`、GIF 动画并连续 `animated GIF replays` 未跳转、JPEG 1280×800 适配、左上 LOGO 点击 `import menu: open` / `Esc` `import menu: closed`、默认截图落入 `~/Pictures/Glintova/w_big_screenshot_1.png`、`settings.conf` 指定 `screenshot_dir=/tmp/gshots` 后截图落入该目录且媒体目录保持干净；媒体、发布包与 Windows zip 同步 0.5.5 README |
| Windows 安装包 | `scripts/package-installer.ps1` 重新生成 `dist/Glintova-Setup-0.5.5-x64.exe`（约 39 MB，`FileVersion 0.5.5.0`）：新矢量图标、新 README、`[Registry]` 卸载清理；静默安装/校验/静默卸载通过（`unins000.exe` 会移除默认播放器注册表项）；README 三端产物 md5 一致 |

### v0.5.6 新 LOGO：现代扁平蓝→青渐变圆角方块（2026-12-23）

| 项目 | 结果 |
|---|---|
| 设计选型 | v0.5.5 的光泽气泡矢量重绘未采用（小尺寸偏复杂，初版用户反馈“LOGO 设计不好”）。新做 3 个候选并各出浅色/深色底 + 16–128px 缩略联系表：**A** 光泽气泡（还原初版，贝塞尔尾巴 + 玻璃高光）、**B** 现代扁平蓝→青渐变超椭圆方块 + 圆角白色播放三角、**C** 深空蓝方块 + 发光渐变播放三角 + 右上四角星芒；最终选定 **B** |
| 最终图形与生成 | `scripts/make-icon.ps1` 重写为 B 的纯矢量绘制（1024 透明画布）：超椭圆 `Superellipse(512,512,470,470,n=4.4)`（占画布 92%）；5 段线性渐变 `#467CFF → #2A8AFF → #1CB0FC → #22D4EC → #46E8CA`；裁剪到方块内的 3 个 `PathGradientBrush` 柔光（左上白、右下青、左下深蓝）+ 白色细描边；白色圆角播放三角用三次贝塞尔逐角切角（`RoundPoly`，切距 76，三顶点 (389,335)/(389,689)/(732,512) 光学居中）+ 分层圆角描边软投影。**GDI+ 坑**：斜向 `LinearGradientBrush` 在渐变轴外默认 `Tile` 回卷，方块左上角出现青色月牙/接缝；主渐变端点移到画布外并设 `WrapMode.TileFlipXY`，柔光改 `PathGradientBrush`（裁剪内填充）后干净无接缝。产物：`logo.png` 170,739 B、`icon-256.png` 65,164 B、`icon-128.png` 25,647 B、`glintova.ico` 111,815 B（7 个 PNG 帧）；exe 32px 图标包围盒 30×30、角 alpha=0、中心为白色播放三角 |
| 应用内矢量同步 | `overlay.rs::draw_brand_mark` 重写为同款扁平方块：`TILE_BLUE #1CB0FC` 底 + `TILE_CYAN #46E8CA` 右下柔光 + 左上白色高光 + 同比例圆角播放三角（新增 `rounded_tri_points`：三次贝塞尔切角每角采样 7 点；新增 `poly_blur` 给投影加 `\blur`）；空状态几何按正方形重算：`size = ((title_y-56)/0.92).clamp(64,200)`（720p 仍为 200）、`mark_cy = title_y - 0.46*size - 46`、命中框 `±0.51*size`；左上角按钮（46 px）与音频封面卡片同用该标志；移除旧气泡尾巴/顶点圆球绘制 |
| 验证（Windows） | clippy 双目标 0 警告；31 项单测通过；release `glintova 0.5.6`（1,937,920 字节）；新增 `logo-v3-shots.ps1` 实拍资产联系表（白/深底 + 16–128 px）、空状态欢迎、视频左上角按钮、音频封面卡片，目检边缘干净、无接缝、小尺寸可辨；`v055-ui.ps1` 79/79（空状态 LOGO 坐标按新几何更新，其余 8 项功能全回归）、`logo-shots.ps1` 8/8（exe 图标 / 窗口小图标 / 托盘 / 钩子 / 退出） |
| 验证（Linux）与打包 | Ubuntu 24.04.5 VM：clippy 0 警告、31 项单测通过、release `glintova 0.5.6`（4,031,576 字节）、`scripts/package-linux.sh`；Windows `package-windows.ps1 -Zip` 与 `package-installer.ps1` 重新生成 `dist/Glintova-Setup-0.5.6-x64.exe`（`FileVersion 0.5.6.0`，含新矢量图标与 `[Registry]` 卸载清理），`test-installer-055.ps1`（版本号改 0.5.6）静默安装→exe `--version` / VersionInfo / README+LOGO md5 / 快捷方式 / 模拟注册表项→静默卸载全部 25/25 通过；zip、Linux tar、安装包内 README md5 与仓库一致；旧 0.5.5 安装包已移除 |

### v0.5.7 音轨选择 + 空格预览增强（拖动 / 跟随切换 / 钩子修复）+ 全屏隐侧栏 + 标题栏打开菜单 + 欢迎页「打开」+ 固定窗口尺寸 + RAW A 联调（2026-12-23）

| 项目 | 结果 |
|---|---|
| 编译 / 单测（按要求仅 Windows） | `cargo clippy --workspace --all-targets -- -D warnings` 0 警告；`cargo test --workspace` **39 项通过**（app 22 + core 17，含 RAW 提取 4 项、i18n 与音轨/空状态命中/固定窗口相关测试）；release `glintova 0.5.7`（约 1.92 MB）；Windows 已打包 `dist/Glintova-Setup-0.5.7-x64.exe` 与 `dist/glintova-win-x64.zip`；**未做 Linux 交叉编译/虚拟机验证，Linux tar 仍为 v0.5.6** |
| 音轨 | 真实双音轨 MKV（ffmpeg 合成：中文配音 chi + 日语原声 jpn）：日志 `audio tracks: 1/2 · 中文配音 · mono`；按 `A` → `audio track -> 2/2` + `audio tracks: 2/2`；设置面板第 9 行「音轨」点击再循环回 1/2；单轨 WAV 显示 `1/1 · 音轨 1 · mono`；13 行设置面板完整显示（含 音轨 / 播放历史 / 空格快速预览 / 截图保存位置 / 设为默认播放器），截图目检通过 |
| RAW A 联调 | 合成 NEF（TIFF IFD0 Compression=6 + 真实 1200×800 JPEG，Orientation=6）：`opening ... (raw embedded preview)` → `raw preview: ... (orientation 6 -> rotate 90 deg)` → `media loaded`；截图确认预览已旋转显示、侧栏图片图标 +「图片」、窗口保持 1280×720；`raw.rs` 4 个单测全部通过 |
| 拖动 / 固定尺寸 / 全屏 | 640×360 小视频、1280×800 JPEG、RAW 均保持 1280×720；`--peek` 固定 800×450；预览窗按住画面拖 (140,90) 实测窗口位移 (126,81) 且未触发暂停，单击仍暂停/恢复，Enter 转正 1280×720；全屏 1920×1080 时右侧点击命中视频（暂停，无侧栏），退出恢复 1280×720 且列表行可点 |
| 标题栏 / 空状态 | 点击画面 (39,37) 触发暂停（确认窗口内无 LOGO 按钮）；标题栏图标 → 菜单「打开文件…」→ 文件对话框导入 multi_audio.mkv 追加第 5 项并可播放；标题文字 → 菜单「打开文件夹…」→ 导入 5 个图片（`import folder: 5 files from`）；无参数空窗截图仅有大 LOGO +「Glintova 万能播放」+「打开」按钮，悬停/点击弹出两行菜单并打开「打开文件」对话框，Esc 关闭；点击大 LOGO 无反应 |
| 空格钩子 / 跟随 | 新 `v057-agent.ps1` **27/27** + 回归 `hook.ps1` 12/12：资源管理器选中 w_big.avi 按空格弹出预览；预览窗（先移到一旁）打开时点击 x_tone.wav → `peek follow:` 并切到音频自动播放，资源管理器保持前台；点击 y_small.avi 继续跟随；资源管理器按空格立即关闭；不点击直接再按空格立即重新打开；选中非媒体 txt 按空格不触发预览也不吞键，再选回媒体恢复正常；关闭代理退出 0 |
| 内存与其它回归 | `v055-agent.ps1` 14/14：代理空闲工作集 4.2 MB（播放 77.7 MB，预览关闭后 5.3 MB；选中项监视线程常驻但占用可忽略）；`logo-shots.ps1` 8/8；`v057-settings.ps1` 7/7（新索引行 11「截图保存位置」弹出文件夹对话框、行 12「设为默认播放器」注册表写入并清理） |
| 界面语言（v0.5.7） | 新增 `i18n.rs` 与 39 项单测（app 22 + core 17）；`v057-lang.ps1` **12/12**：默认跟随系统（本机 zh-CN）`--help` 输出中文、`language=en` 时输出英文；`language=en` 启动截图确认侧栏/设置面板全英文（Playlist / 4 items / Settings 14 行含 Language=English）；点击 Language 行 System→zh 即时切回中文（日志 `language: system`、`settings.conf` 不写 language 键）→ zh→en 循环与持久化校验通过；截图 `out-1223-v057-lang/lang1_main_en.png`、`lang2_settings_en.png`、`lang3_settings_back_zh.png` 目检排版正常 |
| 打包（Windows，v0.5.7） | `scripts\package-installer.ps1` → `dist/Glintova-Setup-0.5.7-x64.exe`（Inno Setup 6，VersionInfo `0.5.7.0`）；`scripts\package-windows.ps1 -Zip` → `dist/glintova-win-x64.zip`（glintova.exe + libmpv-2.dll + LICENSE + README + assets\logo.png + glintova.cmd，exe `--version` = `glintova 0.5.7`）；`test-installer-057.ps1` 静默安装→版本/README/LOGO 校验→模拟注册表项→静默卸载清理全部通过 |

### v0.5.8 空格预览强制常驻 + 竖向音量条 + 欢迎页垂直居中（2026-12-23）

针对本机安装测试反馈的三个问题（欢迎页内容偏上、音量条横向、默认空格预览从未生效）：

| 项目 | 结果 |
|---|---|
| 空格预览强制常驻 | **根因**：旧版把空格预览做成默认关闭的可选开关（`space_preview=0`），安装程序既不写开机自启项也不启动代理，资源管理器里的空格从未被拦截。现改为**强制常驻**：`agent::ensure_always_on` 在每次普通启动时重写 HKCU `Run\GlintovaQuickPreview` = `"<当前 exe>" --agent`（升级/移动目录自愈）、用 `PING` 探测代理、不在线则后台拉起；代理自身启动不再派生任何辅助进程（实测代理启动时同步调用 `reg.exe` 会让之后弹出的预览窗无法抢到前台）；`settings.conf` 不再读写 `space_preview`（旧 `space_preview=0` 被忽略），设置面板该行固定显示「已开启（常驻）」且点击可重新确保代理；新增内部参数 `--quit-agent` 供卸载程序先停代理再删文件；安装程序 `[Run]` 安装完成即以原用户身份启动 `--agent`、`[UninstallRun]` 调 `--quit-agent`、卸载清理 Run 值；托盘右键改为「退出后台预览代理」（下次启动自恢复） |
| 竖向音量条 | 扬声器悬停弹出改为**竖向滑条**（48×168 圆角卡片，位于扬声器按钮正上方并轻微重叠以保证鼠标上移不断触）；轨道自下而上 0–200%，点击/按住拖动映射 y 坐标（`volume_fraction(w,h,sidebar,y)`），蓝色进度自底向上填充、圆形滑块跟随；测试：点轨道顶部（y=532）→ `volume: 193`，点底部（y=655）→ `volume: 12`，自 y=600 向上拖到 y=550 → `volume: 166` 且拖动过程连续上报 |
| 欢迎页垂直居中 | `empty_layout` 把「LOGO + 标题 + 打开按钮」作为整体在窗口中垂直居中（1280×720 下 LOGO 200 px 中心 y=301、标题 y=439、按钮 y=473..519，整组中心 y=360）；截图像素包围盒实测内容行 210..518、中心 364（窗口中心 360）；「打开」按钮点击/悬停/菜单几何随 `open_button_rect` 自动更新 |
| 验证（Windows） | clippy 0 警告；**40 项单测**（app 23 + core 17，新增欢迎页居中测试、竖向音量命中测试）；release `glintova 0.5.8`；新 `v058-ui.ps1` 19/19、`v058-space.ps1` 25/25（旧版 `space_preview=0` 下普通启动即拉起代理、写自启项、IPC 在线、关主窗后代理存活、资源管理器空格弹出预览并取得前台、Esc 关闭回常驻、再按空格立即重开、`--quit-agent` 停止代理、再次启动自愈）；回归 `v057.ps1` 66/66、`v057-agent.ps1` 27/27、`v055-agent.ps1` 14/14（空闲 9.1 MB / 播放 79.7 MB / 关后 9.5 MB）、`v057-settings.ps1` 7/7、`v057-lang.ps1` 12/12、`hook.ps1` 12/12 |
| 打包（Windows，v0.5.8） | `scripts\package-installer.ps1` → `dist/Glintova-Setup-0.5.8-x64.exe`（Inno Setup 6，VersionInfo `0.5.8.0`，安装后自动启动常驻代理、卸载自动停止并清理 Run 项）；`scripts\package-windows.ps1 -Zip` → `dist/glintova-win-x64.zip`；`test-installer-058.ps1` **31/31**：静默安装→版本/README/LOGO 校验→安装后 Run 自启值与常驻代理已在运行→模拟注册表项→静默卸载（自动停止代理、目录/快捷方式/含 Run 项在内的注册表全部清理） |
| Linux 验证与打包（v0.5.8） | Ubuntu 24.04.5 LTS（VirtualBox，GNOME 46 Xorg，libmpv 0.37，Mesa llvmpipe）：`cargo clippy --workspace --all-targets -- -D warnings` 0 警告（修正 `follow_peek_selection` 在非 Windows 下的 dead_code）；**40 项单测**通过；release `glintova 0.5.8`（4,102,744 字节）；`linux-v058-smoke.sh` **34/34**：i18n（`LANG=zh_CN` / `en_US` 帮助、`language=en` 覆盖环境）、`--agent`/`--quit-agent` 退出码 2、空状态启动无对话框、`--peek` 固定 800×450 且 Esc 退出码 0、主窗固定高度 720（本 VM 1280×800 屏 + 左侧 Dock 工作区 1214×768，窗口管理器把宽度限制为 1214）、竖向音量（点顶 → `volume: 193`、点底 → `12`、向上拖 → `166` 连续上报）、双音轨 MKV `A` 键 1/2→2/2→1/2、合成 NEF RAW 预览（orientation 6 → rotate 90）、JPG/PSD/GIF、全屏隐藏侧栏（右半画面点击暂停）与退出恢复 1214×720、设置面板语言切换（`language: zh` → `en` 并写入配置）。**Linux 修复**：GNOME X11 退出全屏后窗口被置为最大化（高度 731），现记录全屏前尺寸，退出后 ~140 ms 取消最大化并重新请求原尺寸（连续两次切换均恢复 1214×720）；`dist/glintova-linux-x64.tar.gz` 由 guest 内 `scripts/package-linux.sh` 重打，README md5 与仓库一致 |

> 调试提示：`--log <文件>` 记录引擎日志；`GLINTOVA_MPV_LOG="all=v"` + `GLINTOVA_MPV_LOG_LEVEL=v` 可看 verbose 级别的硬解/渲染细节。

## 已知限制与路线图

- **v0.5（当前，v0.5.8）**：在 v0.4.1（Windows + Ubuntu 24.04/26.04）基础上新增 **最近播放**（默认关，开启后本地记录最近 50 条，侧栏 `R` 切换，关闭即清空）、**Quick Look 式预览窗口**（`--peek`：无边框，空格/Esc 关闭并释放文件，Enter 转正式窗口，←/→ 切歌）、**常驻热引擎 + Windows 资源管理器空格快速预览**（`--agent`：托盘 + 全局空格钩子 + Shell COM 选中项 + 回环 IPC `127.0.0.1:47823` 单实例转发；v0.5.8 起强制常驻，安装即启动并写自启）；v0.5.1 统一界面排版（图标收小约 14% 并加粗笔画、文字放大 1–2 px 且全面粗体）；v0.5.2 加入 LOGO（exe/任务栏/托盘/窗口图标 + 空状态矢量标志 + README 文档标志），空状态启用空闲视频输出以显示欢迎画面；v0.5.3 控制栏加高并把控制键下移与进度条拉开间距，LOGO 素材改为透明背景，空状态矢量标志放大加粗；v0.5.4 图标紧裁使任务栏 LOGO 填满图标格（约 1.4 倍）、主界面空状态 LOGO 放大到 2 倍（200 px），时钟按钮再点一次收起整个侧栏仅留主界面，新增无损原始分辨率 PNG 截图按钮（相机）；v0.5.5 图片预览（PSD 合成图 / 动态 GIF 自循环 / 多格式）、纯音频可视化场景、左上角 LOGO 导入文件与文件夹菜单、无参数启动不弹文件框（可点击欢迎 LOGO）、设置面板「截图保存位置」与「设为默认播放器」、常驻代理空闲自动回收工作集（约 4 MB）；v0.5.6 LOGO 重新设计为**现代扁平蓝→青渐变圆角方块 + 圆角白色播放三角**（三候选对比后选定，矢量生成图标/ico 与应用内 ASS 矢量标志同步更新）；v0.5.7 音轨选择（设置行 + `A` 键）、空格预览窗可拖动、资源管理器点选文件即时跟随切换、空格钩子重构修复（COM 移出钩子线程 + 缓存 + 防卡死/不吞非媒体/关预览归还前台）、全屏自动隐藏侧栏、删除窗口内左上角 LOGO 并改为 Windows 标题栏图标/文字打开菜单、欢迎页精简为 LOGO+标题+「打开」按钮、取消自动适配窗口（主窗 1280×720 / 预览窗 800×450 固定）、相机 RAW 内嵌预览（A 方案）联调通过，界面中/英文切换（默认跟随系统）；v0.5.8 空格预览改为强制常驻（安装即启动代理 + 自启自愈 + `--quit-agent`），扬声器音量改为竖向滑条，欢迎页 LOGO/标题/按钮整体垂直居中。**注意**：v0.5.8 已完成 Windows 与 Linux（Ubuntu 24.04.5 Xorg VM）编译、验证并打包（`dist/Glintova-Setup-0.5.8-x64.exe`、`dist/glintova-win-x64.zip`、`dist/glintova-linux-x64.tar.gz`）。
- **v0.5.7 界面/预览边界**：标题栏图标/文字菜单仅 Windows（Linux 由窗口管理器绘制标题栏，继续用空状态「打开」按钮、`Ctrl+O` 或拖放）；窗口不再随媒体缩放，手动调整后仅本会话保持、不跨启动保存；资源管理器跟随切换时预览窗会以不抢焦点方式置顶，若恰好覆盖列表需先把预览窗拖到一旁；拖动仅鼠标左键按住画面 >6 px 触发（触屏/画笔未验证），Wayland 不支持程序化移动窗口；音轨名称/语言/声道来自容器元数据，缺失时回退「音轨 N / Track N」；空格钩子仍只对资源管理器窗口生效，桌面图标/开始菜单/第三方文件管理器不在范围；界面语言仅简体中文与 English（跟随系统按 Windows 用户 UI 语言主语言 / Linux `LANG` 系列判断，`C`/`POSIX` 视为英文），安装程序与引擎日志不做切换。
- **图片预览的边界**：PSD 仅显示合成图（不解析图层/矢量蒙版，不支持 PSB）；FFmpeg 原生解码失败时由 `psd` crate 回退，两者都不支持的损坏文件 toast「无法播放」并跳到下一项；AVIF/HEIC/JXL 等是否可解取决于 libmpv 自带的 FFmpeg 构建；超大图片在适配窗口时按 84% 屏幕上限等比缩放，不改变图片本身；动态 GIF 播完一轮后在列表循环 / 单曲循环模式下自动重播自身（不循环模式按普通条目处理）；图片不带时长（GIF 由 mpv 上报），侧栏显示「图片」；静态图默认无限显示，不会自动翻页。
- **相机 RAW（仅内嵌预览）的边界**：只做 A 方案——显示相机内嵌 JPEG 预览，不做真 RAW 解码（无 14-bit 宽容度/高光恢复/白平衡调整）；预览分辨率随机型不同约为 1600px 到全尺寸，100% 放大不如真 RAW；孤立小缩略图（长边 < 640px）视为不可用并跳过；少数 CR3 使用 HEIF/HDR 预览或无大预览、少数线性/多帧 DNG 无大预览时可能失败并 toast；EXIF 镜像方向（2/4/5/7）只保留旋转部分不翻转；RAW+JPEG 同名成对文件目前按两项分别显示，不做自动去重；`.raw` 扩展名也会按相机 RAW 处理，不用于通用裸视频流。
- **音频可视化的边界**：仅纯音频文件显示；动画为固定伪频谱（多条正弦叠加 + 镜像包络），不反映真实声压/频谱；约 18 fps 节流，暂停冻结；mpv 原生 `audio-visualizer` 若存在则优先使用原生（当前两端实测均不存在）；占用约 17% 单核（1280×720），视频文件完全不触发该场景。
- **默认播放器（Windows）的边界**：Windows 8+ 不允许程序静默设置 UserChoice（哈希保护），因此只是注册 ProgID / OpenWithProgids / Capabilities 并打开系统「设置 → 默认应用」页，由用户手动选择 Glintova；卸载安装版时清理上述 HKCU 键值与 `OpenWithProgids`；便携版点击该行同样只注册当前 exe 路径（移动到其他目录后需重新点击一次）；Linux 无此设置行（文件管理器通过 `.desktop` 关联）。
- **空格快速预览的边界**：仅 Windows；v0.5.8 起为强制常驻功能，没有关闭开关（只能从托盘右键临时退出本次会话，下次启动 Glintova 或重新登录自动恢复）；代理是当前用户会话内的单实例进程（回环端口 47823，被占用时新代理自动退出），供单用户桌面使用；空格钩子只在资源管理器窗口（`CabinetWClass` / `ExploreWClass`）为前台且选中单个媒体文件时生效并吞掉该次按键，其他应用不受影响（依赖 `WH_KEYBOARD_LL`，管理员权限窗口或安全桌面上的按键不受控）；按住空格产生的自动重复在资源管理器仍为前台时会被吞掉，不会误触发；预览窗出现后成为前台窗口，之后的空格由预览窗自己处理（关闭预览）；预览窗是普通激活窗口，不会覆盖独占全屏程序；Linux 上仅有 `--peek` 预览模式，无 `--agent`（`--agent` 在 Linux 报错退出）。
- **播放历史的边界**：仅在设置里手动开启后才写入 `history.txt`（纯文本绝对路径，上限 50 条）；记录的是「打开过的媒体」，路径失效时点击会 toast 提示无法打开；不做按时间分组/搜索/单条删除。
- Linux（Ubuntu）：已在真实 **Ubuntu 26.04.1 LTS**（VirtualBox，GNOME 50 Wayland + XWayland）与 **Ubuntu 24.04.5 LTS**（VirtualBox，GNOME 46 Xorg 会话，兼容底线 / libmpv 0.37，Mesa llvmpipe）上完成构建/单测/打包与运行实测（2026-12-24 已用 Ubuntu 24.04 VM 重新验证并打包 v0.5.8；26.04 Wayland 仍停留在 v0.5.6，未重跑 v0.5.7/v0.5.8 新功能；GitHub Actions CI 矩阵 `windows-latest` / `ubuntu-24.04` / `ubuntu-26.04` 已于 2026-12-24 首次实跑全部通过）；固定主窗 1280×720 在较小屏幕（如 VM 1280×800 + 左侧 Dock，工作区 1214×768）会被窗口管理器压到工作区宽度（实测 1214×720），退出全屏后由应用恢复原尺寸；要求 libmpv 客户端 API ≥ 2.2（24.04/26.04 的 `libmpv2`，22.04 的 `libmpv1` 不支持）；输出为 OpenGL 8-bit（10-bit 交换链与 `--8bit` 仅 Windows D3D11）；文件对话框依赖 xdg-desktop-portal 后端或 zenity（GNOME 下为无父窗口的 portal 窗口，偶发开在主窗口后面）；中文界面需 `fonts-noto-cjk`（否则由 fontconfig 回退，可能出现缺字）；VM 内无法验证 VAAPI/NVDEC 硬解与音频硬件延迟。
- **截图边界**：保存位置为「截图保存位置」设置项（默认 `%USERPROFILE%\Pictures\Glintova` / `~/Pictures/Glintova`，目录不存在会自动创建；无法创建时 toast 失败）；文件名 `<原名>_screenshot_N.png`（N 从 1 递增）；`video` 模式不包含外挂/内嵌字幕；音频或无画面时不可截图；截图由 mpv 在点击瞬间抓取当前帧，暂停时取当前显示帧。
- **空状态欢迎画面（LOGO + 提示）**：Windows 实测可见（`force-window=yes` 在 mpv 0.41 下会为空闲状态建立 VO 并合成 `osd-overlay`）；Ubuntu 24.04 的 libmpv 0.37 在从未加载文件时不创建空闲 VO，空状态保持黑底（窗口 `_NET_WM_ICON` 图标仍正常，大 LOGO 点击导入与无弹框逻辑本身在 Linux 生效，只是欢迎画面不可见）；v0.5.5 起欢迎 LOGO 可点击打开导入菜单。左上角 LOGO 按钮为 ASS 矢量近似重绘（v0.5.6 扁平方块：渐变/柔光以纯色 + 模糊叠加近似，色彩过渡比位图更简单）；标题栏/任务栏/托盘/README/发布包使用矢量绘制的位图。构建期嵌入 exe 图标依赖 Windows SDK `rc.exe`（缺失时告警并跳过，仅无 exe 图标）。
- 后续：TS 容器时长探测（目前显示 `--:--`，播放正常）。
- HDR 直通输出：10-bit 交换链已就绪，但 libmpv render API 固定以 SDR 目标色彩空间输出（`pl_color_space_monitor`），`target-colorspace-hint` 在该路径下不生效；HDR 直通需等 mpv 侧为 render API 提供色彩空间提示后再接入。
- 外挂字幕格式限定 `.srt .ass .ssa .vtt .sub .idx .sup`；同名字幕最多自动加入 16 条；`V` 可循环内嵌与外部全部字幕轨道，暂无独立的字幕语言/字号设置面板；设置面板「加载字幕」手动加入的字幕只跟随当前一次加载，切换文件（或单曲循环以外导致重新加载文件的情形）后不会保留。
- 详见 [`docs/analysis.md`](docs/analysis.md)。

## 许可

Glintova 以 **[GPL-3.0-or-later](LICENSE)** 发布。你可以自由使用、修改与再分发；分发修改版时须以同一许可提供完整对应源码。参与贡献即表示同意以 GPL-3.0-or-later 授权你的贡献（inbound = outbound，无需签署 CLA），详见 [`CONTRIBUTING.md`](CONTRIBUTING.md)。

第三方组件与许可要点（完整说明见 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)）：

- **libmpv / mpv / FFmpeg**：播放内核为动态加载的 libmpv。Windows 发布包内附的 `libmpv-2.dll` 来自第三方构建 [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild)（当前随包版本 `v0.42.0-303-gaf4a2cd74`）；Linux 发布包不捆绑 libmpv，运行时依赖发行版 `libmpv2`（Ubuntu 24.04+）。mpv 与 FFmpeg 为 GPL/LGPL 兼容许可（GPLv2+），与本项目 GPL-3.0-or-later 兼容；对应源码可从上游 mpv、FFmpeg 与 mpv-winbuild 仓库获取。
- **Rust crates**：全部依赖为宽松许可（MIT / Apache-2.0 / BSD / ISC / Zlib / Unicode-3.0 等，部分为多许可任选），与 GPLv3 兼容；精确版本见 `Cargo.lock`。直接依赖：`winit`、`raw-window-handle`、`rfd`、`glutin`、`glutin-winit`、`gl`、`png`、`psd`、`windows`、`libloading`。
- **字体与图标**：不随包分发字体（Linux 使用系统 Noto Sans CJK 或 fontconfig 回退）；项目图标与 `assets/` 下的 LOGO 由仓库内 `scripts/make-icon.ps1` 矢量生成。
- **构建工具**：Inno Setup 6 仅用于生成 Windows 安装包，不是运行时依赖；`scripts/fetch-mpv.ps1` 下载的构建工具链不在分发范围内。

安全问题请按 [`SECURITY.md`](SECURITY.md) 私下报告，不要在公开 issue 中披露可利用细节。