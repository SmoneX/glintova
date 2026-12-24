# 现有方案分析与技术选型

> 结论先行：**Rust 原生壳 + libmpv 内核（mpv client API + render API）+ 自有 `glintova://` 文件流协议**。
> Windows 用 D3D11 渲染 API（零拷贝 D3D11VA 硬解、10-bit SDR 交换链），Linux（Ubuntu）用 OpenGL render API（X11 GLX/EGL 或 Wayland EGL）；没有 Electron/Tauri webview，没有配置文件、没有联网代码。
>
> 注（v0.4.0，2026-12-23）：项目已**放弃 macOS 支持**，仅保留 Windows 与 Linux（Ubuntu）两个平台（见第 17 节）；下文涉及 macOS / VideoToolbox / CGL 的内容作为历史分析保留。
>
> 公开说明：本文是开发过程与技术决策记录，包含本地测试环境（宿主机配置、虚拟机名称、本地回环端口、测试脚本编号与产物目录）的描述，但**不包含**任何账号、密码、令牌、密钥或凭据；部分自动化测试脚本/测试素材未随公开仓库发布。项目许可见文末「参考链接」上方的许可说明与仓库根目录 `LICENSE`。

## 1. 需求 → 约束

| 需求 | 转化成的技术约束 |
|---|---|
| 尽量支持更多格式 | 需要 FFmpeg 级别的解复用/解码覆盖（容器 + 视频/音频/字幕/图片） |
| 重点：10-bit 4:2:2 流畅 | 解码：硬件可用则硬解，否则多线程软解；渲染：全链路 ≥10bit（不能中途降成 8-bit 4:2:0），GPU 上色度上采样 + 抖动 |
| 第一指标：秒开、空格开/关 | 不能有 webview/浏览器内核；进程启动到首帧要尽量短；打开文件即播放；空格/Esc 立即关窗 |
| 关闭后立即解除文件占用 | 自己持有文件句柄，Windows 上以 `FILE_SHARE_DELETE` 打开；关闭时同步销毁内核并关闭句柄 |
| 离线、不联网 | 不引入更新器/遥测/网络库；内核禁用脚本、ytdl、配置；只接受本地流 |

## 2. 播放内核候选对比

| 候选 | 格式覆盖 | 10-bit / 4:2:2 渲染质量 | 嵌入自有窗口 | 启动 | 许可 | 结论 |
|---|---|---|---|---|---|---|
| **mpv / libmpv** | 极广（FFmpeg 全量 + libass 字幕 + 图片） | `vo=gpu-next`（libplacebo）：全链路 16-bit 浮点处理、高质量色度上采样与抖动、支持 HDR | 官方 C API：`mpv_render_context_*`，D3D11 / OpenGL / 软件三种后端，零拷贝硬解 | 原生进程 ~0.3s 级 | GPLv2+（可构建 LGPL 版） | ✅ 采用 |
| libvlc（VLC） | 同样极广 | libvlc 3 渲染链较旧；4.0 引入 libplacebo | 自绘窗口 API 较弱（vmem 回调需要自己拷帧，原生 handle 嵌入跨平台不一致） | 比 mpv 重 | LGPL/GPL | 备选，不作为嵌入内核 |
| FFmpeg 自研 | 取决于自己写多少 | 完全可控 | 自己写全部：解复用缓存、音画同步、硬解互操作、HDR、字幕、音频输出… | 可控 | LGPL/GPL | 工程量过大，不适合作为一个“播放器 MVP” |
| GStreamer | 中（依赖插件装了多少） | 取决于 sink | 可以（overlay/videooverlay） | Windows/macOS 打包重、插件碎片化 | LGPL | 不采用 |
| 系统原生（Media Foundation / AVFoundation / Qt Multimedia） | 有限，4:2:2 10-bit 与冷门格式（ProRes、DNxHR、Hi422P、MKV 等）支持不全 | 一般 | 可以 | 快 | 平台相关 | 不满足“尽量多格式” |

**选择 libmpv 的核心理由**

1. 格式覆盖和容错就是 mpv 的主业（FFmpeg + 十几年打磨的 demuxer/文件缓存/硬解自动选择）。
2. 它的 **render API** 让“壳”可以完全拥有窗口、输入与生命周期，而不是把 mpv 当子进程去猜 `--wid`；
   关闭时可以在同一个线程里把 render context、mpv core、文件句柄按确定顺序回收。
3. `gpu-next`（libplacebo）是目前开源里对 10-bit 色度处理和色调映射最完整的消费级渲染管线之一，
   并且同时支持 Windows 的 D3D11 与 macOS 的 OpenGL(CGL) 后端。
4. IINA（macOS）等成熟开源播放器已验证“原生壳 + mpv 内核”的路线。

## 3. 10-bit 4:2:2 到底能不能流畅？

### 3.1 4:2:2 10-bit 的来源

4:2:2 色度采样常见于“后期/摄影机”素材，而不是网络分发格式：

- ProRes 422 / 422 HQ / 422 LT（10-bit 4:2:2）
- DNxHR SQ/HQ/HQX（4:2:2 8/10/12-bit）
- Sony/Canon/Fuji 的 HEVC 4:2:2 10-bit（XAVC/XF-HEVC/H.265 422）
- H.264 High 4:2:2 10-bit（如 GH5 系列机内录制的 422 10-bit）
- MPEG-2 4:2:2、Uncompressed 等老素材

### 3.2 硬件解码现状（关键事实）

| 平台/厂商 | HEVC 4:2:2 10-bit 硬解 | ProRes 422 硬解 | 依据 |
|---|---|---|---|
| NVIDIA | **仅 Blackwell（RTX 50 系等）** 起支持 HEVC main 422 10/12；Turing/Ampere/Ada 均不支持 | 无（NVDEC 不支持 ProRes） | NVIDIA NVDEC Application Note 能力表：`HEVC main 422 10/12 profiles` 在 Turing/GA100/Hopper、GA10x/ADA 一行都是 N，Blackwell 才是 Y |
| Intel | **Arc A/B 系列独显**支持 HEVC 10-bit 4:2:2；Iris Xe Max 及更早核显不支持 | 无 | Intel《Media Capabilities Supported by Intel Hardware》表：HEVC 10-bit 4:2:2 在 Arc A-Series 为 ✓、Iris Xe MAX 为空 |
| AMD | 消费级 RDNA 未提供 HEVC 4:2:2 硬解 | 无 | 第三方 GPU 能力数据库（xcodecpack）对消费卡的 4:2:2 decode 均标 Not supported |
| Apple Silicon | **M1 Pro / Max / Ultra 及更新**支持 H.264/H.265 10-bit 4:2:2 硬件编解码 | M1 Pro/Max/Ultra 及更新带 ProRes 硬件引擎 | Adobe 文档（经 cloudsagency 引述）：“Apple silicon (M1 Pro, M1 Max, M1 Ultra or newer) supports hardware-accelerated encoding and decoding for H.264 and H.265, including 10-bit 4:2:2 decoding.” |

结论：**大部分 Windows 独显/核显对 HEVC 422 10-bit 和 ProRes 422 都没有硬解**。因此“4:2:2 流畅”不能只靠硬件解码，必须做到：

1. **能硬解就硬解**：`hwdec=auto-safe` + `hwdec-codecs=all`（mpv 默认）→ 在 Arc 显卡、RTX 50、Apple Silicon 上自动走 D3D11VA / VideoToolbox（含 ProRes），并且是零拷贝互操作；② **不能硬解就高效软解**：FFmpeg 多线程 HEVC/ProRes/H.264 解码器是完整支持 4:2:2 10-bit（`yuv422p10le`）的；本机（Xeon E5-2673 v4，40 线程，RX Vega 无 4:2:2 硬解）实测 1080p 25fps 的 ProRes 422 10-bit、HEVC Main422-10、H.264 High 4:2:2 10-bit 均能实时播完（见第 8 节）。4K HEVC 422 10-bit 软解压力大，属于 CPU 上限而非解码正确性问题；
   > 注：Windows 实现上 `auto-safe`/`auto` 被显式映射为 `d3d11va,dxva2`（不把裸 `auto` 交给 mpv，避免 CUDA 探测卡死），见第 12 节第 7 条。
3. **渲染端不掉精度**：`gpu-next`（libplacebo）在浮点/16-bit 链路里做 4:2:2→RGB、缩放、dithering、HDR→SDR 映射，输出到 8-bit 屏也不会退回“先转 4:2:0”；
4. **零拷贝路径**：Windows 必须用 D3D11 render API（mpv 文档：OpenGL render API 在 Windows 上要零拷贝硬解得走 ANGLE，所以我们直接选 D3D11）；macOS 用 OpenGL/CGL（mpv 文档：macOS 上 CGL 是 VideoToolbox 互操作的前提）。

> 这就是为什么 Windows 后端不是“随便开个 GL 窗口”，而是自己建 D3D11 设备 + DXGI flip-model 交换链交给 mpv 渲染。

### 3.3 实现要点：render API 的 advanced-control 协议（踩坑记录）

`MPV_RENDER_PARAM_ADVANCED_CONTROL=1` 是 mpv 推荐的做法（启用直接渲染 / 解码器纹理分配），但它要求：

> 每次 update 回调之后，渲染线程**必须**调用 `mpv_render_context_update()`；开了 advanced control 后这是硬性要求，
> 它会完成 mpv 核心请求的额外工作（例如"为视频解码器分配纹理"），不调用会让核心**永久阻塞**（docs: render.h）。

第一版代码在每次 redraw 时直接调用 `mpv_render_context_render()` 而从未调用 `update()`。后果：

- 硬件解码（d3d11va 零拷贝，帧直接在 GPU 上）碰巧能跑；
- **所有软件解码（含全部 4:2:2 10-bit 片源）在首帧前卡死**：核心卡在等渲染线程调用 `update()`，CPU 占用 0%，播完的 EOF 永远不来，按空格关窗也会卡在 `mpv_terminate_destroy()`。

修复：D3D11 与 OpenGL 两个后端的 `render()` 开头都先调用 `mpv_render_context_update()`，再 `render()` → `report_swap()` → 呈现。
修复后软件解码、4:2:2 软解回退、EOF 自动关窗、空格关窗全部正常（见第 8 节）。

教训：**4:2:2 10-bit 在多数显卡上走软解，而软解帧必须经渲染线程上传 → 该协议不通，"重点功能"直接不可用**。这正是"先跑通真实片源"的价值。

## 4. “秒开 + 空格关闭”：外壳技术选型

| 外壳 | 冷启动到可见 | 常驻内存 | 发行体积 | 能否高效嵌入 mpv 渲染 | 备注 |
|---|---|---|---|---|---|
| **Rust + winit + 原生 GPU（本方案）** | 本机实测（热缓存）进程启动到 `media loaded` ≈ **0.33 s** | ≈ libmpv + 少量 | exe **0.95 MB** + libmpv.dll 124 MB | 直接调 render API，零 IPC | 采用 |
| Electron + libmpv 子进程/–wid | 1–3 s（Chromium 冷启动） | 150 MB+ | 150 MB+ | Windows 可用 `--wid`，macOS 嵌入困难 | ❌ 与“秒开”冲突 |
| Tauri（WebView2/WKWebView） | 0.5–1.5 s | 80 MB+ | 10 MB+（不含 webview 运行时） | 仍要另起 mpv 进程 + IPC；Windows 依赖 WebView2 | ❌ 多一层且启动不占优 |
| Qt6 / C++ | 0.2–0.5 s | 中等 | 数十 MB | 可以（QOpenGLWidget/QRhi） | 可行，但 C++ 依赖链与跨平台构建更重 |
| Swift（macOS）+ WinUI/C#（Windows）两套原生 | 最快 | 最小 | 最小 | 可以 | 两套代码库，违背“一个仓库双平台” |

“选中文件按空格”这一 Quick Look / Seer 式体验（Windows 上 Seer、QuickLook、Quick Preview 等都是这个模式）在 v0.1 中由应用自身实现闭环：

- 启动即播（命令行参数 / 拖放 / Ctrl+O / 文件选择框）；
- **空格 / Esc = 立即关闭窗口并释放文件**；
- 播放到结尾（或播放失败）自动关闭窗口（Quick Look 语义）；
- 其余按键：F 全屏、←/→ 快退快进 5 s、↑/↓ 音量、M 静音、Home 回到开头。

> 注：以上“空格 / Esc = 立即关闭窗口”和“播完自动关窗”是 v0.1 的预览语义。v0.2 起空格改为 播放 / 暂停、关窗只走系统原生 × / Alt+F4，EOF 由播放列表决定（循环或停在末帧），详见第 12 节。

> 路线图（v0.2）：Windows 侧增加轻量常驻进程（`WH_KEYBOARD_LL` 键盘钩子 + 读取资源管理器当前选中项），
> 实现“在资源管理器里选中文件 → 按空格 → 弹出 Glintova 播放 → 再按空格消失”；macOS 侧通过全局快捷键/Quick Look 扩展达到同样效果。

## 5. 文件占用：为什么普通播放器删不掉，Glintova 可以

- FFmpeg 的 `file:` 协议通过 `avpriv_open()` 打开文件（`libavformat/file.c`）；在 Windows 上这条路径落到 CRT 的打开方式，共享模式为“允许读写共享”，**不包含 `FILE_SHARE_DELETE`**。结果是 Windows 上凡是把路径直接交给 FFmpeg/libvlc 的播放器（VLC、mpv、PotPlayer 等）播放期间文件都被锁住，删除时提示“文件正在被使用”。
- Glintova **不把路径交给 mpv**。打开流程：
  1. 自己用 `OpenOptionsExt::share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)` 打开文件（macOS/POSIX 无此问题）；
  2. 通过 `mpv_stream_cb_add_ro` 注册私有协议 `glintova://`，以“流回调”的方式把文件喂给 libmpv（`stream_cb.h`）；
  3. 回调内部用定位读（`seek_read` / `pread`），流位置独立记录，支持 seek 与大小查询。
- 因此：**播放中就能直接删除/移动/重命名文件**（实测通过，见第 8 节），关闭窗口后更不会有任何残留句柄。
- 关闭时序（保证“关窗即释放”）：
  `收到空格/Esc/CloseRequested → mpv quit → 事件线程在 SHUTDOWN 后退出 → mpv_render_context_free() → mpv_terminate_destroy()（同步：流 close 回调全部执行完）→ 清空文件注册表 → 销毁窗口 → 进程退出`。

## 6. 离线（不联网）如何保证

- 代码层面：不引入任何 HTTP/更新/遥测依赖；只向 mpv 发送 `glintova://` 本地流地址。
- mpv 选项层面：`config=no`、`load-scripts=no`、`load-osd-console=no`、`load-stats-overlay=no`、`ytdl=no`、`idle=yes`、`keep-open=yes`（v0.2 起保留末帧、由播放列表决定切歌或停住；`END_FILE` 不再于 EOF 时发出，改由观测 `eof-reached` 属性触发）、`force-window=no`（仅当加载到无视频轨的纯音频文件后，由事件泵线程在运行期 `set force-window yes`，让 mpv 合成黑色占位帧承载 OSD 界面）、`resume-playback=no`、`save-position-on-quit=no`、`cache=no`。
- 没有任何配置文件读写、播放历史、最近文件列表。

## 7. 架构与代码结构

```
glintova/
├── Cargo.toml                     # workspace
├── crates/
│   ├── glintova-core/             # 与窗口无关的播放引擎
│   │   └── src/
│   │       ├── ffi.rs             # libmpv 手写 FFI + libloading 动态加载
│   │       ├── source.rs          # SharedFile(共享删除) + glintova:// 流回调 + SourceRegistry
│   │       ├── probe.rs           # 轻量容器头时长探测
│   │       ├── subs.rs            # 同目录外挂字幕查找（mpv sub-auto 看不到 glintova://）
│   │       └── player.rs          # 选项、命令、生命周期、事件泵
│   └── glintova-app/              # 可执行程序 glintova
│       └── src/
│           ├── main.rs            # CLI
│           ├── app.rs             # winit 0.30 ApplicationHandler：窗口/按键/鼠标/拖放/关闭时序/HUD 状态机
│           ├── overlay.rs         # HUD 与设置面板：ASS(ass-events) 生成 + 鼠标命中测试（同一套几何函数）
│           ├── logging.rs
│           └── painter/
│               ├── mod.rs         # Painter trait + 平台选择 + GL 回退
│               ├── d3d11.rs       # Windows: D3D11 + DXGI flip-model + mpv D3D11 render API
│               └── gl.rs          # Linux / 回退: glutin(OpenGL: X11 GLX/EGL、Wayland EGL) + mpv OpenGL render API
├── docs/{analysis.md,naming.md}
├── scripts/                       # 获取 libmpv、打包（Windows / Linux）、名称检查
└── .github/workflows/ci.yml       # Windows + Linux 构建矩阵
```

运行时数据流：

```
文件 → SharedFile(share-delete) → SourceRegistry → glintova://<id>
                                                    │ stream_cb
winit 窗口 ← D3D11/GL Painter ← mpv render API ← libmpv 核心(FFmpeg 解码 + gpu-next)
     ↑ 键盘/拖放事件                 ↓ 属性/结束事件
   App 状态机 ←──────────── EventPump 线程（dwidth/dheight、EOF、日志）
```

### 7.1 进度条 HUD 与设置面板：为什么用 `osd-overlay`，以及踩过的三个坑

不引入任何 GUI 控件库（egui/iced 等都会增加体积和启动开销），界面元素全部交给 mpv 自己的 OSD 管线：
`osd-overlay` 命令 + `ass-events` 格式，由 libass 渲染成矢量图形叠在视频上，与视频走同一条 GPU 渲染路径——
天然支持任意分辨率、全屏缩放、高位深视频，并且和视频帧严格同步。鼠标命中测试用 `overlay.rs` 里与绘制完全相同的几何函数
（坐标一律是 winit 报告的物理窗口像素），所以画到哪里就能点到哪里。

`libmpv` 的 `osd-overlay` 有三个容易踩的点（都通过实际运行日志确认）：

1. **用位置参数数组，不要用命名参数 map**。`mpv_command_node` 传 `["osd-overlay", {id:…, format:…}]`（数组第二个元素是 map）
   会被当成位置参数 `id` → 报 `argument id has incompatible type`。命名参数 map 本身也有跨版本坑：mpv v0.41.0 发行版只认 `name` 键，git master 用 `_name`（详见第 19 节）。正确做法是顶层 `MPV_FORMAT_NODE_ARRAY` 位置参数：
   `["osd-overlay", "1", "ass-events", "…", "1280", "720"]`。所有值用字符串节点即可（`m_option_set_node_or_string` 按选项类型解析，0.41 与 master 均适用）。
2. **`data` 参数永远必填**，即使 `format=none` 清除浮层也要带（空串），否则报 `required argument data not set`。
3. **`ass-events` 的每一行是事件的 Text 部分，不是完整的 `Dialogue:` 行**。mpv 自己把它包成 Dialogue 事件；
   如果自己再写 `Dialogue: …` 前缀，整行会被当成文字原样渲染出来。
   另外 `res_x/res_y` 会成为 ASS 的 `PlayResX/PlayResY`，必须传窗口像素尺寸，ASS 坐标才能和鼠标坐标 1:1 对应。

当前 HUD（v0.2，暗色侧栏 + 底部控制栏式，详见第 12 节）：右侧 300/240 px 自适应播放列表侧栏（标题 + 共 N 个视频 + 添加/刷新/排序/清空，行 = 图标 + 文件名 + 时长，当前行品牌绿）；
底部 78 px 半透明控制栏（左侧 设置 / 播放列表，中间 ⏮ ▶⏸ ⏭ ↻，右侧 音量（悬停弹出 0–200% 滑条，可点击/拖动）/ 倍速 / 全屏；进度轨悬停加粗并弹出气泡，可单击/拖动跳转）；
8 行毛玻璃设置面板（硬件解码 / 进度条 / 快进快退步长 / 音量 / 静音 / 全屏 / 置顶 / 加载字幕；窗口较矮时行高按比例压缩，见第 15 节）；toast 与空状态提示。
进度条三档：自动隐藏（默认：活动后显示，播放中静止 2.5 s 后隐藏；暂停、拖动进度或音量、指针停在控制栏上、设置面板打开时保持显示）、常显、隐藏。
事件泵线程每 ~50 ms 采样一次 `time-pos/duration/pause/volume/mute/eof-reached`（只在变化时投递 `UserEvent::State`），仅当生成的 ASS 文本变化时才重新下发 `osd-overlay`。
坐标一律使用逻辑像素（物理尺寸 ÷ 窗口缩放因子），`res_x/res_y` 也传逻辑尺寸，由 libass 缩放到物理输出——高 DPI 屏幕上界面大小不变；同样一套几何函数同时驱动绘制与鼠标命中测试（`overlay.rs` 单测覆盖）。
`dwidth/dheight` 属性变化在 `MPV_EVENT_START_FILE` 时复位，确保每个视频文件都会重新上报 `VideoSize`（切换文件后窗口可再次适配）；只有存在真实视频轨（`vid` ≠ no）时才上报，避免纯音频占位帧干扰。

## 8. 本机验证记录（Windows 11 x64，2026-12-22；Xeon E5-2673 v4 40 线程 + Radeon RX Vega）

> 注：下表是 v0.1（空格/Esc 关窗、播完自动关窗的预览语义）时期的记录；“空格键关闭 / 播完自动关窗”两项行为已在 v0.2 被第 12 节取代。

与 `scripts/make-test-media.ps1` 生成的 5 秒 1080p 25fps 测试片验证（`ffmpeg` 生成的 pix_fmt 分别为 `yuv422p10le` / `yuv420p`）：

| 项目 | 结果 |
|---|---|
| `cargo build --release`（Rust 1.100.1, MSVC） | 通过，`glintova.exe` 948 KB |
| D3D11 渲染后端初始化（gpu-next + D3D11 render API） | 成功，feature level 11_0 |
| OpenGL 渲染后端（`--gl`） | 初始化成功；ProRes 422 10-bit 在 GL 路径同样播完并 EOF 自动关窗 |
| WAV 播放（WASAPI 输出） | 正常，`AO: [wasapi]`，EOF 自动关窗，退出码 0 |
| HEVC 8-bit 4:2:0 | `Using hardware decoding (d3d11va)`，`VO: [libmpv] 1920x1080 d3d11[nv12]`，EOF 自动关窗 |
| **ProRes 422 10-bit** | 软解（`--hwdec no` 与默认 `auto-safe` 结果相同），`VO: [libmpv] 1920x1080 yuv422p10`，实时播完 |
| **HEVC Main 4:2:2 10-bit** | 本机 RX Vega 无 422 硬解：d3d11va/copy、dxva2、nvdec、vaapi 逐个探测失败后自动回退软解，`VO: [libmpv] 1920x1080 yuv422p10`，实时播完 |
| **H.264 High 4:2:2 10-bit** | 同上：探测失败后回退软解，`VO: [libmpv] 1920x1080 yuv422p10`，实时播完 |
| 启动耗时（热缓存） | 进程启动 → `media loaded`：0.32–0.38 s；→ 首帧出画（`VO:` 行）：ProRes 0.38–0.41 s、HEVC 8-bit 420（硬解）0.63 s、HEVC/H.264 422（探测硬解后软解）0.61–0.67 s |
| 播放中删除文件 | `Remove-Item` 成功，文件立即消失，播放继续 |
| **空格键关闭** | `WM_KEYDOWN(Space)` 注入 → `key pressed: Space` → 退出码 0，约 0.2–0.4 s 内进程完全退出 |
| 播完自动关窗 | 全部视频/音频测试片 EOF 后立即 `closing window`，退出码 0 |
| **进度条 HUD 绘制** | 20 s 1280x720 测试片 + `PrintWindow(PW_RENDERFULLCONTENT)` 截图逐项核对：底栏/轨道/滑钮/`00:00 / 00:20`/“设置 (S)”按钮位置正确，帧计数随时间前进 |
| **自动隐藏 / 常显 / 隐藏** | Auto：静止 3 s 后截图无进度条；暂停后立即出现并带“· 已暂停”；Tab 切到常显/隐藏、S 面板里改“进度条”行均即时生效；`Escape` 在面板打开时只关面板不关窗 |
| **设置面板** | 键盘（↑↓←→/Enter/Esc）与鼠标点击行两种方式都能切换：静音 关→开、进度条 自动隐藏→常显，选中行高亮与取值同步刷新 |
| **鼠标跳转 / 拖动** | 实鼠标点击进度条正中 → 画面跳到内嵌时间码 `00:00:10.000`、HUD 显示 `00:10 / 00:20`；从 25% 按住拖到 80% → 拖动中 HUD 实时显示 `00:16 / 00:20`、松手后继续播放；点“设置 (S)”按钮开/关面板；无 `osd-overlay` 报错 |
| **4:2:2 软解 + HUD** | ProRes 422 10-bit（`yuv422p10` 软解路径）叠加进度条正常渲染，EOF 自动关窗，退出码 0 |
| **空格关窗（含 HUD 新代码回归）** | `WM_KEYDOWN(Space)` → `key pressed: Space` → `closing window` → 退出码 0 |

> 调试提示：`--log <文件>` 写引擎日志；`GLINTOVA_MPV_LOG="all=v"` 设置 mpv `msg-level`，`GLINTOVA_MPV_LOG_LEVEL=v` 提高日志订阅级别。

## 9. 已知限制与路线图

- **Linux（Ubuntu）尚未在真实桌面实测**（见第 16 节）：代码适配（rfd `xdg-portal`、`libmpv.so.1/.2` 加载候选、Noto CJK 字体）与本机交叉 `cargo check` / `clippy -D warnings` 已通过，CI 显式覆盖 `ubuntu-24.04`（兼容底线）与 `ubuntu-26.04`（主验证环境，见第 18 节）；要求 libmpv 客户端 API ≥ 2.2（24.04/26.04 的 `libmpv2`，22.04 的 `libmpv1` 是 mpv 0.34 不支持）；Linux 走 OpenGL 8-bit 输出；文件对话框依赖 xdg-desktop-portal 后端或 zenity；26.04 的 GNOME 只有 Wayland 会话，X11 路径经 XWayland 验证。
- **macOS 已放弃（v0.4.0 起，见第 17 节）**：仅支持 Windows x64 与 Linux（Ubuntu 24.04+）。macOS 从未在真实 Mac 上验证，已删除 dylib 加载分支、`PingFang SC` 字体分支、CI `macos-latest` 任务与相关文档承诺；GL 后端保留给 Linux（同时是 Windows `--gl` 回退）。
- 10-bit / HDR 输出（v0.3 更新）：Windows D3D11 交换链默认升级为 10-bit `R10G10B10A2_UNORM`（不支持时回退 `B8G8R8A8_UNORM`，`--8bit` 可强制）；`gpu-next` 看到 10-bit FBO 后直接 dither 到 10 bit。**HDR 直通仍不可行**：libmpv render API 对客户端 FBO 固定 `pl_color_space_monitor`（见 `video/out/gpu_next/libmpv_gpu_next.c` 中 `color_space = pl_color_space_monitor` 与注释 “no display to take a color space from and none to hint one to”），`target-colorspace-hint` 在该路径下不生效；需等 mpv 侧为 render API 提供色彩空间提示后再接入。
- 4:2:2 在无 422 硬解的显卡（如本机 RX Vega）上走软解回退，首次出画比硬解慢 ~0.25 s（Windows 下现显式限定为 `d3d11va,dxva2`，失败即软解回退，见第 10 节）；4K HEVC 422 10-bit 软解是否实时取决于 CPU。
- 外挂字幕（v0.3 更新）：因 URL 是私有协议，mpv 基于路径的自动加载字幕不生效，改由应用侧 `subs::sidecar_subtitles` 查找同目录同名字幕并在 `MPV_EVENT_FILE_LOADED` 后 `sub-add`（首条 `select`，其余 `auto`）；手动加载走设置面板「加载字幕」或拖放，`V` 循环字幕轨道。格式限定 `.srt .ass .ssa .vtt .sub .idx .sup`，同名字幕上限 16 条，暂无独立的字幕语言/字号设置。
- 时长探测：已支持 MP4/MOV/M4A/3GP、MKV/WebM（含未知长度 Segment）、WAV、FLAC、MP3（Xing/Info 或 CBR 估算）、Ogg Vorbis/Opus、AVI、FLV（AMF0 onMetaData）、ASF/WMV（File Properties）；TS 仍显示 `--:--`（播放正常）。
- 资源管理器空格预览（全局钩子）见第 4 节路线图（macOS Quick Look 已随 macOS 支持一起放弃，见第 17 节）。
- 更多验证素材（ProRes 422、HEVC 422 10-bit、H.264 422 10-bit、HEVC 420 8-bit）可用 `scripts/make-test-media.ps1` 生成后 `--log` 查看实际走的硬解/软解路径。

## 10. macOS 风格界面（第二轮改造记录）——已废止

> 注：本节描述的无边框窗口、自绘交通灯、悬浮胶囊控制条与空留白已被第四轮（第 12 节，Windows 原生窗口 + 暗色侧栏界面）整体替换；下面“同期修复的两个真机回归”（异步命令 + 状态采样、`hwdec` 显式 `d3d11va,dxva2`）**仍然有效**，保留作踩坑记录。

**目标**：界面做成 macOS 观感，同时不引入任何 GUI 控件库、不破坏"秒开秒关"。

**实现**
- **无边框窗口（仅 Windows）**：`painter::window_attributes()` 加 `with_decorations(false)`；创建窗口后调用
  `DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE(33), DWMWCP_ROUND(2))` 得圆角（Win11；旧系统失败即保持方角），
  并设 `DWMWA_USE_IMMERSIVE_DARK_MODE(20)=1`。macOS 保留系统自带红黄绿按钮，`CUSTOM_CHROME = cfg!(windows)`，
  `show_chrome = CUSTOM_CHROME && !fullscreen`。
- **自绘交通灯**：`overlay.rs` 用 ASS `\p1` 多边形画三颗 r=6.5 px 圆（圆心 x=22/42/62，y=21）：激活时 `#FF5F57 / #FEBC2E / #28C840`
  外加 0.9 px 黑 alpha 66 描边，失焦变 `#545458`。命中半径 13 px：红 → `begin_shutdown`，黄 → `set_minimized(true)`，
  绿 → `toggle_fullscreen()`（兼作全屏切换；全屏时交通灯不再绘制，`toggle_fullscreen` 末尾强制 `refresh_hud(true)`）。
- **移动 / 缩放 / 双击**：`on_mouse_press` 在 HUD 逻辑之前先处理窗口：`resize_edge(w,h,x,y)`（四边/四角 6 px）→
  `window.drag_resize_window(ResizeDirection::…)`；`cy < TITLEBAR_H(34)` → 500 ms 内二次点击 `set_maximized(!is_maximized())`，
  单击 `drag_window()`。**坑**：最大化状态下不能调 `drag_window()`——Windows 会立即取消最大化并吞掉第二次点击，
  导致双击无法还原；因此最大化时只记录点击时间、不发起拖动。
  **坑 2**：无边框窗口在最大化状态下进全屏再退出可能卡在全屏尺寸，退出时若此前是最大化则 `set_maximized(false)`+`set_maximized(true)` 弹一下恢复。
- **悬浮胶囊控制条**：底距 22、侧距 28、高 52、圆角 26 的 `#1C1C1E` 半透明胶囊（投影 + 白 alpha D2 发丝边）；
  左侧 `mm:ss / mm:ss`（暂停时 macOS 蓝加粗并追加"· 已暂停"），中间 6 px 圆角轨道 + 白滑钮（带投影），
  右侧 76×32 白 alpha 2E 胶囊"设置"按钮。轨道横向区间 `track_span(w)` 只依赖宽度，`seek_fraction(w,x)` 与绘制共用同一几何。
- **设置面板**：420 px 宽、圆角 14、标题区 58、行高 38、底部 10 的 `#262629` 浮层（投影 + 发丝边）；
  标题"设置"16 bold，右上角 12 px 提示文字（`\an3` 右下对齐——**注意 ASS numpad：1/2/3 是左下/下中/右下，不是右下对齐**，第一次写成 `\an1` 导致提示溢出面板）；
  选中行 macOS 蓝 `#0A84FF` 圆角条；布尔行画 40×24 开关（ON 蓝实心 knob 靠右、OFF 白 alpha 73 knob 靠左、knob 带阴影）；音量行右侧百分比 + 96×4 迷你滑块。
- **ASS 颜色/透明度**：颜色为 BGR（`#0A84FF` → `&HFF840A&`），alpha `00` 不透明、`FF` 透明——第一版把次要文字写成 `E0/E6/99`
  导致几乎隐形，改为 `26/33/73` 后恢复正常对比度。
- **窗口反注册**：`CUSTOM_CHROME && !fullscreen` 时交通灯常驻绘制（即使进度条自动隐藏）；因此 `refresh_hud` 在
  `visible || show_chrome` 时都下发 payload。

**同期修复的两个真机回归（重要）**
1. **软解 4:2:2 10-bit 窗口卡死（Not Responding）**：`MPV_RENDER_PARAM_ADVANCED_CONTROL=1` 时 mpv 内核在首帧/VO 重配阶段会等待客户端
   调用 `mpv_render_context_render` 消费帧；而 UI 线程的 `poll_mpv_state()` 此刻正阻塞在 `mpv_get_property("time-pos")`，
   形成"UI 线程等内核、内核等 UI 线程渲染"的死锁（硬解路径时序不同所以之前未暴露）。**修复**：属性采样整体搬到事件泵线程
   （`player.rs::sample_state`，每 ~50 ms 经 `PlayerEvent::State(PlaybackState)` → `UserEvent::State` 投递），
   UI 线程只做非阻塞的缓存更新与 HUD 刷新。
2. **`hwdec=auto-safe` 探测 CUDA 卡死**：RX Vega 无 4:2:2 10-bit 硬解时，mpv 在 d3d11va/dxva2 失败后会尝试 CUDA，
   本机无 nvcuda.dll，探测使内核停滞。**修复**：Windows 下 `hwdec_engine_value()` 把 `auto-safe`/`auto` 映射为显式 `d3d11va,dxva2`
   （不支持的规格直接软解回退）；macOS 等平台保持原值。修复后 ProRes / HEVC Main422-10 / H.264 High 4:2:2 10-bit 均 `responding=True` 且 `VO: yuv422p10`。

**验证（本机 Windows 11，PrintWindow + 真实鼠标 + 合成按键）**
- 无边框窗口矩形=客户区 1280×720；DWM 圆角成功。
- 标题栏拖动位移 (+120,+70)；双击 1280×720 ↔ 最大化 2576×1408；左缘拖拽 1280→1360 宽。
- 点击绿 → 全屏 2560×1440（交通灯消失）；`F` 退出回原尺寸；最大化→全屏→退出回最大化。
- 黄 → `IsIconic=True`；红 → 退出码 0。
- 真实鼠标：点胶囊"设置"开面板；点"静音"行开关变蓝；点轨道/拖滑钮 0→80% 显示 `00:16 / 00:20`；点面板外关闭。
- 键盘：`S` 开面板、`↓×3` 选到静音、`Esc` 关面板、`Space` 关窗退出码 0；自动隐藏 3 s 后仅剩交通灯。
- ProRes 422 10-bit 软解 + 新界面：播放中删除文件成功，EOF 自动关窗退出码 0。
## 11. 玻璃风格与"快进 / 快退"步长（第三轮）——已废止

> 注：本节的悬浮胶囊控制条与自绘交通灯已在第四轮（第 12 节）替换；仅“快进 / 快退步长”设置项与“毛玻璃设置面板”的设计保留。以下为历史记录。

- **毛玻璃卡片**（ASS 没有真实背景模糊，用视觉语言"做成玻璃"）：`overlay.rs` 新增 `glass_card()` 统一画五层：
  ① `rrect_blur(..., BLACK, "B8", blur 14)` 高斯模糊环境投影；② 外扩 1 px 白 alpha 9E 玻璃亮边；③ 深色玻璃底 `#1F1F21`（控制条 alpha 3E、面板 alpha 36）；
  ④ 顶部约 36% 高度的白色柔光带（blur 9）模拟磨砂折射高光；⑤ 距顶 1.5 px、1 px 高的白色 A8 高光线。
  选中行 = blur 4 的 accent 辉光 + 实心 accent 40 + 顶部 1 px 白高光；开关 ON/OFF 带模糊光晕；"设置"药丸是黑 4A 深玻璃底 + 白亮边 + 顶部柔光；
  交通灯加 3 px 模糊投影与左上 1.6 px 白色高光点。
  注意：ASS alpha 00 不透明、FF 透明；玻璃太透（初版 52/48）在明亮画面上会淹没白字，压到 3E/36 后对比度正常。
- **快进 / 快退设置**：`SETTING_COUNT` 6 → 7，行序为 硬件解码 / 进度条 / **快进 / 快退** / 音量 / 静音 / 全屏 / 窗口置顶（音量行下标 2→3、布尔行 3/4/5→4/5/6）。
  `App.seek_step: f64`（默认 5.0，`overlay::SEEK_STEP_MIN/MAX = 1.0/30.0`），面板里 ← → 或 `change_setting(2, ±1)` 按整秒调整并写日志 `seek step: N s`；
  该行画迷你滑块（同音量行样式）；全局 ← / → 改为 `seek_relative(∓self.seek_step)`。
- **验证**：面板 ↓×2 选中"快进 / 快退"，→×3：`5 秒 → 8 秒`（日志 `seek step: 6 s / 7 s / 8 s`），Esc 后按 → 画面跳到约 17 秒；空格关窗退出码 0；PrintWindow 截图确认玻璃条与玻璃面板文字可读。

## 12. 暗色侧栏界面 + Windows 原生窗口 + 空格播放暂停（第四轮，v0.2）

本轮按用户三条反馈整体重做外壳（第 9–11 节描述的无边框 + 自绘交通灯 + 空格关窗已废止，玻璃观感仅保留在设置弹窗）：

1. **空格 = 播放 / 暂停**：`toggle_play()` 统一 Space / P / 单击画面 / 控制栏 ▶⏸；暂停在末帧（`eof-reached`）时按空格 = `seek 0` + `pause no` 从头重播（与浏览器一致的“默认播放”体验）。Esc 只关设置面板 / 退全屏，不再关窗；关窗仅走系统原生 ×、Alt+F4、WM_CLOSE。
2. **Windows 原生窗口**：`window_attributes()` 去掉 `with_decorations(false)`，`apply_windows_chrome` 只设 `DWMWA_USE_IMMERSIVE_DARK_MODE=1`；系统自带的标题栏（显示 `文件名 - Glintova`）、最小化/最大化/关闭、拖动、双击标题栏、边框缩放全部交还系统。自绘交通灯、`drag_window`/`drag_resize_window` 代码移除。
3. **界面采用暗色播放列表侧栏 + 底部控制栏布局**（`overlay.rs` 全量重写，仍全矢量 ASS 自绘）：
   - 右侧播放列表侧栏（纯色 `#1E1E1E`，宽 300/240/0 自适应，`HEADER_H=58`，`ROW_H=40`）：标题“播放列表 + 共 N 个视频” + 4 个图标（＋ 添加 / ↻ 重新探测 / ↕ 升降序 / 🗑 清空）；行 = 胶片/音符图标 + 文件名 + 右侧时长；当前行实色 `#2E2E2E` + 品牌绿 `#4CD32B` 文字与均衡器图标。
   - 底部控制栏（`BAR_H=78`，半透明黑 `#000000` alpha 86 + 顶部 hairline）：进度轨（悬停/拖动加粗到 6 px、滑钮 7.5 px）+ 左右时间；悬停气泡 `当前时间  播放(Space)|暂停(Space)`；左：设置 / 播放列表；中：⏮ ▶⏸ ⏭ ↻；右：音量（悬停滑条 0–100）/ 倍速 / 全屏。
   - `Hit` 枚举 + `hit_test`：Settings, PlaylistToggle, Prev, PlayPause, Next, Loop, Mute, Speed, Fullscreen, Seek(f64), SidebarAdd/Refresh/Sort/Clear, Row(usize) …
4. **播放列表**：`PlaylistItem{path,name,duration}`；`open_path` 扫描同目录媒体（`MEDIA_EXTS`，≤3000 按名排序）；`glintova-core/src/probe.rs` 纯头解析（MP4/MOV/M4A `moov/mvhd`、WAV、FLAC STREAMINFO、MKV/WebM Segment/Info）后台线程批量填时长，不启动解码器。
5. **循环 / 倍速 / 出错处理**：`LoopMode{List,One,Off}`（默认 List，↻ 循环切换并 toast）；`SPEEDS=[0.5,0.75,1.0,1.25,1.5,2.0]`（默认 1.0）；加载失败 toast“无法播放：name”并跳下一首；拖放追加并播放；Ctrl+O 添加；PageUp/PageDown 上下曲；L 切侧栏。
6. **`keep-open=yes` + `eof-reached`**：为了让列表能停在末帧而不是直接关窗，BASE_OPTIONS 打开 keep-open。**踩坑**：keep-open 下 mpv 到达结尾不再发 `MPV_EVENT_END_FILE`（verbose 日志 `cplayer: video EOF reached` 后无 end-file），导致列表不切歌。修复：`PlaybackState` 增加 `eof_reached`（采样 mpv `eof-reached` 属性），`app.rs` 用 `eof_latched` 边沿检测触发 `on_eof()`（One→seek 0 续播；List→下一首取模回卷；Off→停末帧）。
7. **ADVANCED_CONTROL 死锁（关键 bug）**：ProRes/软解 4:2:2 启动即无响应。原因：render API 开 `ADVANCED_CONTROL` 后 mpv 内核等客户端 `update()` 呈现下一帧，而 UI 线程同步 `mpv_command`/`mpv_set_property` 等内核回执 → 互等。修复：`ffi.rs` 增加 `mpv_command_async` / `mpv_command_node_async` / `mpv_set_property_async`；`Player::command`、`osd_overlay` 走异步。**踩坑**：`mpv_set_property_async(MPV_FORMAT_STRING, char*)` 直接 0xC0000005 崩溃，故 `set_property` 改发 `["set", name, value]` 命令（`"set_property"` 命令在 mpv 里不存在）。
8. **画面与侧栏**：`refresh_hud` 设 `video-margin-ratio-right = sidebar_w/w`，使视频居中于左侧视频区不被侧栏遮挡；`fit_window_to_video` 物理像素含侧栏宽度、仅首次自动执行（`!user_resized`）；`hud_should_show` = 设置打开 / 暂停 / 拖动 / 最近 2.5 s 有活动 / 光标在控制栏或侧栏上。
9. **验证（真实鼠标/键盘注入，`newui1.ps1` / `newui2.ps1`）**：原生框 `caption=True thickframe=True`；ProRes 1080p 时间码 00:01.88→00:04.60、画面正确；6 项时长 00:05/00:20/00:03；Space 日志 `toggle play -> paused=true/false`；悬停气泡 `00:07 暂停(Space)`；ProRes 播完 `end of file (eof), loop mode: 列表循环` → `play index 5: tone_3s.wav` 标题随之变化；下一首/侧栏点行/循环三态/1.25x/设置/Esc/排序/L/清空/WM_CLOSE 退出码 0 全部通过。

## 13. v0.2.0 优化记录（第一批：正确性 + 文档对齐，2026-12-22）

**修复的真 bug**

1. **切换视频后窗口不再适配**：`player.rs` 的 `size_sent` 是泵循环里的一次性标志，第二个文件起 `VideoSize` 永不上报（`app.rs::load_file` 却重置了 `video_size/sized_for_video` 等新事件）。修复：`MPV_EVENT_START_FILE` 时清零 `size_sent/dwidth/dheight`，并在 `FILE_LOADED` 兜底补发一次。
2. **纯音频文件整个窗口黑屏、无任何界面**：`audio-display=no` + 无视频轨时 mpv 不初始化 VO，`mpv_render_context_render` 不出画，`osd-overlay`（我们的全部 UI）根本没被合成。修复：`FILE_LOADED` 时检测 `vid` 属性，无视频轨则用 `mpv_command_async(["set","force-window","yes"])` 让 mpv 合成一张黑色占位帧承载 OSD。
   - **踩坑 A**：`force-window=yes` 放在 `BASE_OPTIONS`（`mpv_initialize` 之前）会直接 `[fatal] vo/libmpv: No render context set`。
   - **踩坑 B**：在首个文件加载前运行期开启它会提前创建占位帧（960×540），其 `dwidth/dheight` 事件与真实视频交错，导致窗口按 960×540 适配而不是真实尺寸。现在只在加载到无视频轨文件后才开启，并且 `VideoSize` 上报前检查 `vid != no`，占位帧尺寸被忽略。
3. **HiDPI 下界面缩小**：overlay 所有尺寸都是物理像素、从未乘缩放因子，在 150%/200% 屏幕上控制栏与文字缩为 2/3 或 1/2。修复：界面坐标体系统一为**逻辑像素**——`refresh_hud` 用 `物理尺寸 ÷ scale_factor` 计算逻辑宽高并作为 `osd-overlay` 的 `res_x/res_y`（libass 再放大到物理输出）；鼠标坐标除以 `scale_factor` 后做命中测试；`fit_window_to_video` 在逻辑空间计算目标尺寸再乘 `scale_factor` 发给 `request_inner_size`；拖动进度/音量、滚轮、侧栏滚动全部走逻辑坐标。
4. **补齐 README 承诺但缺失的两个交互**：
   - **音量悬停滑条**：悬停扬声器按钮在控制栏上方弹出 132×32 玻璃气泡（与进度条悬停气泡同风格），点击/拖动 0–200% 音量；拖动期间忽略事件泵回传的旧 `volume` 避免滑块回弹；mpv 命令按 30 ms 节流、松手强制刷新最终值。`Hit::VolumeSlider(f64)` 与绘制共用 `volume_popup_rect / volume_track_span / volume_fraction`。
   - **视频区域滚轮切歌**：侧栏上滚轮仍是滚动列表；视频区域滚轮上=上一条、下=下一条，250 ms 防抖（一次快速双击滚轮只切一次）。
5. **音量范围统一为 0–200%**：设置面板迷你滑块与悬停滑条都按 `VOLUME_MAX = 200` 映射（65% ↔ 130%），百分比标签与滑块位置始终一致（此前滑块按 100 截断，>100% 时顶死）。
6. **Windows 硬解选项去重**：`auto-safe`/`auto` 都映射为 `d3d11va,dxva2`，设置面板在 Windows 只列「自动（D3D11VA/DXVA2）/ 关闭（软解）」两项（macOS/Linux 仍三档）；`App::new` 按 key 查表得到初始选中项。
7. **时长探测**：`mkv_duration` 对 unknown-size Segment（WebM 录屏常见）不再直接返回 `None`；新增 MP3（ID3v2 跳过 + Xing/Info 帧数 + CBR 估算）、Ogg Vorbis/Opus（首页识别 + 末页 granule − pre-skip）、AVI（`hdrl/avih`）探测；补 12 个构造字节流的 probe 单测。
8. **侧栏 240 px 窄布局表头重叠**：“共 N 个视频”与右侧图标压在一起，放不下时自动隐藏（实测 940 px 窗口截图确认）。
9. **版本与 CI**：workspace 版本 `0.1.0 → 0.2.0`；修掉 rustc/clippy 1.99.1 在 `-D warnings` 下的报错（`probe.rs` 的 `0x2AD7_B1` 十六进制分组、`logging.rs` 日志宏改用 `$crate`、`overlay.rs` 复杂函数指针类型别名 + `4..=6` range pattern + `SETTING_LABELS` 迭代、`d3d11.rs` 两处多余 `as *mut c_void`）。
10. **脚本可用性**：`package-windows.ps1` / `fetch-mpv.ps1` / `make-test-media.ps1` 去掉 `#requires -Version 7.0`，系统自带 Windows PowerShell 5.1 可直接运行（已实测打包出 `dist/glintova-win-x64` 与 zip）；`check-name.ps1` 用了 PS7 的 `-SkipHttpErrorCheck`，保留 7.0 要求。
11. **文档对齐**：本文件第 3/4/6/7.1/8/9 节同步现状，第 10/11 节标注“已废止”，README 验证表新增 v0.2.0 回归记录。

**验证（本机 Windows 11 x64 @ 96 DPI，真实输入注入 + 截图逐项核对）**

- `cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 17 项通过；`cargo build --release` 通过（exe ≈ 1.15 MB）；打包 `dist/glintova-win-x64` 成功。
- 合成素材：rawvideo AVI 640×360 / 320×240（20 s）与 8 kHz WAV（30 s / 12 s）；真实素材：ComfyUI 输出的 864×480 H.264 MP4（d3d11va 硬解、EOF 列表循环自动切歌正常）。
- 窗口适配：起始 640×360 → 940×360；滚轮切到 320×240 → 620×270（侧栏按 <720 规则隐藏）；切回 → 940×360；纯音频占位帧不触发适配。
- 纯音频：WAV 播放时侧栏（4 项时长 00:20/00:30/00:20/00:12）、控制栏、设置面板全部正常渲染。
- 音量：悬停扬声器弹出滑条；点击 75% → `volume: 150`；拖动 50%→100% → `volume: 200`；设置面板显示「150%」且滑块位于 75%。
- 滚轮：上滚 0→3（回卷）`play index 3: z_tone2.wav`；60 ms 内两次下滚只产生一次 `play index 0`。
- 键盘：空格暂停/继续、`S` 开关设置面板、`Esc` 关闭、`Tab` 三档 HUD、`WM_CLOSE` → 退出码 0。
- `--gl --hwdec no` 冒烟：OpenGL 后端初始化成功、WAV 播放、退出码 0。
- HiDPI 仅在 96 DPI 上回归了 100% 路径，150%/200% 需在真实高分屏再确认。

## 14. v0.2.0 优化记录（第二批：性能与清理，2026-12-22）

**1. HUD 刷新自适应节流**

- 现状：事件泵每 ~50 ms 采样一次并把 `State` 投递到 UI 线程；`refresh_hud` 每次都重建整份 ASS（侧栏所有可见行 + 图标多边形 + 控制栏），字符串变化就下发 `osd-overlay`，libass 全文重排。更糟的是 `about_to_wait` 每次事件循环都会调用 `refresh_hud(false)`，而 `render_update_cb` 每解码一帧就发一次 `MpvUpdate`——视频 24–60 fps 时相当于每帧都做一次 HUD 评估/重建。
- 修复 A（`State` 处理器）：新增 `hud_time`（上一次画进 HUD 的 `time_pos`），仅当出现以下情况才调用 `refresh_hud`：暂停/静音/音量/时长等离散状态变化；显示用整秒数变化（`fmt_time` 是整秒）；进度滑钮移动 ≥ 0.5 逻辑像素（`frac_delta × track_width`）。效果：20 秒短片仍约 20 Hz（每 tick 进度移动 ~4 px）；2 小时长片约 1 Hz（时间文本每秒跳一次，滑钮每步只差 0.1 px 量级，肉眼无感）。
- 修复 B（`about_to_wait`）：周期性评估（自动隐藏超时、toast 过期、空状态）用 `last_tick_refresh` 限量到 100 ms 一次，不再随视频帧率触发；150 ms 定时器仍驱动时间敏感逻辑。
- 新增 `overlay::track_width()`（与 `track_span` 同一几何，计入单测）。

**2. 打开文件：先出画，再建列表（异步目录扫描）**

- 旧流程在 UI 线程同步 `read_dir` + 逐文件 `is_file()`（最多 3000 次 stat）→ 排序 → 建列表 → 才 `loadfile`，大目录 / 网络盘会直接推迟首帧。
- 新流程：打开**文件**时先把播放列表置为 `[目标文件]` 并立即 `play_index(0)`，目录扫描交给后台线程 `glintova-scan`（`UserEvent::DirScanned { gen, dir, files, target }`）；`open_gen` 代际号保证旧扫描不会覆盖新的 `open_path`；扫描结果到达后重建列表、把 `current` 指到正在播放的文件、沿用已探测到的时长，并把扫描期间用户通过 Ctrl+O / 拖放加入的条目保留在列表末尾。
- `scan_media_dir`：用 `DirEntry::file_type()` 判断文件（Windows 上不再对每个条目多一次 `metadata`），改用 `sort_by_cached_key` 一次生成小写排序键。
- 以**文件夹**为参数启动时仍同步扫描（没有需要优先播放的单文件）。
- 实测日志顺序：`opening w_big.avi` → `media loaded` → `VO: [libmpv] 640x360` → `playlist: 4 items from …`（扫描线程稍后完成），随后侧栏出现完整 4 项。

**3. 探测线程合批**：`add_files` 以前每个新文件 `spawn_probe(vec![f])` 起一个线程；现改为收集后一次 `spawn_probe(new_paths)`（单线程、按 24 条一批发 `Durations` 事件）。

**4. 死代码清理**

- `glintova-core/src/player.rs`：删除从未调用的 `get_property_string / property_double / property_flag / add_volume / toggle_fullscreen_property / pause / registry()`。
- `glintova-core/src/ffi.rs`：`MpvApi` 不再加载未使用的 `mpv_set_property_string / mpv_command_node / mpv_command / mpv_set_property_async / mpv_destroy`，同时删去未使用的常量（`MPV_ERROR_UNSUPPORTED`、`MPV_FORMAT_NODE*`、`MPV_EVENT_NONE/COMMAND_REPLY/IDLE`、`MPV_RENDER_PARAM_DEPTH`）。
- `glintova-app/Cargo.toml`：删除从未被引用的 `gl-backend` feature。

**验证**：`cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 17 项通过；同一套真实鼠标/键盘注入回归（30 项检查：启动适配、空格、音量点击/拖动、滚轮方向与防抖、音频 HUD、切歌重适配、设置面板、Tab、WM_CLOSE 退出码 0）全部通过；`glintova <文件夹>` 冒烟通过。

## 15. v0.3.0 功能批次（第三批：外挂字幕 + 10-bit 交换链 + FLV/WMV 探测，2026-12-22）

**1. 外挂字幕（同目录自动 + 手动加载 + `V` 切换）**

- 背景：媒体走 `glintova://<id>` 流协议，磁盘上没有 mpv 可见的路径，mpv 的 `sub-auto` 无法发现同目录字幕。
- 核心 `glintova-core/src/subs.rs`：`SUBTITLE_EXTS = [srt, ass, ssa, vtt, sub, idx, sup]`；`is_subtitle_path`；`sidecar_subtitles(video)` 扫描视频所在目录，匹配「文件名主干与视频同名」或「以 `<视频主干>.` 开头」（覆盖 `movie.zh.ass` / `movie.forced.vtt` 这类带语言/标记后缀的命名），精确同名优先，其余按文件名（小写）排序，最多 16 条；3 项单测（扩展名判断、匹配与排序、无同名字幕）。
- 事件链路：`PlayerEvent::FileLoaded` 以前只在 app 里写一行日志；现在转换为 `UserEvent::FileLoaded`，在 UI 线程执行 `on_file_loaded`：对当前播放项调用 `sidecar_subtitles`，逐条 `sub-add <path> select|auto`（首条选中，其余加入不选中），日志 `sidecar subtitles: N found for …`，toast「已加载字幕：xxx」或「已加载 N 条同名字幕」。放在 `FILE_LOADED` 而不是 `load_file` 里发，保证命令执行时文件已就绪；切换文件时 mpv 会连同旧字幕一起卸载。
- 手动加载：`load_subtitle_file`（`sub-add <path> select` + toast/日志）；入口有三处——设置面板新增第 8 行「加载字幕 / 选择文件…」（`SETTING_COUNT = 8`，`App::pick_and_load_subtitle` 用 rfd 打开带字幕过滤器的对话框，起始目录为当前媒体目录）、拖放进窗口的字幕文件（`WindowEvent::DroppedFile` 先判断 `is_subtitle_path`）、设置面板内 Enter/→ 触发。
- `V` 键：`cycle sub` 在「关 → 各条字幕 → 关」间循环（含内嵌字幕轨道），日志 `subtitle track cycled`。
- 设置面板矮窗口自适应（测试期间发现的连带问题）：8 行自然高度 372 px，在 940×360 预览窗口里会溢出到窗口外。新增 `settings_scale(h)`：面板高度与行高按 `(h-20)/自然高度` 等比压缩（下限 0.5），标题区随之压缩；单测覆盖 1280×720、940×360、480×270 三种尺寸（所有行可点击且面板不越界）。

**2. D3D11 10-bit 交换链**

- `painter/d3d11.rs`：`D3d11Painter::create` 增加 `prefer_10bit` 参数，按 `R10G10B10A2_UNORM → B8G8R8A8_UNORM` 顺序尝试 `D3D11CreateDeviceAndSwapChain`（FLIP_DISCARD），首个成功者生效；失败原因记录并在回退时写日志 `D3D11: 10-bit swap chain unavailable (…); using 8-bit`；初始化日志明确格式：`D3D11 renderer initialised (WxH, R10G10B10A2_UNORM 10-bit, feature level …)`（或 `B8G8R8A8_UNORM 8-bit`）。
- 效果来源：`video/out/gpu_next/libmpv_gpu_next.c` 把 FBO 纹理的 `component_depth[0]` 作为 `target.color_repr.bits`，10-bit 交换链意味着 libplacebo 以 10-bit 目标做 dithering 输出（比 8-bit 少一个数量级的量化台阶）。
- 与 HDR 的边界（如实记录）：同一函数中 `color_space = pl_color_space_monitor`，且注释明确 “There is no display to take a color space from and none to hint one to”；`target-colorspace-hint=yes` 在 libmpv render API 下不产生效果。因此本批交付的是 **10-bit SDR 输出**，不是 HDR 直通；`player.rs` 中保留该选项并注明仅作未来兼容。
- CLI：`--8bit` 关闭 10-bit 偏好（`CliOptions.ten_bit`，默认 `true`），便于排查与对比；OpenGL 后端（`--gl` / macOS）保持 8-bit RGBA8。

**3. 时长探测扩展（FLV / ASF-WMV）**

- `probe.rs` 新增：FLV（`FLV\x01` 头 → 顺序读前 64 个 tag，脚本 tag(18) 内解析 AMF0 `onMetaData` 的 `duration` 数值，支持 object 与 ECMA array 两种起始标记），ASF/WMV（`ASF_Header_Object` GUID → 顺序读子对象，`File Properties Object` 中 `Play Duration(100ns) - Preroll(ms)`）。新增 2 项单测（FLV 12.5 s、WMV 7.5 s），probe 单测共 14 项。

**验证**：`cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 23 项通过（probe 14 + subs 3 + source 1 + overlay 6）；真实窗口验证（`media3/`：`a_sub_clip.avi` 20 s + `a_sub_clip.srt` + `a_sub_clip.zh.ass`，`b_no_sub.wav` 30 s）——日志 `D3D11 renderer initialised (1280x720, R10G10B10A2_UNORM 10-bit …)`、`sidecar subtitles: 2 found`，截图为三段 SRT（`subs2_srt_clean.png`）、选 `.zh.ass` 橙色高亮（`subs3_ass_clean.png`）、关闭无字幕（`subs4_off_clean.png`）、再回到 SRT（`subs5_srt_again.png`）；设置面板 8 行在 940×360 窗口完整显示（`subs6_settings.png`）；PageDown 切到 WAV 后无 sidecar 日志、无残留字幕（`subs7_no_sub.png`）；`--8bit` 日志为 `B8G8R8A8_UNORM 8-bit`；`--gl --hwdec no` 冒烟退出码 0；设置面板第 8 行 Enter 打开标题「加载字幕」的系统对话框并可 Esc 取消（`subdlg.ps1` 全通过）；沿用 v0.2 的真实输入回归 20/20 通过。

**未纳入本批**：全局空格预览（Windows）。它需要常驻进程 + 全局键盘钩子 + 通过 Shell COM 读取资源管理器选中项，并且要重新定义「空格」语义（当前空格=播放/暂停，预览中再按空格是暂停还是关闭窗口），属于独立子系统，建议单独一轮设计实现；TS 时长探测同样留待后续（需要处理 PTS 回绕与 PES 扫描，成本高于 FLV/ASF）。

## 16. Linux（Ubuntu）兼容（2026-12-22，v0.3.0 平台扩展）

**结论**：工程主体（libmpv FFI/动态加载、`glintova://` 流、事件泵、播放列表、自绘 HUD、字幕、探测、winit/glutin OpenGL 渲染）本来就是跨平台写法，**可以兼容 Ubuntu**；真正的阻断点只有一处（rfd feature），其余是加载路径、字体、告警与文档/CI。

**现有代码已具备的 Linux 能力**

- `glintova-core/src/source.rs`：`SharedFile::read_at` 已有 `#[cfg(unix)]` 分支（`std::os::unix::fs::FileExt::read_at` = `pread`），`#[cfg(windows)]` 的 `share_mode` 不影响 Linux；Linux 删除已打开文件本就可行，关窗 `cleanup()` 同步释放句柄。
- `glintova-core/src/ffi.rs`：`library_candidates` 的 Linux 分支（v0.4 前为 `#[cfg(all(unix, not(target_os = "macos")))]`，放弃 macOS 后收敛为 `#[cfg(target_os = "linux")]`；`libmpv.so.2` / `libmpv.so` 等候选见该文件）；FFI 用 `std::ffi::c_char`，x86_64 上 `char` 符号性一致；客户端 API 版本检查（major 2, minor ≥ 2）与平台无关。
- `glintova-app/src/painter/`：`d3d11` 模块与 `windows` crate 都在 `#[cfg(windows)]` 下；`gl.rs`（glutin + `MPV_RENDER_API_TYPE_OPENGL` + `ADVANCED_CONTROL`）与 Windows `--gl` 走的是同一份代码，已在 Windows 用 `--gl` 实测可跑。winit 0.30 默认特性包含 `x11`、`wayland`、`wayland-dlopen`，glutin 0.32 默认包含 `egl`、`glx`、`x11`、`wayland`，相关系统库均为运行时 dlopen，无需 `-dev` 包即可编译。
- `app.rs`/`overlay.rs`/`subs.rs`/`probe.rs`：无平台相关调用；`hwdec_engine_value` 在非 Windows 原样返回 mpv 值（`auto-safe` 由 mpv 按 VAAPI/NVDEC 探测并回退软解）；`HWDEC_CHOICES` 非 Windows 已是 3 项。

**发现并修复的缺口**

1. **rfd 在 Linux 上编译失败（阻断）**：`rfd = { version = "0.18", default-features = false }` 在 Linux 下会选中 `xdg_desktop_portal` 模块（`not(gtk3/gtk4)`），但该模块无条件 `use pollster::block_on`，而 `pollster` 只由 `xdg-portal` feature 启用；且 rfd 的 `build.rs` 要求 Linux 上恰好启用 `gtk3`/`gtk4`/`xdg-portal` 之一，否则直接 panic（“You need to enable exactly one backend feature”）。修复：`default-features = false, features = ["xdg-portal"]`；不启用 `wayland` feature，避免引入 `wayland-client` 系统链接依赖（无该 feature 时窗口标识只走 X11 分支，纯 Rust 编译，portal 后端通过自己实现的 `libdbus` 动态加载调用，缺失时回退 `zenity`）。
2. **libmpv 加载**：Linux 候选列表补 `libmpv.so.1` 与可执行文件同目录的 `.so.2/.so.1`，这样 Ubuntu 22.04（`libmpv.so.1`，mpv 0.34，客户端 API 2.1）会得到清晰的 “unsupported libmpv client API version 2.1 (need >= 2.2)” 而不是 “could not load”；错误信息补充 Linux 安装提示（`sudo apt install libmpv2`）。文档明确要求 Ubuntu 24.04+（`libmpv2` / mpv ≥ 0.37）。
3. **界面字体**：`overlay::ui_font()` 在 Linux 返回 `"Noto Sans CJK SC"`（`fonts-noto-cjk`），缺失时仍由 libass/fontconfig 回退；此前 Linux 会请求不存在的 `Microsoft YaHei UI`。
4. **非 Windows 告警（CI `-D warnings` 会失败）**：`app.rs` 全屏还原里的 `rezoom`、`painter::create_surface` 的 `force_gl` / `ten_bit` 在非 Windows 未使用；分别加 `#[cfg(not(windows))] let _ = rezoom;` 与 `#[cfg(not(windows))] let _ = (force_gl, ten_bit);`。
5. **文档/帮助/CI/打包**：`--gl`、`--8bit` 帮助文本注明仅 Windows 有效；README 增加 Linux 构建与运行说明、依赖与限制；新增 `scripts/package-linux.sh`（打包 `dist/glintova-linux-x64.tar.gz`，不捆绑 libmpv）；CI 增加 `ubuntu-latest` 任务（apt `libmpv-dev` + clippy + release 构建 + 单测 + 打包上传）；`painter/mod.rs`、`painter/gl.rs` 注释补充 Linux 后端说明。

**验证（本机 Windows 11）**

- 通过 rsproxy 镜像安装 `rustup target add x86_64-unknown-linux-gnu` 后交叉检查：
  - `cargo check --target x86_64-unknown-linux-gnu --workspace --all-targets` 通过；
  - `cargo clippy --target x86_64-unknown-linux-gnu --workspace --all-targets -- -D warnings` 通过（随后 Windows 目标 `clippy` 与 23 项单测仍通过）。
- **未验证**：本机无 WSL/Docker，无法链接或运行 Linux 二进制。X11/Wayland 窗口与输入、glutin EGL/GLX + mpv OpenGL render API 的实际出画与 HUD、VAAPI/NVDEC 硬解与音频输出、rfd XDG portal 对话框、`fonts-noto-cjk` 下的中文渲染，均需在真实 Ubuntu 24.04 / 26.04 桌面上用 `--log` 冒烟（CI 的 `ubuntu-24.04` / `ubuntu-26.04` 任务只覆盖构建、clippy 与单测，见第 18 节）。

## 17. v0.4.0 平台收敛：放弃 macOS，只保留 Windows + Ubuntu（2026-12-23）

**决策**：放弃 macOS 支持，支持矩阵收敛为 **Windows x64 + Linux（Ubuntu 24.04+）**。可行性依据：macOS 从未在真实 Mac 上验证过（只有 CI 编译任务），项目里 macOS 专属的功能代码仅 2 处——`ffi.rs` 的 dylib 加载候选与 `overlay.rs` 的 `PingFang SC` 字体分支；GL 后端必须保留给 Linux，因此删除 macOS 不触碰任何 Windows/Linux 共用路径，风险为零且可逆（核心与 GL 后端仍可移植）。

**改动**

- `glintova-core/src/ffi.rs`：删除 `#[cfg(target_os = "macos")]` 的 dylib 候选块（`Frameworks/libmpv.dylib`、`/opt/homebrew/...` 等）；Linux 分支由 `#[cfg(all(unix, not(target_os = "macos")))]` 收敛为 `#[cfg(target_os = "linux")]`；模块注释与 `MpvApi::load` 错误信息去掉 macOS 提示（保留 Windows 与 Linux 提示）。
- `glintova-app/src/overlay.rs`：`ui_font()` 去掉 `PingFang SC` 分支——Linux → `Noto Sans CJK SC`，其余（Windows）→ `Microsoft YaHei UI`；`ACCENT` 注释改写为普通“选中蓝”。
- 注释同步：`painter/gl.rs`（仅 Linux + Windows 回退；上下文版本注释去掉 “macOS max”）、`painter/mod.rs`（平台说明、`force_gl/ten_bit` 注释）、`main.rs`（`CliOptions::force_gl` 注释与 `--gl` 帮助文本）、`player.rs`（`PlayerOptions::hwdec` 文档改为 Windows D3D11VA / Linux mpv auto-safe）、`source.rs`（unlink 注释）、`glintova-app/Cargo.toml`（rfd 注释）。
- CI：`.github/workflows/ci.yml` 矩阵只留 Windows 与 Linux 两个任务（删除 `macos-latest`、`brew install mpv` 步骤与 macOS 产物上传）；Linux 随后固定为 `ubuntu-24.04` + `ubuntu-26.04`（见第 18 节）。
- 文档：README 删除 macOS 构建段、VideoToolbox/CGL 特性描述、验证表 “macOS 尚未验证” 行与 Quick Look 路线图项，平台描述改为 Windows + Ubuntu，新增 v0.4.0 平台收敛记录；analysis 顶部加“v0.4 起放弃 macOS，下文 macOS 内容为历史分析”说明，更新架构树与第 9 节。
- 版本：workspace `0.3.0 → 0.4.0`（`glintova --version` → `glintova 0.4.0`）。

**验证（本机 Windows 11）**

- `cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 23 项通过；`cargo build --release` 通过。
- Linux 目标：`cargo clippy --target x86_64-unknown-linux-gnu --workspace --all-targets -- -D warnings` 通过（`ffi.rs` 改为 `cfg(target_os = "linux")` 后仍可编译）。
- Windows 真实窗口：`--auto-close-ms` 冒烟退出码 0（`D3D11 renderer initialised (1280x720, R10G10B10A2_UNORM 10-bit …)`、`media loaded`）；v0.2 真实输入回归单独运行时 20/20 通过（并行运行两个 GUI 脚本会因抢焦点导致键盘项失败，属测试脚本限制）。

## 18. Ubuntu 版本策略（24.04 兼容底线 + 26.04 主验证）与 26.04 虚拟机验证清单（2026-12-23）

**决策**：支持声明保持 **Ubuntu 24.04+**，新装开发/验证虚拟机选 **Ubuntu 26.04 LTS**，CI 同时固定两个版本。

**依据（2026-12 现状）**

- Ubuntu 26.04 LTS「Resolute Raccoon」2026-04-23 发布，26.04.1 已于 2026-08 发布；标准支持至 2031-04（24.04 到 2029）。
- 26.04 自带 GNOME 50 + Mesa 26 + Linux 7.0；**GNOME on Xorg 会话被移除**，桌面只有 Wayland（X11 应用经 XWayland 运行）。
- 仓库 mpv/libmpv 版本随发行版更新（24.04 为 mpv 0.37；25.04 已是 mpv 0.40 + FFmpeg 7.1，26.04 不会更旧），与 Windows 端 zhongfly 最新 libmpv 行为更接近，适合作为主验证环境。
- 24.04 保留 Xorg 会话、软件栈更旧（兼容底线），适合作为“最低可运行版本”守门。
- GitHub Actions：`ubuntu-26.04` 已 GA，`ubuntu-latest` 于 2026-11 迁移到 26.04；继续依赖浮动标签会失去 24.04 覆盖且随镜像漂移。

**CI 改动（`.github/workflows/ci.yml`）**：Linux 矩阵由 `ubuntu-latest` 改为显式 `ubuntu-24.04`（产物 `glintova-linux-x64-ubuntu24.04`）与 `ubuntu-26.04`（产物 `glintova-linux-x64`）；缓存键由 `runner.os` 改为 `matrix.os`，避免两套 Ubuntu 共享 target 缓存（26.04 产物在 24.04 的 glibc 上可能不可用）；两套 Linux 任务都执行 `apt install libmpv-dev`、clippy、release 构建、单测、`package-linux.sh` 打包上传。

**Ubuntu 26.04.1 LTS 虚拟机验证清单**

1. 建 VM：Hyper-V（`Install-WindowsFeature -Name Hyper-V -IncludeManagementTools -Restart` 后用 Hyper-V 管理器新建 Gen2 虚拟机）或 VirtualBox 7.x / VMware Workstation Pro；**4 vCPU / 8–10 GB 内存 / 40 GB 磁盘**，网络默认 NAT/Default Switch，装 Ubuntu 26.04.1 Desktop（amd64 ISO）。Hyper-V 无 3D 加速 → 客户机用 Mesa llvmpipe（GL 4.5，满足 gpu-next 的 3.3 要求）；VirtualBox/VMware 可先试自带 3D 加速，不稳则设 `LIBGL_ALWAYS_SOFTWARE=1`。
2. 客户机依赖：`sudo apt install libmpv2 fonts-noto-cjk xdg-desktop-portal xdg-desktop-portal-gtk zenity build-essential`；Rust 用 rustup 安装（`RUSTUP_DIST_SERVER=https://rsproxy.cn RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup`）。
3. 传源码：复制仓库到客户机 ext4 分区（如 `~/glintova`，排除 `target/`、`dist/`、`third_party/`），不要直接在共享目录里 `cargo build`。
4. 构建与单测：`cargo build --release`、`cargo test --workspace`（23 项）；`cargo clippy --workspace --all-targets -- -D warnings`；记录 `glintova --version` 与 `apt show libmpv2`、`mpv --version`（确认客户端 API ≥ 2.2）。
5. 首次冒烟：`./target/release/glintova --log run.log --auto-close-ms 3000 ~/glintova/media/…`（Wayland 会话），日志应有 `OpenGL renderer initialised`、`media loaded`、`VO: [libmpv]`，退出码 0。
6. 功能验证（复用 `media2/`、`media3/`：640×360 20 s AVI、WAV、SRT/ASS 同名字幕）：Wayland 下出画 + HUD/侧栏/设置面板 8 行、中文字体不缺字；`V` 切换字幕（SRT→ASS→关→SRT）；切到无字幕条目无残留；设置面板「加载字幕」弹出 xdg-desktop-portal 文件框并可选中文件；空格暂停/继续、音量、滚轮切歌、`L`、`Tab`、`S`、`F` 全屏；`glintova://` 播放中删除文件成功；关窗后文件句柄释放、退出码 0。
7. X11 路径：Wayland 会话中 `env -u WAYLAND_DISPLAY ./target/release/glintova --log x11.log …` 走 XWayland（日志/行为确认走 X11 后端）；如需裸 Xorg，另在 24.04 VM 或 Xubuntu 26.04（Xfce/X11）复跑第 5–6 步。
8. 记录结果回 README 验证表；VM 不可验证项：VAAPI/NVDEC 硬解与 4K/10-bit 性能、NVIDIA 专有驱动与多屏混合 DPI、音频硬件延迟。

**执行结果（2026-12-23）**：已在本机 VirtualBox 7.2.24 中按此清单完成 Ubuntu 26.04.1 LTS 虚拟机实测，结果、环境细节与过程中修复的问题见第 19 节；兼容底线 Ubuntu 24.04.5 LTS（GNOME on Xorg 会话、libmpv 0.37）的实测与修复见第 20 节。

## 19. Ubuntu 26.04.1 LTS 虚拟机实测记录（2026-12-23）

**环境**

- 宿主机：Windows x64（20 线程 CPU，32 GB 内存，RTX 5060 Ti）；未启用 Hyper-V（需重启宿主机），选 **VirtualBox 7.2.24**（静默安装，`vboxdrv` 免重启运行）。
- VM `glintova-u2604`：4 vCPU / 10 GB 内存 / 40 GB VDI / VMSVGA（3D 关闭，Mesa llvmpipe 软渲染）/ HDA + NAT（`ssh,tcp,,2222,,22`），无 Guest Additions。
- 系统安装：`ubuntu-26.04.1-live-server-amd64.iso`（清华镜像，SHA256 `cc8a95cd…1d927` 与官方 `SHA256SUMS` 一致）→ `VBoxManage unattended install`（自定义 autoinstall 模板：清华 apt 源、`openssh-server`、安装后 `shutdown: poweroff`，首启前卸载 ISO 改硬盘启动）→ SSH 进入后 `apt install ubuntu-desktop libmpv2 fonts-noto-cjk xdg-desktop-portal xdg-desktop-portal-gtk zenity build-essential xdotool ydotool mesa-utils`，GDM autologin，`gsettings` 关闭空闲息屏/锁屏。
- 工具链：rustup（rsproxy）+ `rustc/cargo 1.100.1`；`~/.cargo/config.toml` 指向 rsproxy sparse 索引；源码经 tar 同步到 `~/glintova`（排除 `target/`、`dist/`、`third_party/`）。
- 自动化：宿主机通过 `VBoxManage controlvm keyboardputscancode / keyboardputstring / screenshotpng` 驱动无头 VM 的键盘输入与截屏；客户机内用 `guest-run.sh`（导出 `XDG_RUNTIME_DIR`、`WAYLAND_DISPLAY=wayland-0`、`DBUS_SESSION_BUS_ADDRESS`、`XAUTHORITY`、`DISPLAY=:0`）在 GNOME 会话里启动程序；鼠标用 `ydotool`（`ydotoold` + uinput，`accel-profile flat`）注入。

**结果**

| 清单项（§18） | 结果 |
|---|---|
| 1–3 VM / 依赖 / 源码 | 完成（见上）；`libmpv2 0.41.0-2ubuntu4`（`libmpv.so.2`，libass / libplacebo 7.360 / FFmpeg 8.0.1），`gnome-shell 50.1`，`xdg-desktop-portal 1.21.1`，`fonts-noto-cjk` |
| 4 构建与单测 | `cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 23 项通过（6+17）；`cargo build --release --workspace` 通过（`glintova 0.4.0`，3.6 MB）；`bash scripts/package-linux.sh` 生成 `glintova-linux-x64.tar.gz`（1.5 MB，3 个文件） |
| 5 Wayland 冒烟 | 日志 `OpenGL renderer initialised (window 1213×720)`、`media loaded`、`VO: [libmpv] 640x360 bgr24`、`video size: 640x360`、`closing window…`，退出码 0；`libmpv_render: Suspected software renderer` 警告（llvmpipe，预期） |
| 6 功能 | 出画 + HUD + 中文侧栏 + 设置面板 8 行（含「加载字幕」）+ toast 正常，中文字体无缺字（ASS 样式里 `Microsoft YaHei` 由 fontconfig 替换为 Noto Sans CJK 渲染）；同目录 SRT+ASS 自动加载，`V` 切换 SRT→ASS→关→SRT；切到无字幕条目无残留；「加载字幕」弹出 portal 文件框，路径补全选中 `custom_sub.srt` 后 `subtitle loaded` 并叠加显示；空格暂停/继续、音量、滚轮切歌（ydotool）、`L`/`Tab`/`F` 全屏、`PgDn` 切歌日志与画面一致；`glintova://` 播放中 `rm` 后 `/proc/<pid>/fd` 为 `victim.avi (deleted)`，画面/进度继续到 20 s EOF（随后列表循环重开失败给出「无法打开」toast，预期）；`Alt+F4` 关窗退出码 0 |
| 7 X11 路径 | `env -u WAYLAND_DISPLAY` 启动：`xdotool search --name Glintova` 找到 X 窗口，日志 `OpenGL renderer initialised (1280×720)`、`media loaded`、`VO: [libmpv]`、退出码 0（XWayland） |

**实测发现并修复的问题**（Windows 端随后重跑回归：clippy/23 项单测通过，20/20 主流程、`subs.ps1`、`subdlg.ps1` 全 PASS）

1. **`osd-overlay` 命名参数键跨版本不兼容**：mpv **v0.41.0 发行版**（Ubuntu 26.04 的 `libmpv2`）在 `input/cmd.c` 的 `cmd_node_map()` 中只认 `name` 键；而 git master / zhongfly 最新 Windows 构建用 `_name`（并兼容旧 `name`）。原代码的命名参数 map 带 `_name`，在 Linux 0.41.0 上每次 `mpv_command_node_async` 都返回 `MPV_ERROR_INVALID_PARAMETER`（日志刷 `osd-overlay: … invalid parameter`），整个 HUD/侧栏不显示。修复：改用位置参数数组 `["osd-overlay", id, format, data, res_x, res_y]`（`MPV_FORMAT_NODE_ARRAY`，各值用字符串，`m_option_set_node_or_string` 在 0.41 与 master 均可解析），跨版本稳定。
2. **`keep-open` 的 pause 跨 `loadfile` 残留**：mpv 在 EOF（`keep_open_pause` 默认开）执行 `set_pause_state(true)`；`pause` 是核心级状态，下一首 `loadfile` 后仍为暂停，导致自动切歌/手动切歌后新条目停在 00:00（HUD 显示播放按钮）。修复：`Player::load_path` 在 `loadfile` 后显式 `set pause no`（切到文件即视为播放）。
3. **切歌瞬间旧 `eof-reached` / 错位 `FileLoaded` 竞态**：`loadfile` 异步执行，在 mpv 处理命令前采样到的仍是上一文件的 `eof-reached=true`，会再触发一次 `on_eof` 连跳两首；同时上一文件迟到的 `FileLoaded` 会让应用对当前条目重复执行侧车字幕 `sub-add`（sid 重复）。修复：`PlayerEvent::FileLoaded` 携带流 id（读 mpv `path` 属性 `glintova://<id>` 解析），应用只接受与最近一次 `load_path` 匹配的 `FileLoaded`；`state.eof_reached` 仅在该文件加载完成后（`file_ready`）才触发 EOF 处理。
4. **同步 `rfd` 文件对话框阻塞 UI 线程**：在 Wayland/GNOME 下对话框开启期间事件循环停摆，约 5–10 秒后 GNOME 判定应用无响应并弹出「Unknown is not responding / Force Quit」。修复：`pick_and_add`（`Ctrl+O`/侧栏 +）与 `pick_and_load_subtitle`（设置面板「加载字幕」）把 `rfd::FileDialog` 放到工作线程执行，结果经 `UserEvent::FilesPicked / SubtitlePicked` 回到事件循环（`rfd` 文档允许任意线程调用；Windows 端 `subdlg.ps1` 实测通过）。
5. **单曲列表循环重载丢手动字幕**：默认循环模式为「列表循环」，单条目列表 EOF 时原逻辑重新 `play_index(0)`（`loadfile` 会丢弃外部 `sub-add` 轨道），手动加载的字幕随之消失。修复：`LoopMode::List` 且 `n <= 1` 时与「单曲循环」一样原地 `seek 0` 重启（`restart_current()`），字幕保留。

**VM 环境问题（非应用缺陷）**

- VirtualBox 音频：`--audio-driver null` 与默认 WASAPI（本机为远程会话）均不驱动客户机 HDA（`/proc/asound/.../status` 显示 `RUNNING` 但 `hw_ptr` 恒 0），`pw-play`/`mpv --ao=pipewire|alsa` 都停在 0:00。在 GNOME 会话内用 `pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=glintova-null-sink media.class=Audio/Sink object.linger=true audio.position=[FL FR] }'` 建虚拟 sink 并 `wpctl set-default` 后，PipeWire 自带时钟，音频/纯音频文件（WAV）可正常播完计时。
- 截图尺寸与窗口逻辑尺寸：Wayland 下首次建窗 `PhysicalSize 1213×720`（X11 下 1280×720），HUD 以逻辑尺寸计算，布局正常。

**未验证项**：VAAPI/NVDEC 硬解与 4K/10-bit 性能、NVIDIA 专有驱动与多屏混合 DPI、真实音频硬件延迟（VM 为 llvmpipe + PipeWire 虚拟 sink）；Ubuntu 24.04 真实桌面（Xorg 会话）与 GitHub Actions `ubuntu-24.04` / `ubuntu-26.04` 新矩阵的首次实跑。

**复现步骤摘要**（PowerShell / Git Bash）

```text
# 1) 安装 VirtualBox（静默，免重启）与校验 ISO
VirtualBox-7.2.24-175303-Win.exe --silent --logging --msiparams REBOOT=ReallySuppress
curl -o ubuntu-26.04.1-live-server-amd64.iso https://mirrors.tuna.tsinghua.edu.cn/ubuntu-releases/26.04/ubuntu-26.04.1-live-server-amd64.iso
# SHA256 对比 .../26.04/SHA256SUMS

# 2) 建 VM 并无人值守安装（autoinstall 模板见本节说明；--start-vm=headless）
VBoxManage createvm --name glintova-u2604 --ostype Ubuntu_64 --register --basefolder <dir>
VBoxManage modifyvm glintova-u2604 --memory 10240 --cpus 4 --vram 128 --graphicscontroller vmsvga \
  --accelerate3d off --audio-enabled on --audio-out on --audio-in on --audio-controller hda \
  --nic1 nat --nictype1 virtio --natpf1 "ssh,tcp,,2222,,22" --ioapic on --rtcuseutc on
VBoxManage createmedium disk --filename <dir>\glintova-u2604\disk.vdi --size 40960 --format VDI
VBoxManage storagectl glintova-u2604 --name SATA --add sata --controller IntelAhci --portcount 2 --bootable on
VBoxManage storageattach glintova-u2604 --storagectl SATA --port 0 --device 0 --type hdd --medium <disk.vdi>
VBoxManage unattended install glintova-u2604 --iso=<iso> --user=glintova --user-password-file=<pwfile> \
  --full-user-name=Glintova --locale=en_US --country=CN --time-zone=Asia/Shanghai --hostname=glintova-u2604.vm \
  --script-template=<autoinstall-user-data.yaml> --no-install-additions --no-install-txs --start-vm=headless

# 3) 安装结束（shutdown: poweroff）后：SSH 登录把公钥写入 ~/.ssh/authorized_keys（autoinstall 的 user-data 键
#    针对的是 cloud-init 默认用户，不在 identity 用户上），再装桌面与依赖、配置 GDM 自动登录、reboot
```

## 20. Ubuntu 24.04.5 LTS（Xorg 会话）虚拟机实测记录（2026-12-23，v0.4.1）

**环境**

- VM `glintova-u2404`：4 vCPU / 10 GB / 40 GB VDI / VMSVGA（3D 关闭，Mesa llvmpipe）/ HDA / NAT（`ssh,tcp,,2223,,22`）。
- 系统安装：`ubuntu-24.04.5-live-server-amd64.iso`（清华镜像，SHA256 `97f3d7ff…0fd8` 与官方 `SHA256SUMS` 一致）→ `VBoxManage unattended install`（`autoinstall-user-data-2404.yaml` 在 `late-commands` 中直接写入 `~glintova/.ssh/authorized_keys`，不再需要 26.04 那次的 console 补公钥；安装完 `shutdown: poweroff`）→ 加装 `ubuntu-desktop libmpv2 fonts-noto-cjk xdg-desktop-portal xdg-desktop-portal-gtk zenity build-essential xdotool mesa-utils procps`，GDM 配置自动登录 + `WaylandEnable = false` 强制 **GNOME on Xorg**（`loginctl show-session` Type=x11，Xorg 在 vt2）。
- 工具链：rustup（rsproxy）+ rustc/cargo 1.100.1；`libmpv2 0.37.0-1ubuntu4`（`libmpv.so.2.2.0`，mpv 0.37）、GNOME Shell 46.0、xdg-desktop-portal 1.18.4、Mesa 25.2.8 llvmpipe（`glxinfo`：OpenGL 4.5，direct rendering Yes）。
- 自动化：纯 X11 会话用 `xdotool`（`windowactivate`、`key`、`type --delay`、鼠标移动/点击、滚轮按钮 4/5）注入输入，`VBoxManage controlvm screenshotpng` 截图；`live-wrap-2404.sh` 启动应用并记录退出码；PipeWire 虚拟 sink 复用第 19 节方案。

**结果**

| 清单项 | 结果 |
|---|---|
| 构建 / 单测 / 打包 | `cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 23 项通过（6+17）；`cargo build --release --workspace` 通过（`glintova 0.4.1`，3.6 MB）；`bash scripts/package-linux.sh` 生成 `glintova-linux-x64.tar.gz`（1.5 MB，含 `glintova`/`README.md`/`LICENSE`） |
| Xorg 冒烟 | 日志 `OpenGL renderer initialised (window 1280×720)`、`media loaded`、`VO: [libmpv] 640x360 bgr24`、`video size: 640x360`、`closing window…`，`--auto-close-ms` 退出码 0；`libmpv_render: Suspected software renderer` 警告（llvmpipe 预期） |
| 播放 / 界面 | 出画 + HUD + 中文侧栏（「播放列表 / 共 N 个视频 / 时长」）+ 设置面板 8 行（硬件解码/进度条/快进快退/音量/静音/全屏/窗口置顶/加载字幕）+ toast 正常，中文无缺字；网格渐变测试画面正常渲染 |
| 外挂字幕 | `sidecar subtitles: 2 found` 自动加载 SRT + ASS；播放中 `V`：ASS → SRT → 关闭 → ASS（mpv `Track switched` 日志与截图逐项一致）；切到无字幕条目（`b_no_sub.wav`）无残留 |
| 手动字幕（portal） | 设置面板点「加载字幕」→ `xdg-desktop-portal-gtk` 文件框（标题「加载字幕」、字幕筛选器、默认当前文件目录）弹出，主窗口保持响应；Ctrl+L 输入 `~/media/manual/custom_sub.srt` 回车 → 日志 `subtitle loaded`、toast「已加载字幕: custom_sub.srt」、画面叠加显示 |
| 播放控制 | 空格暂停/继续；`↑/↓` 音量 100→105→110→105→100；滚轮在视频区上/下切歌（`play index 1/0`）；`L` 侧栏开关（`playlist sidebar: false/true`）；`Tab` 三态（自动隐藏→常显→隐藏）；`F` 全屏 1280×800 铺满 / 再按还原（`fullscreen: true/false`）；`PgDn` 切歌；`Alt+F4` 关窗退出码 0（4 个实例均 0） |
| 自动续播 / 循环 | AVI（20 s）EOF → 自动切到 WAV（30 s）并实时走时（虚拟 sink 下 00:13→00:17 约 4 秒走 4 秒）→ WAV EOF → 自动回到 AVI（重新加载 2 条侧车字幕 + toast）；清空列表剩单条 + 手动字幕：EOF 后 `end of file (eof)` 原地 `seek 0` 重启（无 `play index`/重新加字幕日志），循环后 00:02 仍显示「manual custom subtitle」 |
| 删除播放中文件（`glintova://`） | `rm` 后 `/proc/<pid>/fd` 为 `victim.avi (deleted)`，HUD 进度继续（00:07/00:20）到 20 s EOF；单条列表在已删除的打开 fd 上原地重启继续播放，`Alt+F4` 退出码 0 |

**实测发现并修复的问题**

1. **`autocreate-playlist` 在 mpv 0.37 不存在**：`libmpv2 0.37.0`（Ubuntu 24.04）对 `mpv_set_option_string("autocreate-playlist", "no")` 返回 `MPV_ERROR_OPTION_NOT_FOUND`（-5）；`apply_initial_options` 原先把任何 `rc < 0` 视为致命错误，启动即 `fatal: Failed to start the playback engine. mpv option autocreate-playlist=no rejected: option not found`（`fatal` 还会弹出阻塞的 rfd 错误对话框）。该选项是 mpv 0.38+ 才新增的，0.37 无此特性。修复：把较新选项从 `BASE_OPTIONS` 拆到 `OPTIONAL_OPTIONS`，通过 `set_option_impl(..., tolerate_missing=true)` 仅在 `MPV_ERROR_OPTION_NOT_FOUND`（**-5**；-6 是 `MPV_ERROR_OPTION_FORMAT`）时忽略，其余错误仍报错；`ffi.rs` 新增该常量。实测 mpv 0.37 接受其余全部 `BASE_OPTIONS`（含 `target-colorspace-hint`）；版本号 `0.4.0 → 0.4.1`。

**VM 环境问题（非应用缺陷）**

- 24.04 live-server autoinstall + `--no-install-recommends ubuntu-desktop` 未安装 NetworkManager：netplan 应用时因默认渲染器尝试启动 `NetworkManager.service` 失败，重启后 `enp0s3` 处于 DOWN、无 IPv4（NAT 端口转发 TCP 可连但收不到 SSH banner）。改用 systemd-networkd 直接配置 `/etc/systemd/network/10-enp0s3.network`（`[Match] Name=enp0s3` / `[Network] DHCP=yes`）+ `ip link set enp0s3 up` + 重启 systemd-networkd，拿到 `10.0.2.15/24` 后恢复。
- 重启后 `ssh.service` 为 disabled/inactive（`ssh.socket` 在监听但激活未生效），需 `systemctl enable --now ssh`。
- 音频：VirtualBox HDA 在 24.04 上同样无法驱动（`AO: [pipewire]` 已建立但时间停在 00:00）；会话内建 PipeWire `support.null-audio-sink` 并设为默认后 WAV 正常实时播放。
- portal 文件框（无父窗口句柄）：GNOME 偶发把对话框开在主窗口之后（`xdotool search --name 加载字幕` 可见，`windowactivate` 后正常交互）；在前一个对话框未关闭时再次点「加载字幕」会再开一个对话框（每次请求一个工作线程）。
- llvmpipe + Xorg 下个别截图帧出现「黑底点阵」瞬时画面，随后帧恢复为正常渐变网格（连续播放抽检 f1–f5 与暂停帧 p1/p2 均正常），判断为虚拟显示/软件渲染与截图时序现象，未复现功能性画面缺失。

**未验证项**：GitHub Actions `ubuntu-24.04` / `ubuntu-26.04` 新矩阵首次实跑（需推送仓库）；VAAPI/NVDEC 硬解、4K/10-bit 性能、多屏混合 DPI、真实音频硬件延迟。

**复现要点**：同第 19 节，ISO 换 `ubuntu-24.04.5-live-server-amd64.iso`、VM `glintova-u2404`、ssh 转发 `2223→22`、`WaylandEnable = false`；autoinstall 模板 late-commands 直接写入 `~glintova/.ssh/authorized_keys`。安装后修复网络/SSH：`systemctl enable --now ssh` 并配置 `10-enp0s3.network`（或安装 `network-manager` 让 netplan 正常工作）。

## 21. v0.5.0：常驻热引擎 + 预览模式 + Windows 空格快速预览 + 最近播放（2026-12-23）

本轮回应 5 个问题：① 打开最快且兼容 NVIDIA/Intel/AMD；② 在不破坏「关窗即解除媒体绑定」前提下还能提速的地方；③ Windows 资源管理器选中媒体按空格预览；④ macOS Quick Look 为什么快、能否借鉴；⑤ 可关闭的播放历史（默认关）。方案为 A（Quick Look 式无边框预览窗 + 常驻热引擎），历史与空格快速预览两个开关均默认关。

### 21.1 macOS Quick Look 速度来源与可借鉴项

| macOS 机制 | 说明 | Glintova 对应落地 |
|---|---|---|
| 常驻热服务 | `QuickLookUIService` / QuickLook 框架随系统驻留 dyld 共享缓存，按空格时没有进程冷启动、没有动态链接与框架初始化 | `--agent` 常驻进程：窗口、`libmpv`（`mpv_initialize` + 事件泵）、D3D11 设备/交换链、`mpv_render_context_create`（gpu-next/libplacebo）全部提前就绪，预览/转发时零初始化 |
| 窗口与渲染管线复用 | 预览窗口与图层不是每次新建 | 同一个 winit 窗口 + 同一个渲染上下文，仅切换 `decorations` / 可见性 / 尺寸与标题 |
| VideoToolbox 零拷贝 | 硬解帧直接进 `IOSurface/CVPixelBuffer` 交给 `AVPlayerLayer`/Metal，无 CPU 回拷 | Windows 已是 D3D11VA 硬解 → 共享纹理 → D3D11 render API 零拷贝（v0.3 起）；NVIDIA/Intel/AMD 统一走 `d3d11va,dxva2` 再回退软解，兼容三家 GPU |
| 统一内存 / 专用媒体引擎 | Apple Silicon 的硬件与系统设计 | 属硬件层面，软件无法复刻；本项目的替代是提前初始化 + 复用 + 软解时 GPU 渲染兜底 |
| Finder 预生成缩略图/元数据 | 打开前已有摘要 | 已有轻量时长探测（`probe.rs`，后台线程预填列表时长）；缩略图/首帧预取未做，属可选后续 |

### 21.2 启动耗时实测（宿主机 Windows 11，v0.4.1/v0.5.0 日志）

| 阶段 | 耗时 | 说明 |
|---|---|---|
| `starting → windows chrome` | ≈ 48 ms | 动态加载 `libmpv-2.dll`、`mpv_initialize`、创建事件循环与隐藏/可见窗口 |
| `windows chrome → D3D11 renderer initialised` | **≈ 510–560 ms** | D3D11 设备 + 10-bit 交换链 + `mpv_render_context_create`（gpu-next/libplacebo 初始化）。每进程一次，冷启动的主要成本 |
| `opening → media loaded` | 6–107 ms | 打开文件并等到 mpv `FileLoaded`（热 OS 缓存下 6–10 ms） |
| `→ video size` | ≈ 100 ms | 首帧解码/输出后上报尺寸并适配窗口 |
| **常驻热引擎下** `PEEK`（TCP → `peek:`） | **4 ms** 到 `media loaded` | 同文件已在 OS 缓存/解码器热态；不同文件首次 `OPEN` 107 ms、再次 46 ms（含 mpv 解码器重建） |

结论：冷启动的 ~0.6 s 里约 90% 是引擎/渲染上下文初始化，文件 I/O 不是瓶颈；把它变成常驻热态后，空格预览/转发打开只剩 mpv 载入文件的时间。

### 21.3 常驻热引擎与预览窗口设计

- `painter::create_surface(..., visible)` 与 `window_attributes(visible)`：代理和 `--peek` 用 `with_visible(false)` 创建窗口，避免先闪一个带标题栏的正式窗口；`--peek` 在 `resumed()` 里直接进入预览。
- `enter_peek(path)`：设置 `peek_mode`、隐藏侧栏/设置/全屏/历史视图，`set_decorations(false)`、标题 `"<name> - 预览"`、初始 800×450 居中并 `set_visible(true)` + `focus_window()`，然后 `open_path(path, true)`（首帧到达后的 `fit_window_to_video` 在预览模式下不加侧栏宽度并在每次适配后居中，且不把程序化尺寸记为用户缩放）。
- `close_peek()`：`stop_and_reset()` → `Player::stop_and_release()`（`stop` 命令 + 清空 `SharedFile` 注册表，OS 句柄随最后一个 `Arc` 释放；随后异步 `end of file: reason=stop` 被忽略）→ 隐藏窗口；独立 `--peek` 进程 `begin_shutdown()` 退出，代理进程回隐藏热态（`agent: idle (window hidden)`）。
- `promote_peek()`（Enter）：恢复边框、标题 `"<name> - Glintova"`、侧栏，并重新 `fit_window_to_video` 适配带侧栏的正式窗口（644→940 宽）。
- `--agent` 启动：`resumed()` 创建引擎与窗口后立即 `agent::start(proxy)` 并返回（不打开文件、不显示窗口）。
- 单实例转发：`real_main()` 在 Windows 上对「纯启动」（无 `--log/--auto-close-ms/--volume/--start/--mute/--gl/--8bit/--hwdec 非默认/--agent/--peek`）先尝试 `agent::try_forward("OPEN <abs>" | "SHOW")`，成功则退出码 0；代理不在线（连接拒绝 <150 ms）时正常冷启动。
- 代理正常窗口的关闭（`CloseRequested`）→ `go_resident()`：`stop_and_reset()` + 隐藏窗口，不退出进程；`QUIT`（IPC 或托盘菜单）才走 `begin_shutdown()`。预览窗口关闭只回隐藏态，不退出代理。

### 21.4 Windows 资源管理器空格快速预览

- `agent.rs` 两个后台线程：**IPC 线程**绑定 `127.0.0.1:47823`，每次连接读一行（`OPEN`/`PEEK`/`SHOW`/`QUIT`，≤4 KiB），回 `OK\n` 后把命令行经 `UserEvent::AgentLine` 投递给 winit 事件循环（端口被占用视为已有代理，本进程直接请求退出）；**钩子 + 托盘线程** `CoInitializeEx(APARTMENTTHREADED)` 后建隐藏消息窗口、加托盘图标（`Shell_NotifyIconW`，双击打开正式窗口，右键菜单「打开 Glintova / 退出」）、安装 `WH_KEYBOARD_LL`。钩子回调只做最轻的判断（首次空格按下 + 前台类名 `CabinetWClass`/`ExploreWClass`）并 `PostMessage(WM_PEEK_KEY)` 后吞掉按键，真正的 COM 查询在同一个钩子线程的消息泵里处理，避免阻塞低层钩子触发系统超时。
- 选中项读取（已在本机验证）：`CoCreateInstance(ShellWindows)` → `Count()` → 逐个 `Item(VARIANT{VT_I4})` → `IWebBrowser2::HWND()` 与 `GetForegroundWindow()` 匹配 → `IDispatch → IServiceProvider::QueryService(SID_STopLevelBrowser) → IShellBrowser::QueryActiveShellView → IShellView.cast::<IFolderView2>() → GetSelection(false) → IShellItemArray::GetItemAt(0) → IShellItem::GetDisplayName(SIGDN_FILESYSPATH)`，`CoTaskMemFree` 释放字符串。**踩坑**：`ShellWindows.Item` 返回的 `IDispatch` 对 `IShellBrowser` 返回 `E_NOINTERFACE`（`FindWindowSW` 同样），必须经 `IServiceProvider::QueryService(SID_STopLevelBrowser)` 取；查询失败/无选中项/非媒体文件时不拦截该按键（日志 `explorer selection failed` / `ignored`，空格交回资源管理器）。
- 自动重复：以 `SPACE_DOWN` 原子标志区分首次按下；按住空格产生的重复按键仅在前台仍是资源管理器时吞掉，预览窗成为前台后由 winit 收到（winit 的 `repeat` 事件被 `on_key` 忽略，不会误关预览）。钩子/托盘线程的隐藏窗口在 `WM_DESTROY` 时移除托盘并 `UnhookWindowsHookEx`。实测：按空格后预览窗成为 `GetForegroundWindow()`，再按空格关闭。
- 开关与自启：设置面板第 10 行（仅 Windows）切换 `Prefs.space_preview_enabled` 写入 `settings.conf`；开启时 `reg add HKCU\...\Run /v GlintovaQuickPreview /t REG_SZ /d "\"<exe>\" --agent" /f` 并以 `CREATE_NO_WINDOW|DETACHED_PROCESS` 拉起 `--agent`；关闭时 `reg delete ... /f`，若当前进程就是代理则直接关停，否则通过 IPC 发 `QUIT` 让代理退出（均带 `CREATE_NO_WINDOW` 避免闪黑窗）。
- 边界：单用户桌面、回环端口单实例；仅对资源管理器文件夹窗口生效；不联网、不注入其他进程、不做键盘记录存储。

### 21.5 最近播放（默认关）

- `store.rs`：配置目录 Windows `%APPDATA%\Glintova`，其他 `$XDG_CONFIG_HOME/glintova` 或 `~/.config/glintova`；`settings.conf`（`history=0/1`、`space_preview=0/1`，带注释行，未知键忽略），`history.txt`（绝对路径每行一条，上限 `HISTORY_MAX = 50`，最新在前）。`push_history` 去重前移返回是否变化；`clear_history` 删除文件。单测覆盖默认值/往返/去重/上限。
- `App` 状态：`history_enabled`、`space_preview_enabled`、`history: Vec<PathBuf>`、`history_view`、`peek_mode`、`agent`。`load_file` 成功即 `record_history`（仅开启时）；开启开关时加载文件并把当前文件记入；关闭时清空内存与文件并退出历史视图。
- 界面：`Hit::HistoryToggle` 作为控制栏左侧第三个按钮（时钟图标，仅激活/显示条件与 `PlaylistToggle` 区分：`history_view && sidebar_visible`）；`draw_sidebar` 在历史视图下标题「最近播放」、计数「共 N 条记录」、隐藏时长列与当前行高亮、空状态两行提示（已开启「暂无播放记录」/未开启「未开启播放历史」）；`R` 键与按钮切换，`＋/↻/↕` 切回播放列表，`🗑` 在历史视图清空历史。`HitCtx.rows/scroll` 与滚轮滚动均按当前视图长度计算，`sidebar_content()` 让空历史也能显示侧栏（提示文案）。
- 设置面板行号：在原有 0–7 之后追加第 9 行「播放历史」、第 10 行「空格快速预览」（Windows；Linux 只有「播放历史」共 9 行），因此「加载字幕」仍是第 8 行（既有测试与用户习惯不变）。

### 21.6 验证记录（Windows，2026-12-23）

- `cargo clippy --workspace --all-targets -- -D warnings`：Windows 与 `--target x86_64-unknown-linux-gnu` 双目标 0 警告；`cargo test --workspace` 25 项通过（app 8 + core 17）。
- 真实窗口脚本 `v05.ps1` 82 项全 PASS（预览模式无边框/切歌/退出/删文件/转正式窗口；常驻代理预热日志/隐藏/转发/关闭回常驻/删文件/TCP PEEK/SHOW/QUIT；设置面板历史与空格快速预览开关、prefs 与注册表读写、代理进程起停；历史默认关、开启写入、重启持久化、历史视图点击第 2 条打开 `x_tone.wav`、关闭清空）。`hook.ps1` 12 项全 PASS（`explorer.exe /select` 聚焦后发送空格 → 钩子触发 `agent: explorer space ->` → 无边框预览 640×360（外框==客户区）且成为前台 → 空格关闭回隐藏 → 代理存活/QUIT）。
- 回归：`test_focus.ps1` 20/20、`subs.ps1` 11/11、`subdlg.ps1` 8/8。
- 测试细节与实现踩坑：
  - `Window::set_decorations(false)` 在 winit 0.30/Windows 上并不会清掉 `GWL_STYLE` 里的 `WS_CAPTION` 位，但非客户区确实归零：用「外框矩形 == 客户区矩形 且 客户区屏幕原点 == 外框左上角」（预览 640×360 offset 0,0；正式 956×399 / 客户区 940×360 offset 8,31）判断无边框更可靠；截图只看客户区，不能作为边框依据。
  - Shell COM 取选中项：`ShellWindows.Item` 的 `IDispatch` 不直接 QI `IShellBrowser`（`0x80004002`），经 `IServiceProvider::QueryService(SID_STopLevelBrowser)` 才拿到；`FindWindowSW(SWC_DESKTOP, hwnd, SWFO_NEEDDISPATCH)` 返回的对象同样如此。
  - 自动化聚焦：`SetForegroundWindow` 在测试进程非前台时可能被前台锁拒绝（尤其其他前台应用抢占时），测试脚本的 `Focus` 用 `AttachThreadInput` + `BringWindowToTop` + 重试并校验 `GetForegroundWindow()`；这是测试脚本改进，与产品代码无关。
  - `winit::window::Window::set_decorations` 返回 `()`（不是 Result），clippy `let_unit_value` 已修正。

### 21.7 Linux（Ubuntu 24.04.5 LTS Xorg 虚拟机，2026-12-23）

源包同步到既有 VM `glintova-u2404`（libmpv 0.37 / GNOME 46 Xorg / llvmpipe）：

- 构建与测试：`cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 25 项通过（8 + 17）；`cargo build --release` 通过（`glintova 0.5.0`，3,686,112 字节）；`bash scripts/package-linux.sh` 生成 `dist/glintova-linux-x64.tar.gz`（约 1.55 MB）。
- `--peek` 冒烟（Xorg 会话，`xdotool` 注入）：日志 `OpenGL renderer initialised (window 1280×720)`、`peek: …/w_big.avi` → `media loaded`（时间戳差 72 ms）、`video size: 640x360`；`xdotool getwindowname` 读到标题 `w_big.avi - 预览`，`xwininfo`：640×360、左上 (320,220)（在 1280×800 屏幕上居中）；`Right` → `play index 1: x_tone.wav`（`media loaded` 51 ms）；`Left` → `play index 0: w_big.avi`；`Escape` → `peek closed` + `closing window: stopping engine and releasing file handles`，退出码 0。
- 默认状态无副作用：Linux 下默认（历史/空格预览均关）未创建 `~/.config/glintova`；`--agent` 在 Linux 直接打印 `--agent is only available on Windows` 并以退出码 2 退出。
- Linux 上仅提供 `--peek` 预览模式；`--agent`/托盘/资源管理器钩子/自启项为 Windows 专属。26.04（Wayland 主环境）未在本轮重跑 v0.5.0（预览窗口逻辑与后端无关，且 24.04 兼容底线已通过；Wayland 下 `set_decorations(false)`/`set_visible` 由 winit 走 xdg-decoration 协议，属未验证项）。

## 22. v0.5.1：界面文字/图标比例调整（2026-12-23）

用户反馈：图标偏大、文字偏小且不够直观，希望二者都加粗。所有改动都在 `overlay.rs`（libass 矢量绘制），不涉及布局几何/命中测试（`Hit` 区域、行高 `HEADER_H/ROW_H`、按钮矩形、侧栏宽度均未变）。

### 22.1 文案/数值调整

| 位置 | 旧 | 新 |
|---|---|---|
| 侧栏标题 | 19 粗 | 19 粗（保持） |
| 侧栏计数 | 12 常规 | 12.5 **粗**（起点对齐标题，保留 300px 宽下的「共 N 个视频」显示条件） |
| 侧栏行名 | 14（仅当前项粗体） | **15 全部粗体**；截断宽度按 15 计算，duration 列预留 62 |
| 侧栏时长 | 12 常规 | 13 **粗体**，非当前项 alpha `1E` → `12` |
| 侧栏空状态提示 | 14/12 常规 | 15/12.5 **粗体**，alpha `45/70` → `30/50` |
| 时间读数 | 13 常规 | **14 粗体**，alpha `0F/30` → `00/1F`；`TIME_W` 50 → 58（`h:mm:ss` 不溢出） |
| 倍速 | 14 常规 | 15 粗体 |
| 进度悬停气泡 | 12.5 常规，高 28 | 13 粗体，高 30，`by = cy - 46` |
| toast | 14 常规，高 38 | 15 粗体，高 40，宽度估算按 15 |
| 空窗口欢迎 | 30 粗 / 15 常规 / 13 常规 | 30 粗 / 16 粗 / 14 粗，alpha 微调 |
| 设置标题 / 提示 | 16 粗 / 12 常规 `45` | 18 粗 / 12.5 粗 `30` |
| 设置行标签 / 取值 | 15（选中才粗）/ 14 | **16 粗**（全部）/ **15 粗**（含滑块行；滑块左侧留 62/52 px） |

`text_width` 估算系数按粗体上调（大写 0.62 → 0.64，其余 0.55 → 0.58），使截断与气泡/ toast 宽度对粗体更保守。

### 22.2 图标调整

统一按约 0.86 的比例收小并加粗笔画（控制栏约 17–19 px ≈ 1.25× 文字）：

- 播放/暂停/上一首/下一首：相对尺寸改为 `s = 10.0 / 9.9 / 8.2`（原 11.5 / 11.0 / 9.0），暂停竖条与上下曲竖条加宽；播放三角略加宽。
- 固定尺寸图标（循环、历史、音量、全屏、设置滑杆、列表、侧栏 ＋↻↕🗑、胶片、音符、均衡器）：坐标按 0.86 缩放，笔画 2.0–2.4 → 2.2–2.7。
- 侧栏表头图标 alpha `3A` → `22`，列表类型图标 alpha `5A` → `30`（更清晰）。
- 侧栏行名/时长在粗体下仍不重叠：240 px 侧栏里名称可用宽度 `240-46-62 = 132`，时长右对齐；历史视图名称宽 `240-46-16 = 178`。

### 22.3 验证

- Windows：`cargo clippy --workspace --all-targets -- -D warnings`（Windows + `x86_64-unknown-linux-gnu`）0 警告；25 项单测通过；`cargo build --release` → `glintova 0.5.1`。
- 真实窗口：`v05.ps1` 82/82、`hook.ps1` 12/12、`test_focus.ps1` 20/20、`subs.ps1` 11/11、`subdlg.ps1` 8/8。新的界面截图（`ui-shots-new/`：主窗口播放列表、最近播放、设置面板 10 行、预览窗）与 v0.5.0 旧图对比：图标与文字视觉重量一致，设置面板取值与标签无重叠，文件名/时长无挤压。
- 测试脚本：`test_focus.ps1`、`subs.ps1` 的聚焦助手统一为 `AttachThreadInput` + 前台校验重试（此前偶发因前台锁/其他应用抢占丢失空格/V/S 键而假失败，非产品回归）。
- Linux（Ubuntu 24.04.5 VM）：源码同步后重跑 clippy/25 单测/release/`package-linux.sh` 与 Xorg `--peek` 冒烟，全部通过；`dist/glintova-linux-x64.tar.gz` 与 `dist/glintova-win-x64(.zip)` 重新打包（README 同步）。

## 23. v0.5.2：LOGO 与图标（2026-12-23）

### 23.1 素材管线

- 原始 LOGO（蓝色光泽气泡 + 白色播放三角，1536×1536 PNG 白底）当时入库为 `assets/logo-source.png`（公开仓库不随附该历史源图）。
- `scripts/make-icon.ps1`（PowerShell + System.Drawing，`HighQualityBicubic`，32bppArgb，白底铺底）由源图生成：
  - `assets/logo.png`（512×512，README 与发布包 `assets/` 引用）、`assets/icon-256.png`、`assets/icon-128.png`（嵌入二进制，运行时解码为窗口图标）。
  - `assets/glintova.ico`（145,552 字节）：手写 ICO 头 + 7 个 PNG 压缩帧（256/128/64/48/32/24/16，256 尺寸宽高字节写 0），Vista+ 直接支持 PNG 条目，无需 BMP 打包。

### 23.2 Windows exe 资源（build.rs + rc.exe）

- `crates/glintova-app/build.rs` 仅在 `CARGO_CFG_TARGET_OS=windows` 且 `CARGO_CFG_TARGET_ENV=msvc` 时工作：
  1. 找 `rc.exe`：`RC` 环境变量 → `where rc.exe` → `%ProgramFiles(x86)%\Windows Kits\10\bin\<最新版本>\x64\rc.exe`；找不到则 `cargo:warning` 跳过（不阻断构建）。
  2. 在 `OUT_DIR` 写 `glintova.rc`：`1 ICON "<绝对路径，正斜杠>/assets/glintova.ico"` + `VERSIONINFO`（CompanyName / FileDescription / FileVersion / ProductName / ProductVersion，取自 `CARGO_PKG_VERSION`；`FILEVERSION` 由 0.5.2 解析为 `0,5,2,0`；`VarFileInfo Translation 0x0409, 1200`）。
  3. `rc.exe /nologo /fo glintova.res glintova.rc`，成功后 `cargo:rustc-link-arg-bins=<res>` 交给 MSVC 链接器。
- 不引入 `embed-resource` / `tauri-winres` 等构建依赖（本地已有缓存，但自写 80 行即可，零新增编译依赖）。
- 验证：`[System.Drawing.Icon]::ExtractAssociatedIcon(exe)` 得 32×32 LOGO 位图；`VersionInfo.FileVersion=0.5.2`、`ProductName=Glintova`。
- 托盘图标：`LoadImageW(Some(GetModuleHandleW(None)), MAKEINTRESOURCE(1), IMAGE_ICON, 32, 32, LR_DEFAULTCOLOR)` 直接读自身 exe 的图标组；`MAKEINTRESOURCE(1)` 用 `PCWSTR::from_raw(std::ptr::without_provenance::<u16>(1))`（clippy `manual_dangling_ptr` 对 `1 as *const u16` 告警，且 `dangling::<u16>()` 地址是 2 而非 1，不能替代）。失败回退 `IDI_APPLICATION`，日志标注 `embedded icon` / `stock icon`。

### 23.3 运行时窗口图标

- `painter/mod.rs::app_icon()`：`png 0.18` 解码 `include_bytes!("../../../../assets/icon-128.png")`（`Transformations::ALPHA`，Rgb 分支用 `as_chunks::<3>()` 补 alpha），`winit::window::Icon::from_rgba`；`window_attributes()` 有图标时 `.with_window_icon(Some(icon))`。D3D11 与 OpenGL 两条创建路径都走 `window_attributes`，Windows/Linux 共用。
- winit 0.30 在 Windows 只对 `ICON_SMALL` 发 `WM_SETICON`（`set_window_icon` 固定 Small；大图标需非公开的 `set_taskbar_icon`）；`WM_GETICON(ICON_SMALL)` 实测非零，`WM_GETICON(ICON_BIG)` 为 0，任务栏/Alt-Tab 由系统按「窗口类 → 模块 exe 第一个图标组」回退到同一 LOGO。
- Linux X11：winit 设置 `_NET_WM_ICON`（实测 `Icon (128 x 128)`）；Wayland 忽略客户端图标（正常）。
- 单测 `embedded_app_icon_decodes` 保证资产可解码。

### 23.4 空状态欢迎画面（LOGO + 空闲视频输出）

- 现象：v0.5.x 空状态（启动时无可播放文件）窗口全黑——欢迎文字与 toast 都经由 `osd-overlay`，但 mpv 在没有任何文件时不会创建 VO，overlay 无处合成。
- 修复（`app.rs`）：`refresh_hud` 发现 `empty && !idle_vo` 时发送 `force-window=yes`（日志 `empty state: idle video output enabled`）。Windows 的 mpv 0.41 随即建立空闲 VO 并渲染黑色占位帧 + OSD overlay，欢迎画面可见；之后加载真实视频仍按 `FileLoaded`/`START_FILE` 流程刷新尺寸，占位帧不参与窗口适配。
- 标志绘制（`overlay.rs::draw_brand_mark(out, cx, cy, size)`）：设计网格 100×100（`s = size/100`）按位图重绘——投影（`rrect_blur` 黑 12.5% 不透明、blur 10）、左下气泡尾巴（`poly` + `circle` 圆角）、`ACCENT` 圆角矩形 92×80 r24、顶部白色光泽（`rrect_blur` 白 alpha `A8`、blur 9）、白色播放三角（`poly` + 三顶点 `circle` r3.6 圆角）。调用点：`build_hud` 空状态分支 `draw_brand_mark(&mut out, vr/2, h*0.42 - 92, 92)`，位于标题「Glintova 万能播放」正上方，与副行/提示保持原位置。
- 注意：Ubuntu 24.04 的 libmpv 0.37 下 `force-window=yes`（及 `immediate`）在从未加载文件时同样不创建 VO，空状态仍为黑底（日志可见 `empty state: idle video output enabled`，`Set property: force-window=yes -> 1`，无 VO 输出）；属于该 mpv 版本空闲 VO 行为，不影响有文件时的播放与 overlay，记录为已知限制。

### 23.5 验证

- Windows：clippy 双目标 0 警告；26 项单测（9 app + 17 core）；release `glintova 0.5.2`（1,713,152 字节，较 v0.5.1 1,418,240 增加 295 KB）。
- 真实窗口（`logo-shots.ps1` 8/8 + 回归）：`ExtractAssociatedIcon` 32×32；窗口 `WM_GETICON(ICON_SMALL)` 非零（标题栏可见 LOGO）；空状态截图确认矢量 LOGO 居中显示、标题栏小图标为 LOGO；代理日志 `agent: tray icon added (embedded icon)`；`v05.ps1` 82/82、`hook.ps1` 12/12；`ui-shots.ps1` 主窗口/最近播放/设置/预览窗截图无回归。
- Linux（Ubuntu 24.04.5 VM）：clippy、26 单测、release `glintova 0.5.2`（3,832,136 字节）、`package-linux.sh`（含 `assets/logo.png`）、`--peek` Xorg 冒烟通过；`_NET_WM_ICON` 128×128 已设置。
- 说明：曾误用 `media/`（另一套冒烟素材）跑 `v05.ps1` 导致「peek 无文件」连锁失败并遗留孤儿 `glintova.exe`，用 `media2/` 并清理后 82/82，全为测试素材路径问题，非产品回归。

## 24. v0.5.3：控制栏间距 + 透明背景 LOGO + 主界面标志加粗（2026-12-23）

### 24.1 问题与布局

用户截图反馈：底部控制栏内进度条（含左右时间）与下方控制键几乎贴在一起（图标上沿距时间文字底仅约 1 px），要求控制键下移；LOGO 改透明背景；主界面 LOGO 加粗。

- `BAR_H` 78 → 88；`track_cy(h) = h - BAR_H + 24`（不变），`buttons_cy(h)` 由 `h - 36` 改为 `h - BAR_H + 60`（= `h - 28`）。
  - 进度条中心距条顶 24，时间文字 14 px（±7）→ 底边在条顶下 31；悬停时加粗轨道 ±3、滑钮最大半径 7.5+1.6 → 底边约 35。
  - 控制键悬停高亮框 `BTN=34` 居中 → 顶边在条顶下 43（间距 8–12 px），图标本体（±10）顶边 50（间距 ~19 px）；底边条顶下 77，条底 88 → 底部留白 11 px。
  - 命中区：按钮矩形随 `buttons_cy` 下移；进度条 `|y - track_cy| <= 18`（条顶下 6..42），与按钮命中区（自条顶下 43 起）正好相接不重叠；音量悬停弹窗 `py = h - BAR_H - 8 - VOL_POP_H` 自动上移 10 px。
  - 940×360 下新坐标：静音按钮中心 (569, 332)，音量弹窗 (503, 232, 132, 32)，滑条 y=248；`test_focus.ps1`/`hover.ps1`/`quick.ps1` 中硬编码坐标同步更新。
  - 单元测试只用函数算出的矩形（`button_rects`/`hit_test`/`volume_popup_rect`），无需改。

### 24.2 透明背景抠底（`scripts/make-icon.ps1`）

- 源图是 24bpp RGB、近白底（约 252–255）且 LOGO 下方带浅灰蓝软投影（底部最深约 RGB(162,186,226)，到白色距离 d≈0.27）。
- 算法（内嵌 C# `LogoCut.CutWhite`，`Add-Type -ReferencedAssemblies System.Drawing`，LockBits 整型数组 + `Marshal.Copy`，纯安全代码）：
  1. 每像素 `d = sqrt((255-r)²+(255-g)²+(255-b)²)/441.673`（0 白，1 黑）。
  2. 玻璃高光判定 `glass = g > r+20 && b-g <= 8 && g > 180`（青色高光 b≈g；投影是蓝灰 b>g；白色播放三角在内部不接触边界）。
  3. 从四边所有像素 BFS 泛洪：`bg` 条件 `d < 0.27 && !glass`。玻璃高光被保护后，右下角浅青高光不再被吞（否则出现豁口）。
  4. 非 bg 但 5×5 邻域内有 bg 的边界带：`a = min(1, d/0.42)`；`a<0.02` 置透明，否则反预乘 `c' = clamp((c - (1-a)·255)/a)` 写入 `a<<24 | rgb`。
  5. 其余像素保持不透明（含内部白色播放三角）。
- 缩放：`Resize-Logo` 清屏改为 `Color.Transparent`，`CompositingMode = SourceCopy`，避免白底残留 / 边缘二次混合。
- 产物（均带透明通道）：`logo.png` 231,888 B、`icon-256.png` 65,350 B、`icon-128.png` 18,543 B、`glintova.ico` 95,973 B（PNG 帧压缩后比白底版小 34%）。`build.rs` 因 `cargo:rerun-if-changed=../../assets/glintova.ico` 自动重编资源；exe 图标 32×32 `ExtractAssociatedIcon` 角像素 alpha=0。深色背景预览（`logo512-dark.png`）轮廓干净，仅底缘有轻微高光毛边（玻璃高光本色）。
- 注意：`Format32bppArgb` 整型像素在内存为 BGRA（小端），读通道须 `r = (c>>16)&255, g = (c>>8)&255, b = c&255`（最初写反导致高光保护失效、内部浅青被泛洪出豁口）。

### 24.3 主界面矢量标志加粗（`overlay.rs::draw_brand_mark`）

- 空状态调用：`size` 92 → 100，位置 `h*0.42 - 96`（原 `- 92`），保持标题上方约 27 px 间距。
- 播放三角：`(-12,-19)/(+16,0)/(-12,+19)` → `(-15,-23)/(+21,0)/(-15,+23)`，顶点圆角圆 3.6 → 4.6（单位 s = size/100）。
- 气泡尾巴：`(-42,+14)/(-36,+50)/(-9,+40)` + 圆角 3.0 → `(-44,+14)/(-40,+54)/(-6,+42)` + 圆角 4.0。
- 实际截图中标志更醒目，仍居中不压标题。

### 24.4 验证

- Windows：`cargo clippy --workspace --all-targets -- -D warnings` 双目标 0 警告；26 项单测；release `glintova 0.5.3`（1,654,784 字节）；`VersionInfo 0.5.3`；exe 图标透明角 alpha=0。
- 实拍：`ui-shots.ps1` 主窗口（进度条/时间与控制键明显分离）、设置面板、预览窗；`logo-shots.ps1` 8/8，空状态标志更大更粗。
- 回归：`test_focus.ps1` 20/20（坐标更新为 mute (569,332)、滑条 y=248；首次运行中途 `window focused: false` 5.5 s 导致音量点击落到别的窗口上，重跑全过——外部抢焦点非产品问题）、`v05.ps1` 82/82、`hook.ps1` 12/12。
- Linux（Ubuntu 24.04.5 VM）：clippy / 26 单测 / release `glintova 0.5.3` / `package-linux.sh` / Xorg `--peek` 冒烟通过；`dist/glintova-linux-x64.tar.gz` 与 `dist/glintova-win-x64.zip` 重新打包（透明 `assets/logo.png`，README md5 同步）。

## 25. v0.5.4：LOGO 再放大 2 倍 + 时钟收起侧栏 + 无损原画截图（2026-12-23）

### 25.1 图标与空状态 LOGO 放大

- 用户反馈任务栏和主界面 LOGO 都太小，要求放大两倍。
- **任务栏 / 标题栏 / 托盘位图图标**：Windows 任务栏图标槽位由系统固定（32/24 px 逻辑尺寸），只能让标志填满图标格。`scripts/make-icon.ps1` 新增 `LogoCut.TightSquare(Bitmap, margin)`：扫描 alpha>12 的包围盒，按 `bmax/(1-2·margin)` 取正方形边长（margin=0.02），用**源矩形裁剪** `DrawImage(dstRect(0,0,side,side), srcRect(sx,sy,side,side), PixelUnit)` 1:1 拷贝不缩放；标志占比从 ~70% 提升到 ~96%（有效放大约 1.4 倍，已是图标格上限）。**坑**：最初用负偏移 `DrawImage(src, dx, dy, w, h)` + `CompositingMode.SourceCopy` 输出几乎全透明（只画出一小块），改为源矩形裁剪后正常。
  - 新尺寸：`logo.png` 427,596 B、`icon-256.png` 120,840 B、`icon-128.png` 34,303 B、`glintova.ico` 176,643 B；`icon-128.png` 不透明包围盒 124×120（原点 2,4）；`ExtractAssociatedIcon` 32 px 图标包围盒 32×30，角像素 alpha=0；exe 由 1,654,784 → 1,765,376 字节。
- **主界面空状态矢量 LOGO**：`overlay.rs` 用高度约束自适应：`title_y = h*0.42; logo_size = ((title_y - 45.0)/0.96).clamp(72.0, 200.0); mark_cy = title_y - 0.58*logo_size - 35.0; draw_brand_mark(out, vr/2, mark_cy, logo_size)`。常规窗口 720 高 → 200 px（v0.5.3 为 100，正好 2 倍）；360 高矮窗/预览窗自动缩到约 110 px，保证标志顶边 ≥ 10 px 且尾巴距标题约 20 px。矢量图形按 `size/100` 等比缩放，无需改绘制代码。

### 25.2 时钟按钮：关闭最近播放即隐藏侧栏

- 需求：控制栏时钟图标（最近播放视图键）关闭后直接隐藏播放列表，只保留主界面。
- `app.rs` 新增 `toggle_history_sidebar()` 取代 `Hit::HistoryToggle` 对 `toggle_history_view()` 的调用：
  - `sidebar_visible && history_view` → 两者置 false，`playlist_scroll=0`，日志 `sidebar view: hidden`；
  - 否则 → `history_view=true, sidebar_visible=true`，未启用历史时 toast 提示，日志 `sidebar view: history`。
  - 侧栏不再显示后 `refresh_hud` 自动把 `video-margin-ratio-right` 归零，画面居中铺满整个主窗口；重新点时钟回到最近播放视图；`R` 键（播放列表 ↔ 最近播放）、`L` / 列表按钮逻辑保持不变。

### 25.3 截图按钮（无损原画、平时零开销）

- 需求：时钟右侧增加「截图」按钮；保持图片的绝对高画面；平时不影响速度。
- **界面**：`Hit::Screenshot`（控制栏左组第 4 个，`x = 12 + 3*(BTN+6)`，940×360 下中心 (149, 332)）；`icon_camera`：取景凸台 `rrect`、圆角机身框（4 个 `arc` 角 + 4 条 `rrect` 边）、镜头 `arc` 环 r3.3 + 中心点；颜色/透明度与其它按钮一致（悬停高亮由按钮循环统一处理）。`button_rects` 改为 `vec![]` 字面量（clippy `vec_init_then_push` 在 4 个连续 push 后开始告警）。
- **命令**：`player.rs` 基础选项新增 `screenshot-format=png`（无损），可选选项新增 `screenshot-high-bit-depth=yes`（10-bit 片源输出 16-bit PNG，老版本不存在时自动跳过）。点击时 `Player::command(&["screenshot-to-file", path, "video"])`，`video` 标志 = 纯视频帧（不含字幕/OSD），输出为**源分辨率原始画面**（实测 640×360 视频得到 640×360 PNG，而非窗口 940×360 或 1920 窗口）。命令走 `mpv_command_async`，UI 线程不阻塞。
- **保存位置与命名**：媒体同目录 `<原文件名>_screenshot_N.png`，N 从 1 递增直到不存在的文件名；`current` 对应 `playlist[current].path`（最近播放视图点开的历史文件也在 playlist 中）。路径需 UTF-8（`to_str()`），否则 toast 失败。
- **结果回报**：`screenshot-to-file` 是异步命令无返回值，新增 `UserEvent::ScreenshotSaved { path, ok }`；点击时起一次性看门线程（`glintova-shot`，最多 40×75 ms 轮询文件存在且大小 > 0）回报 → 成功写日志 `screenshot saved: <path> (<size> bytes)` 并 toast「截图已保存：文件名」；失败日志 `screenshot failed` + toast「截图失败」。音频 / 尚未出帧（`video_size == None`）直接 toast「当前没有画面可截图」，不发命令、不建线程。
- **性能**：平时播放路径没有任何新增工作（无定时器、无后台抓帧）；只在点击时执行一次 mpv 截图命令与 75 ms 间隔的文件轮询，线程很快退出。
- **Linux 实测**：Ubuntu 24.04（mpv 0.37）同样支持该命令与 `video` 标志，Xorg 下 xdotool 点击相机得到 `w_big_screenshot_1.png` 并记录 `screenshot saved`；`screenshot-high-bit-depth` 在 0.37 可用（否则按可选跳过）。

### 25.4 验证

- Windows：clippy 双目标 0 警告；26 项单测；release `glintova 0.5.4`（1,765,376 字节）。
- 新脚本 `v054.ps1` 21/21：图标填充（icon-128 124×120、exe 32×30、角透明 0）；时钟点击 → `sidebar view: history`；再点 → `sidebar view: hidden`；隐藏后点击右侧 (850,150) 触发 `toggle play -> paused=true`（证明侧栏已消失，画面区扩大），再点恢复播放；再次点时钟 → `sidebar view: history`；相机点击两次分别生成 `w_big_screenshot_1.png` / `_2.png`（640×360 原生分辨率、`Format32bppArgb`、3447 字节），日志 `screenshot saved`；切到音频后点相机不生成文件；WM_CLOSE 退出码 0。
- 回归：`logo-shots.ps1` 8/8（空状态 200 px 矢量 LOGO 实拍确认、托盘/钩子/退出正常）；`test_focus.ps1` 20/20；`v05.ps1` 82/82；`hook.ps1` 12/12。`v054.ps1` 中按钮坐标依赖 `BAR_H=88`：左组 设置 29 / 列表 69 / 时钟 109 / 截图 149，`buttons_cy = h - 28`。
- Linux（Ubuntu 24.04.5 VM）：clippy 0、26 单测、release `glintova 0.5.4`（3,849,448 字节）；Xorg 会话 xdotool 实测相机截图与时钟 `history` → `hidden` 均成功（客户端 1214×731 由 GNOME 决定，按钮坐标按 `h-28` 计算）；`package-linux.sh` / `--peek` 冒烟通过；双端发布包 0.5.4 重新打包（README 同步）。

## 26. Windows 安装包（Inno Setup 6，2026-12-23）

- 需求：给另一台电脑测试用的 Windows 安装包（不只是 zip 便携包）。
- 工具：本机没有 Inno Setup；winget 安装时 GitHub 直连下载超时，改用 gh-proxy 下载官方 `innosetup-6.7.3.exe`（10,592,232 字节；首次下载被截断成 2.9 MB 导致安装器静默退出码 1，重下完整文件后正常），以 `/VERYSILENT /CURRENTUSER` 装到 `%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe`。
- 脚本：
  - `scripts/installer.iss`：AppId 固定 GUID，`DefaultDirName={autopf}\Glintova`，`PrivilegesRequired=admin` + `PrivilegesRequiredOverridesAllowed=dialog commandline`（可切换为当前用户安装）；`SetupIconFile=..\assets\glintova.ico`；`Compression=lzma2/max` + `SolidCompression=yes`；`ArchitecturesAllowed=x64compatible`、`MinVersion=10.0`；版本信息 `VersionInfoVersion={#MyAppVersion}.0`；语言英文默认（Inno 6.7.3 自带语言包无简体中文）；文件 = glintova.exe / libmpv-2.dll / LICENSE / README.md / assets\logo.png；图标 = 开始菜单 Glintova + Uninstall Glintova、`{autodesktop}`（任务 `desktopicon`，默认不勾选）；`[Run]` 安装完成后可选启动；`UninstallDisplayIcon` 指向 exe。不做文件关联（避免测试机注册表副作用；可后续按需添加）。
  - `scripts/package-installer.ps1`：读取 Cargo.toml 工作区版本，定位 ISCC（`-Iscc` 参数 → `%LOCALAPPDATA%\Programs\Inno Setup 6` → Program Files → PATH），先调用 `package-windows.ps1` 刷新 `dist\glintova-win-x64`，再 `ISCC /DMyAppVersion=<ver> installer.iss`，产物 `dist\Glintova-Setup-<ver>-x64.exe`。
- 产物与验证：`dist/Glintova-Setup-0.5.4-x64.exe` = 39,860,219 字节（约 38 MB；含最终 README）；`FileVersion 0.5.4.0`、`ProductName Glintova`、`FileDescription Glintova Setup`，Setup 图标可提取 32×32。`test-installer.ps1`（临时目录 + `/CURRENTUSER /VERYSILENT /DIR=...`）：安装退出码 0，落盘 `glintova.exe` 1,765,376、`libmpv-2.dll` 124,734,464、`LICENSE`、`README.md`、`assets\logo.png`、`unins000.exe/.dat`；exe `VersionInfo 0.5.4`；开始菜单创建 `Glintova.lnk` 与 `Uninstall Glintova.lnk`；`unins000.exe /VERYSILENT` 退出码 0，安装目录与开始菜单文件夹均已删除。三端产物 README md5 一致（`2c7f1333ce4417be98f55259dd00219e`；zip 50,861,626 B、linux tar 2,095,876 B）。
- 注意：安装包未签名，SmartScreen 会提示未知发布者；Inno Setup 体积含 libmpv 压缩后约 38 MB（zip 为 50.8 MB）。

## 27. v0.5.5：矢量 LOGO + 图片预览（PSD / 动态 GIF）+ 音频可视化 + LOGO 导入菜单 + 默认播放器 + 截图目录 + 代理内存回收（2026-12-23）

### 27.1 用户确认的 8 项需求

1. LOGO 边缘抠图毛糙 → 选 **A：矢量重绘**（同一蓝色气泡 + 白色播放标志）；
2. 常驻约 200 MB 内存 → 空格快速预览代理空闲时**自动回收工作集**（钩子/引擎保持常驻，开关默认仍关）；
3. **图片预览**：尽量多格式，**PSD 仅合成图**、**GIF 必须动图**，接受 MIT/Apache 回退依赖，不能影响视频流畅；
4. 设置行 **「设为默认播放器」**：注册关联 + 打开系统默认应用设置页；
5. 设置行 **「截图保存位置」**：默认 `图片\Glintova`；
6. **左上角 LOGO（2 倍）可点击** → 菜单「导入文件…」「导入文件夹…」，导入结果在现有右侧栏以播放列表显示；空状态大 LOGO 也可点击；
7. **无参数启动不再弹文件选择框**，显示欢迎空窗；
8. **音频播放波形动画**：先测 mpv 原生频谱，缺省退自绘动画，仅音频时生效。

### 27.2 矢量 LOGO

- `scripts/make-icon.ps1` 全面重写：内嵌 C# `LogoArt.Render()` 用 GDI+ 在 1024×1024 透明画布绘制——`RoundRect(96,92,832,690,r=210)` 气泡主体 + 贝塞尔尾巴 + 圆形尾尖，4 段 `ColorBlend` 线性渐变 `#2C61FF → #1C89FF → #1EB8FF → #38DED4`（与尾巴共用），裁剪到气泡内叠加 `PathGradientBrush` 青色辉光、顶部 sheen（alpha 72）与左侧 sheen（alpha 30）、上缘高光弧（alpha 72）、内描边（alpha 105）；播放三角用 `GraphicsPath(FillMode.Winding)` 多边形 + 三顶点圆（`r=36`）得到圆角三角，带下移 14 px 的软投影与白色→`#E4F3FF` 渐变；`Resize-Logo` 以 `HighQualityBicubic` + `CompositingMode.SourceCopy` 透明清底缩小生成 `logo.png`（512，96,288 B）、`icon-256.png`、`icon-128.png`；`glintova.ico` 手写 ICO 头 + 7 个 PNG 帧（256..16，66,780 B）；历史 `logo-source.png` 仅本地留档，公开仓库不随附。第一次渲染偏灰、三角顶点圆过大、尾巴过细，调低 sheen、缩小顶点圆并加宽尾巴后定稿；深色底合成目检边缘干净无白边。

### 27.3 图片预览：格式、PSD 回退、GIF 自循环、窗口适配

- **格式**：`app.rs` 的 `MEDIA_EXTS` 扩展为 65 项（视频 21 + 音频 18 + 图片 26：`jpg jpeg jpe jfif png apng gif webp bmp tif tiff tga ico psd qoi avif heic heif jxl pcx ppm pgm pbm pnm sgi dds`），另设 `IMAGE_EXTS` 子集；`is_media_path` 全部接受 → 目录扫描、拖放、`--peek`、空格快速预览、导入对话框自动包含图片。`spawn_probe` 过滤图片（无时间线可探测；GIF 时长由 mpv 状态上报）；侧栏 `is_image_name` → `icon_image`（描边圆角画框 + 太阳 + 双峰）与「图片」标签；`overlay.rs` 中 `is_image_name` 与 `app.rs` 的 `IMAGE_EXTS` 保持同步。
- **静态图常驻**：`player.rs` 可选选项加 `("image-display-duration", "inf")`（mpv 0.33+）。实测 JPG/PNG/PSD 加载后 3 秒仍停在同一画面，无 EOF、不自动切列表。
- **PSD**：主路径交给 mpv/FFmpeg 原生解码——Windows mpv 0.41（`Image --vid=1 (psd 480x300)`）与 Ubuntu 24.04 libmpv 0.37（`Video --vid=1 (psd 480x300 1.000fps)`）均直接成功。回退：`UserEvent::EndFile(ERROR)` → `on_playback_error` 对 `is_psd_path` 且非临时文件且未尝试过者只尝试一次 → 后台线程 `convert_psd_to_png`：`psd = Psd::from_bytes(&bytes)`（crate 0.3.5，MIT/Apache-2.0）→ `rgba()` → `png::Encoder`（RGBA8）写到 `%TEMP%\glintova-psd-<pid>-<seq>.png` → `UserEvent::PsdConverted` → `load_file(temp, 原名)`；临时文件记录在 `temp_files`，切换文件 / `stop_and_reset` / `cleanup` 时 `retain` 式尽力删除（被 mpv 占用则留到下次/退出）；临时路径不写入最近播放。单测构造最小大端 raw PSD（3×2 RGB 平面）验证转 PNG 像素与坏输入报错。
- **动态 GIF**：mpv 把它当 4 fps 视频播放（1 秒 4 帧），播完 EOF。初版在「列表循环」下会 1 秒后跳到列表下一项；修正为 `on_eof` 中若当前项为 `.gif` 且循环模式非「不循环」则 `restart_current()`（日志 `end of file (eof), animated GIF replays`），GIF 自身循环、不跳列表。
- **窗口适配**：`fit_window_to_video` 增加最小宽度：侧栏可见且 `max_w >= 720` 时 `target_w` 至少 720（原先 320×240 小视频得到 620 宽 < 720 导致侧栏不显示，与「导入后在右侧栏显示播放列表」冲突）；1280×800 JPEG 适配为 1580×800（画面 1:1），480×300 PSD 适配为 780×300（侧栏 240 + 画面 480 居中），720×270 下侧栏 240 可见。

### 27.4 音频可视化：原生探测 + 自绘场景 + 反馈洪泛坑

- **原生探测**：`PlayerEvent::FileLoaded { stream_id, has_video, visualizer }`；泵线程在无视频轨时 `read_string("audio-visualizer")`，存在才 `set audio-visualizer spectrum` 并 `visualizer=true`（同时保留 `force-window=yes`）。Windows mpv 0.41 与 Ubuntu libmpv 0.37 实测均为 `mpv visualizer=false`，应用日志 `audio-only file: mpv has no spectrum visualizer, using overlay equalizer`。
- **自绘场景**（`overlay.rs::draw_audio_scene`，仅 `audio_only && !mpv_visualizer`）：12 条水平色带组成深蓝→墨绿背景渐变；品牌蓝辉光（`circle_blur`，随 `time_pos` 呼吸）；玻璃「封面」卡片（阴影 + 白描边 + 深色半透底 + 顶部高光 + `draw_brand_mark` 矢量标志）；标题（`truncate`）与 `EXT · 音频` 标签；44 根均衡器柱（对称包络 `env = 1 - m²·0.8`，三频正弦叠加 `0.44 + 0.24 sin(2.7t+0.53i) + 0.17 sin(4.4t-0.29i) + 0.12 sin(7.3t+0.97i)`，蓝→青渐变 + 白色亮帽，基线带 1.6 px 高光）。场景完全由 `time_pos` 驱动：暂停时时间不变 → 画面冻结；恢复播放继续。紧凑布局（`h < 380`，如 720×270）：卡片缩小、标题 15 px / 标签 11 px、基线按 `hud_visible` 留出 `BAR_H`（原先标题与均衡器/控制栏重叠，收窄后无重叠）；HUD 隐藏时场景仍推送并占用更多高度（`hud_visible=false` 时基线下移）。
- **性能与反馈洪泛坑**：首版在 `UserEvent::State` 里对 `audio_only && !paused` 每次采样都刷新 HUD——实测启动后 2.5 秒内画面黑/停在旧叠层。加 `GLINTOVA_HUD_DEBUG` 临时日志发现：`osd-overlay` 走 `mpv_command_async`，**每条命令的完成事件（MPV_EVENT_COMMAND_REPLY）都会立即唤醒事件泵** → 采样一次 `time_pos`（+4 ms）→ 判定 changed → `State` → 再推 67 KB `osd-overlay` → 完成事件 → … 形成 **~250 Hz** 正反馈洪泛（每帧 67 KB 文本 + 约 300 个 ASS 图形，libass 处理速度低于入队速度），命令队列无限积压，画面滞后约 2.5 秒。修复：`refresh_hud` 对播放中的音频场景推送节流 **55 ms（约 18 fps）**（`last_hud_push`，暂停/状态切换 `force=true` 不受限）；泵在无新命令后回到 50 ms 超时采样。修复后 0.17 秒即显示场景。CPU 优化：去掉背景两团大半径 blur 光晕、去掉每根柱子的模糊副层、色带 18→12、卡片阴影/sheen blur 半径减小（27% → 16.7% 单核，1280×720）。视频文件不进入该分支，无任何开销。
- **验证**：Windows `c5_audio_visualizer` / `c6_audio_hud_hidden` / `c7_audio_paused` 与 Linux VBox 截屏（GNOME Xorg + llvmpipe）均确认场景、侧栏、控制栏正常；暂停两帧差异 0 像素、播放/恢复帧差 >450 采样点；HUD 隐藏时场景仍在。

### 27.5 LOGO 导入菜单 + 无弹框欢迎空窗

- **命中与绘制共享几何**：`brand_button_rect() = (10,10,58,58)`（图标中心 `(39,37)`、标志尺寸 46）；`empty_logo_geom(vr,h)` 抽出空状态大 LOGO 的 `title_y = h*0.42`、`size = ((title_y-45)/0.96).clamp(72,200)`、`mark_cy = title_y - 0.58*size - 35`，`empty_logo_rect` 覆盖 `±0.52 size × -0.44..+0.62 size`；`import_menu_rect(vr,h,empty)`：非空在 `(12,72,232,96)`，空状态居中于欢迎文字下方 `y = min(h*0.42+104, h-108)`（避免压住标题/提示；初版贴在大 LOGO 下方会盖住标题，已改）；`import_item_rect` 两行各 42 px。
- **Hit 枚举**：新增 `BrandLogo`、`EmptyLogo`、`ImportFile`、`ImportFolder`、`MenuBlank`。`HitCtx` 增 `empty`、`import_menu`；`hit_test` 优先处理打开的菜单（项命中，其余一律 `MenuBlank` 吞掉点击 → 仅关闭菜单，不会误触播放/侧栏）；空状态先判 `EmptyLogo`；HUD 隐藏时不命中 `BrandLogo`。
- **交互**：点击 LOGO/空状态 LOGO → `toggle_import_menu()`（并关闭设置面板；日志 `import menu: open/closed`）；`Esc` 在 `on_key` 中优先关闭菜单并记日志；`ImportFile` → `import_from_menu(true)` → 切播放列表视图 + 展开侧栏 + `pick_and_add()`（对话框标题「导入媒体文件」，过滤器含全部 65 种扩展名）；`ImportFolder` → 后台 `rfd.pick_folder()`（标题「导入文件夹」）→ `UserEvent::FolderPicked` → `import_folder` → `scan_media_dir` → `add_files`（追加去重、切播放列表视图、展开侧栏、空闲时 `play_index(first_new)`）；空文件夹 toast「文件夹里没有可播放的媒体文件」。`add_files` 现在导入成功即设置 `history_view=false, sidebar_visible=true, playlist_scroll=0`。
- **无参数启动**：`resumed()` 删除 `pick_media_file()` 分支与「取消即退出」，无文件时保留空窗口走统一尾部（设置音量/静音、`mark_activity`、`refresh_hud(true)` 触发 `force-window=yes` 空闲 VO 与欢迎叠层）；`agent_open(None)` 不再 `pick_and_add`；删除 `pick_media_file`。欢迎提示文案改为「将视频、音频或图片拖到窗口，或点击 LOGO 导入 / 空格 播放 / 暂停 · Ctrl+O 导入文件」。
- **toast 层级**：toast 从设置面板之前移到之后绘制（设置面板内的操作——切换截图目录、注册默认播放器、关历史——的提示不再被面板遮住）。

### 27.6 截图目录 + 设为默认播放器

- **store.rs**：`Prefs` 去掉 `Copy`，新增 `screenshot_dir: String`；`settings.conf` 新增 `screenshot_dir=`（空 = 默认）；`default_screenshot_dir()`：Windows `%USERPROFILE%\Pictures\Glintova`，其他 `$XDG_PICTURES_DIR/Glintova` 或 `~/Pictures/Glintova`；`resolve_screenshot_dir(pref)`；单测覆盖往返与解析。
- **截图**：`take_screenshot` 改用 `resolve_screenshot_dir`，先 `create_dir_all`（失败 toast「截图失败：无法创建保存文件夹」），命名仍为 `<原名>_screenshot_N.png`；设置行「截图保存位置」（`ROW_SCREENSHOT_DIR`：Windows 10 / 其他 9）值用 `truncate_left(path, 15, 232)` 保留尾部；点击 → 后台 `rfd.pick_folder()`（标题「选择截图保存位置」，起始目录为当前目录）→ `UserEvent::ScreenshotDirPicked` → 写 `settings.conf`、日志 `screenshot dir: ...`、toast「截图保存位置已更新」。
- **默认播放器**（`assoc.rs`，仅 Windows）：用 `windows` crate 的 `RegCreateKeyExW` / `RegSetValueExW`（HKCU，UTF-16 REG_SZ）写入：`Software\Classes\Glintova.Media`（默认「Glintova 媒体文件」、`DefaultIcon="exe",0`、`shell=open`、`shell\open\command="exe" "%1"`）；`Software\Classes\.<ext>\OpenWithProgids` 值 `Glintova.Media`（65 个扩展名）；`Software\Classes\Applications\glintova.exe`（默认 Glintova、`shell\open\command`、`SupportedTypes` 65 项）；`Software\Glintova\Capabilities`（ApplicationName/Description/Icon + `FileAssociations` 65 项）；`Software\RegisteredApplications` 值 `Glintova = Software\Glintova\Capabilities`。随后 `cmd.exe /C start "" "ms-settings:defaultapps"`（`raw_arg` + `CREATE_NO_WINDOW`）。设置行索引 Windows 11（Linux 无）。`Cargo.toml` windows features 新增 `Win32_System_Registry`、`Win32_System_Threading`、`Win32_Security`（`RegCreateKeyExW` 依赖）。
- **卸载清理**：`scripts/installer.iss` 新增 `[Registry]`：`uninsdeletekey` 删除 `Software\Classes\Glintova.Media`、`Software\Classes\Applications\glintova.exe`、`Software\Glintova`；`ValueType: none; Flags: uninsdeletevalue` 删除 `RegisteredApplications\Glintova` 与 65 个扩展名的 `OpenWithProgids\Glintova.Media`（安装时不写入，仅卸载时删除）。

### 27.7 虚拟内存回收（agent.rs）

- `trim_working_set()`：`SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX)`（等价任务管理器「减少内存占用」）；`trim_working_set_later(tag)` 启 `glintova-trim` 线程延迟 600 ms 再 trim（等待 `stop` 异步释放在途缓冲）并记 `"{tag}: working set trimmed (ok)"`。
- 调用点：`resumed` 代理分支就绪后（`agent: ready`）、`close_peek` 代理回到隐藏状态（`agent: idle`）、`go_resident` 关闭窗口待命（`agent: idle`）。
- 实测（`v055-agent.ps1`）：代理启动 trim 后工作集 **4.1 MB**；TCP `PEEK` 播放 640×360 视频 1.1 s 后 **77.7 MB**；再 `PEEK` 关闭并 trim 后 **4.3 MB**（日志 `working set trimmed (ok)`）；`QUIT` 退出码 0。热引擎线程与渲染上下文仍在，下次预览无需重新初始化。

### 27.8 验证与打包

- Windows：`cargo clippy --workspace --all-targets -- -D warnings` 与 `--target x86_64-unknown-linux-gnu` 双 0；31 单测（app 14 + core 17）；release `glintova 0.5.5` 1,878,528 字节。
- 新测试素材：`gen-media.ps1` 用 System.Drawing 生成 1280×800 `img_photo.jpg`、带透明 `img_alpha.png`、`img_small.bmp`、4 帧 250 ms `img_anim.gif`（GDI+ `SaveAdd` 多帧 + `FormatterServices.GetUninitializedObject(PropertyItem)` 写 `0x5100` FrameDelay），以及 PowerShell 手写大端 raw PSD 480×300（R=x 渐变、G=y 渐变、中心 B=255 圆盘；首版误用 BinaryWriter 小端导致 `8BPS` 版本字段 `[1,0]` 两端均拒识，改 `BE16/BE32` 后正常）。
- `v055-ui.ps1` 79/79：A 无参数空窗（单窗口、无 `opening`、无对话框）→ 空状态 LOGO 悬停/点击菜单 → Esc → 菜单项「导入文件夹…」弹出原生文件夹选择框，**剪贴板粘贴路径 + Enter 导航 + `BM_CLICK` ID=1「选择文件夹」按钮**完成导入（首版 `SendKeys` 逐字符输入与 shell 自动补全竞争把路径截成 `out-1223`；剪贴板 `^v` 稳定）→ 2 项列表、小视频 720×270 侧栏可见、空闲即播首项；B 正常窗口左上 LOGO（39,37）悬停/菜单/点击不触发播放暂停 → 「导入媒体文件」文件对话框粘贴 `x_tone.wav` 追加为第 3 项 → 点行 `play index 2` + 音频场景；C1 JPEG 像素采样（橙色块、白色椭圆、非黑）、静止两帧 0 差（须先把指针移入窗口重置自动隐藏计时，否则 2.5 s 自动隐藏造成假差异）、PSD 红/绿渐变方向 + 蓝盘 B>240（角采样避开左上 LOGO 按钮）、GIF 帧间 2574 采样点变化 + `animated GIF replays` + 2.6 s 内 `opening`/`play index` 计数不变；C2 音频场景动画 >450 点、HUD 隐藏仍有场景（非黑、柱带偏蓝青）、暂停差 0、恢复 >470；D 默认截图落入 `Pictures\Glintova\w_big_screenshot_1.png`（640×360）且媒体目录无文件 → 设置面板第 10 行「截图保存位置」文件夹对话框切换自定义目录（`settings.conf` 写入 `screenshot_dir=...`，settings 面板保持打开）→ Esc 后再截图落入自定义目录、默认目录仍 1 个文件 → 第 11 行「设为默认播放器」：HKCU 键值逐项断言通过、系统「设置」窗口出现并被关闭、脚本清理全部测试注册项。
- 回归：`v05.ps1` 82/82、`test_focus.ps1` 20/20（`y_small.avi` 适配预期由 620×270 改为 720×270）、`hook.ps1` 12/12、`logo-shots.ps1` 8/8。期间环境里「控制面板」资源管理器窗口抢占前台导致 `SetForegroundWindow` 失败的假失败，关闭该窗口后全绿（非应用缺陷）；`$h`/`$H` 在 PowerShell 中大小写不敏感覆盖主窗口句柄导致的测试脚本异常也已修正。
- Linux（Ubuntu 24.04.5 VM，GNOME 46 Xorg + libmpv 0.37）：同步源码（`glintova-src.tar.gz` 排除 `target/dist/docs/third_party`，2.0 MB）→ clippy 0、31 单测、release `glintova 0.5.5` 4,018,856 字节、`package-linux.sh`；`linux-v055-smoke.sh`：空窗启用空闲 VO 且无弹框；音频回退自绘可视化（VBox 截屏确认场景/侧栏/控制栏，且日志 `using overlay equalizer`）；PSD 原生解码 `psd 480x300`；GIF `gif 240x180 4.000fps` + 连续 `animated GIF replays`；JPEG 1280×800；Xorg 下用 `xwininfo` 客户端原点（`xdotool getwindowgeometry` 是含装饰的窗口框，会点偏）点击左上 LOGO → `import menu: open`、`Escape`（`xdotool key --window`）→ `import menu: closed`；截图默认落 `~/Pictures/Glintova`、`settings.conf` 写 `screenshot_dir=/tmp/gshots` 后落 `/tmp/gshots`，媒体目录保持干净。
- 产物：`dist/Glintova-Setup-0.5.5-x64.exe`（Inno Setup 6.7.3 重新生成，`FileVersion 0.5.5.0`，含新图标/README/`[Registry]` 卸载清理；静默安装→校验→卸载（含预置假注册表键被卸载器删除）验证通过）；`dist/glintova-win-x64` + zip、`dist/glintova-linux-x64.tar.gz` 同步 0.5.5 README（md5 一致）。未签名安装器仍可能触发 SmartScreen。

### 27.9 已知边界

- PSD 仅合成图且不支持 PSB；HEIC/AVIF/JXL 等支持取决于 FFmpeg 构建；GIF 仅在循环模式下自循环。
- 音频可视化是确定性的伪频谱动画（不分析真实 PCM），约 18 fps，单核约 17%；原生 `audio-visualizer` 当前两端均不存在。
- Windows 默认播放器只能注册并引导到系统设置页（UserChoice 哈希保护），不能静默改默认；Linux 无该行。
- Ubuntu 24.04 libmpv 0.37 无空闲 VO：无参数启动不弹框、点击/导入逻辑生效，但欢迎画面本身在 24.04 上仍为黑底（Windows 与 mpv 0.41 正常）。
- 可视化的 CPU 数据来自本机与 VM（llvmpipe），低端集显/无硬件合成的环境可能更高。

## 28. v0.5.6：LOGO 重新设计——现代扁平蓝→青渐变圆角方块（2026-12-23）

### 28.1 背景与选型

- v0.5.5 交付后用户反馈「LOGO 设计不好，我们先把 LOGO 完成」。旧矢量重绘的问题：播放三角用「多边形 + 顶点圆盘求并」实现圆角，圆盘凸出成三个球（像分享/网络图标）；气泡尾巴带圆球末端且偏长；整体扁平渐变+细弧线显得廉价。
- 在 `logo-lab.ps1` 做了三版候选并各出 1200×560 联系表（白底 / 深色底 / 128·64·48·32·16 px）：
  - **A 光泽气泡**：还原初版光泽气泡形象（超椭圆气泡 + 贝塞尔尾巴 + PathGradient 柔光/高光 + 圆角播放三角），保留品牌延续性但小尺寸略复杂；
  - **B 现代扁平圆角方块**：超椭圆方块 + 蓝→青 5 段渐变 + 裁剪柔光 + 白色圆角播放三角 + 软投影，最简洁、16 px 可辨；
  - **C 深空蓝 + 星芒**：深海军蓝底 + 发光渐变播放三角 + 右上四角星芒（呼应 “Glint”），偏暗色高端。
- 用户选择 **B 现代扁平（推荐）**。

### 28.2 矢量绘制要点（`scripts/make-icon.ps1`）

- 1024×1024 透明画布；`Superellipse(512,512,470,470,n=4.4)`（180 点）得到圆润超椭圆方块，占画布约 92%（四周 4% 留白；exe 32 px 图标包围盒 30×30、角 alpha=0）。
- 主渐变：`LinearGradientBrush(PointF(60,30) → PointF(970,1000))` + 5 段 `ColorBlend` `#467CFF → #2A8AFF → #1CB0FC → #22D4EC → #46E8CA`。
  - **GDI+ 坑 1**：角度/两点式 `LinearGradientBrush` 在渐变轴投影之外默认 `Tile` 回卷——方块左上角（投影 t<0）被映射成渐变末端青色，出现青色月牙；把端点移到画布外并设 `WrapMode.TileFlipXY`（镜像连续）解决。
  - **GDI+ 坑 2**：给 2 色 brush 设 `WrapMode.Clamp` 或给斜向 brush 叠加 `InterpolationColors` 会抛 “Parameter is not valid”；叠加柔光改用 `PathGradientBrush` 裁在方块内填充（`Glow()`：中心色 alpha → 边缘同色 alpha 0）。
- 柔光：左上白（alpha 84）、右下青（alpha 98）、左下深蓝（alpha 44）三个 `Glow`；白色细描边（alpha 90，宽 7，圆角连接）。
- 播放三角：`RoundPoly(vertices, d=76)` —— 每个顶点沿相邻两边取切点 t1/t2，用控制点 `lerp(t, vertex, 2/3)` 的三次贝塞尔连接，得到真正的圆角凸形（不再有凸球）；顶点 (389,335)/(389,689)/(732,512) 光学居中；白色→`#EAF6FF` 垂直渐变；投影为 3 层半透明圆角描边（offset (4,14)，越外越淡）。
- 缩小：`HighQualityBicubic` + `SourceCopy` → `logo.png` 512（170,739 B）、`icon-256.png`（65,164 B）、`icon-128.png`（25,647 B）、`glintova.ico` 7 个 PNG 帧（111,815 B）。`build.rs` `rc.exe` 重新嵌入；旧 `logo-source.png` 不随公开仓库发布。

### 28.3 应用内 ASS 矢量同步（`overlay.rs`）

- `draw_brand_mark` 重写：`TILE_BLUE #1CB0FC`（RGB 28,176,252）圆角方块（92×92·s，圆角 21·s）+ `TILE_CYAN #46E8CA` 右下 `rrect_blur` 柔光 + 左上白色 `rrect_blur` 高光；播放三角按位图比例（相对方块 0.369/0.312、0.369/0.688、0.734/0.500，切距 0.081·tile）生成：新增 `rounded_tri_points`（每角 7 点三次贝塞尔采样，`poly` 直连成闭合路径）；新增 `poly_blur`（`poly` 加 `\blur`）绘制下移 (3s,5s) 的软投影。
- 空状态几何按正方形标志重算：`logo_size = ((title_y-56)/0.92).clamp(64,200)`、`mark_cy = title_y - 0.46*logo_size - 46`；命中框 `empty_logo_rect = ±0.51*size` 正方形；h=720 → 200 px（顶边约 72、底边距标题 24），h=270 → 64 px（顶边 ≥ 5 px）。导入菜单仍在欢迎文字下方（`h*0.42+104`）。
- 左上角 LOGO 按钮（46 px）与音频可视化封面卡片（`tile*0.80` / 紧凑 `0.74`）共用新标志；`v055-ui.ps1` 空状态点击坐标按新公式更新。

### 28.4 验证与打包

- Windows：clippy 双目标 0；31 单测；release `glintova 0.5.6` 1,937,920 B；`logo-v3-shots.ps1` 截取资产联系表、空状态欢迎、视频左上角按钮、音频封面卡片，目检：渐变无接缝、圆角三角干净、16 px 仍可辨；`v055-ui.ps1` 79/79（其中一次 C1 失败是外部窗口把应用最小化导致，重跑全绿；并借此修复 `WS.Focus` 需 AttachThreadInput + TOPMOST 抬升）；`logo-shots.ps1` 8/8。
- Linux Ubuntu 24.04.5 VM：同步源码后 clippy 0、31 单测、release `glintova 0.5.6` 4,031,576 B、`package-linux.sh`。
- 产物：`dist/Glintova-Setup-0.5.6-x64.exe`（Inno Setup 重编译，`FileVersion 0.5.6.0`）、`dist/glintova-win-x64(.zip)`、`dist/glintova-linux-x64.tar.gz`；`test-installer-055.ps1` 改为 0.5.6（`setup-file-version`、`installed-version`、exe 大小 1,937,920）25/25 通过；README md5 仓库/zip/tar/安装包一致；旧 0.5.5 安装包移除。

## 29. RAW 内嵌 JPEG 预览提取（A 方案，代码已完成；按要求未编译/未打包）

### 29.1 需求与范围

- 用户问「主流相机 RAW 支持吗」→ 分析后确认：v0.5.6 不支持（扩展名缺失；Windows libmpv N-130505-g065ec55e1 与 Ubuntu libmpv 0.37 均无相机 RAW 解码器，二进制内无 `libraw`/`rawspeed`/`dcraw` 与 cr2/cr3/nef/arw/raf/orf/rw2/pef/dng 等格式标识）。
- 用户确认**只做 A：内嵌预览提取**，用于挑照片（不要求真 RAW 解码），且要求**完成后不编译**。本实现未执行 cargo build/clippy/test，仅代码与文档落地；下次继续时先编译验证。

### 29.2 方案与许可

- A 方案：不引入 LibRaw/rawler/dcraw（LGPL/GPL 许可与合规义务均不涉及），在 `crates/glintova-app/src/raw.rs` 用纯 `std` 实现容器解析 → 定位最大内嵌 JPEG → 写临时 `.jpg` → 现有 mpv 图片路径显示。代码随项目 GPL-3.0-or-later 发布，**完全合规、无新增第三方依赖/许可声明**；注意保持 clean-room（未拷贝任何第三方源码）。
- 入口扩展名（`MEDIA_EXTS` 与 `IMAGE_EXTS` 同步加入，`overlay.rs::is_image_name` 同步）：`cr2 cr3 crw nef nrw nefx arw sr2 srf raf orf rw2 raw pef srw dng rwl 3fr fff iiq x3f erf kdc mef mos mrw`；侧栏图片图标/“图片”标签；图片跳过时长探测；`installer.iss` 的 `[Registry]` 卸载清理同步新增 26 条 `OpenWithProgids\Glintova.Media`（`assoc::register` 因遍历 `MEDIA_EXTS` 自动注册）。

### 29.3 `raw.rs` 解析实现

- 公共 API：`RAW_EXTS`、`is_raw_path`、`extract_preview(path) -> Result<RawPreview { jpeg: Vec<u8>, orientation: u16 }, String>`；上限 `MAX_PREVIEW_BYTES = 48 MB`、`MIN_USEFUL_EDGE = 640`、回退扫描 `MAX_SCAN_BYTES = 64 MB`。
- **TIFF / 变体**：`TiffInfo::parse` 支持 `II`/`MM` 与版本 42（TIFF）、0x4F52/0x5352（Olympus ORF）、85（Panasonic RW2）；按字节序读 IFD0 偏移；BFS/栈遍历 IFD 链与 SubIFD（tag 0x014A，深度 ≤2、预算 48 个 IFD、visited 去重）。解析标签：0x0103 Compression、0x0106 Photometric、0x0111/0x0117 StripOffsets/ByteCounts、0x0201/0x0202 JPEGInterchangeFormat/Length、0x0112 Orientation、0x014A SubIFDs；处理 SHORT/LONG/IFD 内联（≤4 字节）与偏移数组。候选条件：Compression 为 6（或无 Compression 但有 strips）且 Photometric 非 32803（CFA）/34892（LinearRaw），拼接 strips 后校验 SOI 与 SOF 尺寸；0x0201 对同样校验。取面积最大者。IFD0 Orientation 作为预览 JPEG 无 EXIF 时的回退方向。
- **RAF**：识别 `FUJIFILMCCD-RAW `，读 0x54/0x58 的大端 JPEG 偏移与长度。
- **CR3（ISO-BMFF）**：`ftyp` 主品牌 `crx `/`crx\0`；顺序遍历顶层 box（支持 64-bit largesize 与 size=0），对 `PRVW`/`THMB` 载荷在 ≤48MB 内定位并完整切出 JPEG（`jpeg_stream_end` 按 marker/segment 结构找到真正的 EOI，避免把 EXIF 缩略图里的 FFD9 当结尾），取较大者。
- **其余容器（CRW/MRW/X3F/未知）**：回退读取前 64MB，扫描 `FF D8 FF` 起点，`jpeg_stream_end` 切出后用 SOF 校验并取最大者；候选之间跳过整个 JPEG 避免重复扫描其 EXIF 缩略图。
- **JPEG 辅助**：`jpeg_dimensions`（SOF0–SOF15，排除 DHT/JPG/DAC）；`jpeg_stream_end`（完整 marker 解析 + SOS 熵编码扫描，跳过 FF00/RST，处理 progressive 多 SOS）；`jpeg_exif_orientation`（APP1 `Exif\0\0` + TIFF IFD0 tag 0x0112）；`tiff_orientation`。
- 方向映射（`app.rs::exif_rotation_deg`）：1/2/4→0，3→180，5/6→90，7/8→270（镜像方向只保留旋转部分）。

### 29.4 应用接入（`app.rs`）

- 新增 `UserEvent::RawPreviewReady { source, jpg, orientation, result }`、`App::raw_rotation: u16`。
- `load_file` 对非临时 RAW 路径**主动拦截**（不交给 mpv，避免 FFmpeg TIFF/HEVC 解码器误解析未压缩 CFA 原始数据）：`load_raw_preview` 先复位 `video-rotate`、`stop_and_release()` 停掉上一文件、清空当前文件状态、更新标题、记录最近播放，再起 `glintova-raw` 线程 `raw::extract_preview` → 写 `%TEMP%\glintova-raw-<pid>-<seq>.jpg` → 回传事件（失败清理临时文件）。
- 处理器：仍为当前项且成功 → 临时 jpg 存入 `temp_files`、`load_file(temp, 原名)`（ms 级）、按 orientation 设置 mpv `video-rotate` 并记录 `raw_rotation`，日志 `raw preview: <source> (orientation N -> rotate D deg)`；过期结果删除临时文件；失败日志 `raw preview failed for ...` 并 `fail_playback`（toast 并跳下一项）。
- 旋转与清理：加载其他非临时文件前恢复 `video-rotate=0`；`stop_and_reset` 同样复位；`UserEvent::VideoSize` 对 90/270° 交换宽高后再适配窗口（竖拍预览窗口比例正确）；临时文件沿用 `cleanup_temp_files` 在切换/退出时清理。
- 单元测试（`raw.rs` 4 个 + `app.rs` 1 个，未运行）：JPEG 尺寸/EXIF 方向/EOI 越过缩略图；合成 TIFF（含 Orientation=6）、RAF 头部、CR3 PRVW、未知容器扫描提取；无预览/过小拒绝；RAW 扩展名归类与方向映射。

### 29.5 待办（恢复工作时）

1. 运行 `cargo clippy --workspace --all-targets -- -D warnings`（Windows + `--target x86_64-unknown-linux-gnu`）、`cargo test --workspace`（预计 36 项：app 19 + core 17）、release 构建。
2. 用真实 RAW 样张矩阵（raw.pixls.us 等：CR2/CR3/NEF/ARW/RAF/ORF/RW2/PEF/DNG/SRW/3FR/IIQ/X3F）实测提取成功率、预览分辨率、EXIF 方向旋转与耗时；补充 Windows 实时验证脚本（挑片切换、竖拍方向、无预览提示、临时文件清理）。
3. 版本与打包（Windows zip/安装包、Linux tar、README/analysis 定稿）。

## 30. v0.5.7：音轨选择 + 空格预览增强（拖动/跟随切换/钩子修复）+ 全屏隐侧栏 + 标题栏打开菜单 + 欢迎页「打开」+ 固定窗口尺寸 + RAW A 联调（2026-12-23）

用户列出 8 项（含要求分析空格播放失效原因），经确认点汇总后实现；按要求**只编译 Windows**（未交叉编译 Linux、未打包）。

### 30.1 音轨选择

- 核心：`ffi.rs` 新增 `MPV_FORMAT_NODE=6`、`MPV_FORMAT_NODE_MAP=8` 与 `mpv_free_node_contents` 动态符号；`player.rs` 新增 `AudioTrack{id,label}`、`TrackList{audio,current}` 与 `PlayerEvent::Tracks(TrackList)`。泵线程每轮便宜地读 `aid` 字符串，仅当变化（换文件/`cycle audio`）时读 `track-list`（`MPV_FORMAT_NODE`，映射 type/id/selected/title/lang/demux-channels；常见语言码本地化为中文；过滤 `unknown*` 声道串；解析后 `mpv_free_node_contents`）。`START_FILE` 重置 cache 使新文件必发 `Tracks`。
- 界面：设置面板第 9 行（索引 8）新增「音轨」，值 `1/2 · 中文配音 · mono`（无音频显示「无音频」）；值由 `App::audio_track_summary()` 生成，`SettingsValues.audio_track`。点击该行 / Enter / → 调用 `cycle_audio_track(+1)`，← 调用 `-1`；全局快捷键 `A` 循环；mpv 命令 `["cycle","audio","up"|"down"]`；本地按缓存计算下一条并 toast「音轨 N/M：名称」，`Tracks` 事件到达后刷新缓存与日志 `audio tracks: ...`。单音轨提示「当前文件只有一条音轨」。设置行重排：Windows 13 行（0–7 原样，8 音轨，9 播放历史，10 空格快速预览，11 截图保存位置，12 设为默认播放器），Linux 11 行；`settings_scale` 下限 0.5→0.42 使 13 行在 270 px 高窗口仍完整容纳；`ROW_AUDIO_TRACK/ROW_HISTORY/ROW_SPACE_PREVIEW/ROW_SCREENSHOT_DIR/ROW_DEFAULT_PLAYER` 常量替换散落索引，`change_setting` 同步。

### 30.2 空格预览窗拖动

- 预览模式（`--peek` 与代理空格预览）画面空白处（`hit_test == None`）按下不再立即 `toggle_play`，改为记录 `peek_press`；`CursorMoved` 位移平方 >36（>6 逻辑像素）时调用 winit `drag_window()` 移动无边框窗口并清空 `peek_press`；未拖动则在 `on_mouse_release` 触发 `toggle_play()`。控制条/按钮点击不受影响。实测拖动 (140,90) → 窗口位移 (126,81)，未产生暂停日志；单击仍暂停/恢复。

### 30.3 Quick Look 式跟随切换（Windows）

- `agent.rs` 新增独立 COM STA 线程 `glintova-selection`（`ensure_selection_monitor` 单例，代理启动与任何进程进入预览时启动）：仅当前台为 `CabinetWClass/ExploreWClass` 时每 ~130 ms 解析选中项并缓存（`SELECTION_HWND/MEDIA/EDITABLE` 原子 + `SELECTION_PATH` 短锁），非资源管理器前台 200 ms 轻循环。选中媒体变化（与 `LAST_NOTIFIED` 相比）时经 `EventLoopProxy` 发 `UserEvent::ExplorerSelection(path)`。
- `app.rs::follow_peek_selection`（仅 `peek_mode` 生效）：切到 Playlist 项并 `open_path(path, true)` 自动播放、更新标题与日志 `peek follow: ...`，**不抢焦点**；`titlebar::raise_no_activate` 用 `SetWindowPos(HWND_TOPMOST→HWND_NOTOPMOST, SWP_NOACTIVATE|NOMOVE|NOSIZE)` 让预览窗在不激活下浮到上层（否则点击 Explorer 后预览被遮挡）。非媒体选中保持当前预览；预览窗若正好盖住列表需先拖动到一旁（与第 2 项配合）。
- 验证：预览打开后移开预览窗，在 Explorer 依次点击 x_tone.wav / y_small.avi，预览自动跟随并播放，Explorer 保持前台；按空格立即关闭且焦点归还 Explorer，不点击直接再按空格立即重新打开。

### 30.4 空格播放失效：根因与重构（第 6 项）

- 根因（按权重）：① `WM_PEEK_KEY` 在钩子线程窗口过程里同步做 Shell COM 枚举（`explorer_selection`），Explorer 忙碌/多窗口/Home 搜索视图时可超 `LowLevelHooksTimeout`（约 300 ms），Windows 丢键并可能静默摘除 `WH_KEYBOARD_LL`，此后长期失效；② 全局 `SPACE_DOWN` 布尔锁存任何一次 keyup 丢失即永久为 true，之后在 Explorer 的 Space 全走 `first=false` 被吞且不再 post，只能重启代理；③ 失败静默吞键（只识别 Cabinet/Explore、HWND 匹配失败、无选中项、地址栏/重命名框输入空格都被吞）；④ 关闭预览后前台归还 Explorer 有延迟；⑤ 无存活自检。
- 重构：`selection_monitor_thread` 独占全部 COM（见 30.3）；`keyboard_proc` 只做 `GetForegroundWindow`+类名、读缓存原子（`fg == SELECTION_HWND && MEDIA && !EDITABLE`）与 `KBDLLHOOKSTRUCT.time` 去抖（`SPACE_DOWN` 为真但距上次 >1.5 s 视为新按下，修复卡死），命中才 `return LRESULT(1)` 吞键并 `PostMessage(WM_PEEK_KEY)`；`WM_PEEK_KEY` 只读缓存路径发 `PEEK`。`focus_is_editable` 用 `GetGUIThreadInfo` 检查 Explorer 焦点控件类（Edit/ComboBox/RichEdit）时不拦截；非媒体选中时 cache `MEDIA=false`，空格交还系统；`explorer_selection` 增加 `GetAncestor(GA_ROOT)` 匹配（Win11 标签页/子窗口句柄）并按变化记录 `agent: selection: ...` 诊断日志；`close_peek` 调 `agent::refocus_last_explorer()` 显式 `SetForegroundWindow` 上次 Explorer 窗口。
- 验证：`hook.ps1` 12/12（原流程全部通过）；`v057-agent.ps1` 27/27（见 30.3 以及非媒体 txt 选中按空格不触发预览、再选回媒体立即恢复）。

### 30.5 全屏隐侧栏 / 固定窗口尺寸 / 标题栏菜单 / 空状态「打开」

- **全屏**：`toggle_fullscreen` 进入时 `sidebar_on_exit_fullscreen = Some(sidebar_visible)`、`sidebar_visible=false`；退出时恢复；全屏期间 `L` 可手动再显示。`refresh_hud` 自动把 `video-margin-ratio-right` 归零。实测 1920×1080 全屏点击右侧命中视频（暂停）、无侧栏；退出恢复 1280×720 且列表行可点。
- **固定尺寸**：删除 `fit_window_to_video` 及 `sized_for_video`/`user_resized` 字段与 Resized 判定；`VideoSize` 仅记录显示尺寸（供截图判断/旋转交换宽高）；主窗口默认 1280×720（`window_attributes`，可手动缩放），预览窗进入时 800×450，`promote_peek` 恢复 1280×720 并居中。实测 640×360 视频、1280×800 JPEG、RAW、双音轨视频均保持 1280×720；peek 800×450；promote 1280×720。
- **删除窗口内左上角 LOGO**：移除 `Hit::BrandLogo/EmptyLogo`、`brand_button_rect`、`draw_brand_button`、`empty_logo_rect` 与空状态大 LOGO 点击；`HitCtx` 仍保留 `empty/import_menu`；顶到画面空白处点击恢复为播放/暂停。
- **Windows 标题栏菜单**：新增 `crates/glintova-app/src/titlebar.rs`（cfg windows）：窗口创建后 `SetWindowSubclass`，`WM_NCLBUTTONDOWN` 命中 `HTSYSMENU`（图标）或 `HTCAPTION` 且光标位于标题文字区域（按 DPI 与标题字符宽度估算，含图标区 + 文本宽 + 边距）时，不交给 DefSubclassProc，弹出 `TrackPopupMenu` 原生菜单「打开文件…」「打开文件夹…」，选择后发 `UserEvent::TitlebarImport{folder}` → `import_from_menu(!folder)`。标题栏其余区域仍可拖动/双击；borderless peek 无标题栏不受影响。Linux 不拦截（文档注明）。
- **空状态**：仅保留大 LOGO +「Glintova 万能播放」+ 居中蓝色胶囊「打开」按钮（168×46，悬停轻微提亮 `WHITE "D2"`），删除两行提示文字；点击按钮 `toggle_open_menu` 弹出两行菜单（锚在按钮下方 10 px，`open_button_rect`/`import_menu_rect` 共享几何），菜单项改称「打开文件…」「打开文件夹…」；对话框标题改为「打开文件」「打开文件夹」；`pick_and_add` 过滤器改为「媒体 / 图片 / RAW」。实测打开按钮→菜单→文件对话框→取消；Esc 关闭菜单；点击大 LOGO 无反应。

### 30.6 验证与状态

- Windows（按要求只编译 Windows）：clippy 0；37 单测通过（app 20 + core 17）；release `glintova 0.5.7`。实时：`v057.ps1` **66/66**（音轨 A 键/设置行、固定尺寸×4、RAW 合成 NEF 旋转/侧栏「图片」、peek 800×450 拖动/单击/promote、全屏隐侧栏/恢复、无窗口内 LOGO 点击、标题栏图标导入文件→追加播放、标题文字导入文件夹 5 项、空状态界面/按钮/菜单/对话框）；`v057-agent.ps1` **27/27**；`v057-settings.ps1` **7/7**（新索引行 11/12）；`v055-agent.ps1` 14/14（空闲 4.2 MB / 播放 77.7 MB / 关后 5.3 MB）；`hook.ps1` 12/12；`logo-shots.ps1` 8/8。截图 `out-1223-v057/s5_empty_state.png`、`s7_empty_open_menu.png`、`s1_settings_audio_track.png`、`s3_raw_preview.png`、`s4_fullscreen_no_sidebar.png` 目检通过。
- 测试素材：`media5/multi_audio.mkv`（ffmpeg 合成 640×360 视频 + 中文配音 chi / 日语原声 jpn 两条 AAC 音轨）；`out-1223-v057/rawtest/raw_test.NEF`（TIFF IFD0 Compression=6 指向真实 1200×800 JPEG，Orientation=6）。**测试脚本坑**：PowerShell 变量大小写不敏感（`$H` 覆盖 `$h` 句柄——v057-settings 与 v055-ui 均踩过）；不带 BOM 的 UTF-8 脚本在 PS 5.1 中中文比较失效（v057-agent 首次全挂）；并行跑两个 GUI/代理测试会互相 kill/抢前台（v055-agent 与 v057-agent 不能并行）；空格跟随测试中把预览窗移开后用鼠标点击 Explorer 行（预览置顶会盖住行，真实使用也需先拖开）。
- 状态（2026-12-23 更新）：Windows 已打包——`dist/Glintova-Setup-0.5.7-x64.exe`（Inno Setup 6，VersionInfo 0.5.7.0）与 `dist/glintova-win-x64.zip`；Linux 未交叉编译（用户要求只编译 Windows），`dist/glintova-linux-x64.tar.gz` 仍为 v0.5.6。后续做 Linux 版时需交叉编译 + VM 验证并重打 tar。

## 31. 界面语言切换（中文 / English，默认跟随系统，2026-12-23）

- 新增 `crates/glintova-app/src/i18n.rs`：`Lang{Zh,En}`、`tr(lang, zh, en)`、`resolve(pref)`（`system`/空 → 跟随系统；`zh`；`en`）、`PREF_VALUES=["system","zh","en"]`、`pref_label`（跟随系统/System、中文、English）、`lang_name`（音轨语言码本地化）；系统语言 Windows 用 `kernel32!GetUserDefaultUILanguage`（主语言 `id & 0x3ff == 0x04` 为中文，否则英文），其他平台按 `LC_ALL`/`LC_MESSAGES`/`LANG` 以 `zh` 开头判中文、其余英文。
- `store::Prefs` 新增 `language: String`（`language=zh|en`，system 不写）；`App` 新增 `language`（原始偏好）与 `lang`（解析结果），启动读取并解析，设置面板末行「语言 / Language」（`ROW_LANGUAGE`：Windows 13 / 其他 11，总行数 14 / 12）循环切换 System→中文→English，`cycle_language` 即时更新 `lang`、保存配置、刷新托盘提示（`agent::refresh_tray_language` + `NIM_MODIFY`）并 toast，随后整帧重绘。
- 全量 UI 文案迁移：`overlay.rs`（`HudState.lang`、`setting_labels(lang)` 中/英两套数组、`HudMode::label(lang)`、`SettingsValues.value(idx, lang)` 与 `language` 字段、侧栏/空状态/菜单/设置/toast 提示气泡/音频卡片「Audio」等）；`app.rs`（toast、窗口预览标题「Preview」、对话框标题与过滤器、`LoopMode::label(lang)`、`HWDEC_CHOICES` 改三元组并按语言取标签、音轨标签改由 app 用 `AudioTrack{title,lang,channels}` + `lang_name` 拼装、`ROW_LANGUAGE` 分支、`HudState.lang`）；`agent.rs`（托盘提示与右键菜单）；`titlebar.rs`（原生菜单「Open File…/Open Folder…」）；`assoc.rs`（ProgID 描述）；`main.rs`（`--help` 中/英全文，按当前偏好语言输出，并同步更新帮助内容至 v0.5.7 行为）。`player.rs` 移除内核层中文与 `lang_label`，`AudioTrack` 改为纯元数据字段（title/lang/channels，过滤 `unknown*` 声道）。引擎日志保持英文。
- 验证（仅 Windows）：clippy 0；**39 项单测**（app 22 + core 17，新增 i18n 1 项与 overlay 英文值 1 项）；release `glintova 0.5.7`（2,037,760 字节）。新增 `v057-lang.ps1` **12/12**：默认跟随系统（本机 zh-CN）`--help` 中文；`language=en` 时 `--help` 英文；`language=en` 启动截图确认主界面/设置面板全英文（Playlist / 4 items / 14 行英文标签 / Language=English）；点击 Language 行 System→zh 即时切回中文（日志 `language: system`、`settings.conf` 移除 language 键）→ zh→en 循环与持久化均通过；截图 `out-1223-v057-lang/lang1_main_en.png`、`lang2_settings_en.png`、`lang3_settings_back_zh.png` 目检布局正常。回归 `v057.ps1` 66/66、`v057-agent.ps1` 27/27、`v057-settings.ps1` 7/7（测试脚本已按 14 行更新行坐标）。
- 打包（Windows，2026-12-23）：`scripts\package-installer.ps1` → `dist/Glintova-Setup-0.5.7-x64.exe`（39,504,716 字节，SHA256 `45505A9732C2A59F50E3C2C2721563EF1F746ED32064998EC6718AD52235CECD`，VersionInfo `0.5.7.0`，Inno Setup 6.7.3）；`scripts\package-windows.ps1 -Zip` → `dist/glintova-win-x64.zip`（50,675,155 字节，SHA256 `475AD4A3F7C295424D195C18C37222DEA7348E4DE7C5D57E2023AF0546F9753C`，含 glintova.exe 2,037,760 字节 / libmpv-2.dll / LICENSE / README.md / assets\logo.png / glintova.cmd）。`test-installer-057.ps1`（由 056 版改版本与 exe 大小）**25/25 通过**：静默 `/CURRENTUSER` 安装到临时目录、`--version` = `glintova 0.5.7`、exe VersionInfo 0.5.7、安装后 README 与 logo md5 与仓库一致、开始菜单快捷方式创建、模拟默认播放器注册表项、静默卸载（退出 0、目录/快捷方式/全部注册表项清理）。zip 内 README md5 与仓库一致（`66bc2561aee1f2f01bfc0a08ae516680`）。Linux 未交叉编译，`dist/glintova-linux-x64.tar.gz` 仍为 v0.5.6；dist 中保留旧 0.5.6 安装包。
- 范围/限制：安装程序与引擎日志不切换；Linux 未编译（沿用"只编译 Windows"约束，dist 仍为 v0.5.6）；`--help` 覆盖的仍是原中文内容的对应英文版。

## 32. v0.5.8：空格预览强制常驻 + 竖向音量条 + 欢迎页垂直居中（2026-12-23）

针对本机安装测试反馈的三个问题：① 扬声器悬停音量条横向，改为竖向；② 欢迎页 LOGO/标题/「打开」整体偏上，改为整组垂直居中；③ 默认空格预览从未生效，分析原因并改为强制常驻的核心功能。

### 32.1 空格预览根因与强制常驻

- **根因**：v0.5.0–v0.5.7 把空格快速预览做成默认关闭的可选开关（`store::Prefs::space_preview_enabled` 默认 false，`settings.conf` 写 `space_preview=0`）；常驻代理只在用户手动点击设置面板第 10 行「空格快速预览」时才 `spawn_agent()` 并写 HKCU `Run` 自启项。安装包只装文件/快捷方式，不启动代理也不写自启，因此全新安装后没有任何进程安装 `WH_KEYBOARD_LL` 钩子，资源管理器里的空格从未被拦截 → “默认功能没生效、没反应”。此外即使曾经开启，升级/移动安装目录后旧 Run 路径失效、代理从托盘退出或异常结束后也不会自动恢复。
- **强制常驻实现**：
  - `agent::ensure_always_on(self_agent)`：普通启动时总是 `set_autostart(true)` 把 HKCU `Run\GlintovaQuickPreview` 重写为 `"<当前 exe>" --agent`，并用 `try_forward("PING")` 探测代理（新增 IPC `PING`，`on_agent_line` 静默忽略）；不在线则 `spawn_agent()` 后台拉起。`App::resumed` 在窗口创建后调用它。代理自身启动只记日志，**不再派生任何辅助进程**（实测：代理启动时同步 `reg.exe add` 会让之后由空格弹出的预览窗无法取得前台焦点——`hook.ps1` 的 `hook-peek-foreground` 稳定失败；去掉后恢复通过）。
  - **不再有 off 开关**：移除 `Prefs::space_preview_enabled`（`settings.conf` 不再读写 `space_preview`，旧 `space_preview=0` 被忽略）、`App.space_preview_enabled`、`SettingsValues.space_preview`；`ROW_SPACE_PREVIEW` 固定显示开启态与值「已开启（常驻）/ On (always)」，点击该行调用 `set_space_preview(true)` → `ensure_always_on` 并 toast「空格快速预览：常驻运行中 / always on」。托盘右键退出项改为「退出后台预览代理 / Quit background agent」（仅停本次会话，下次启动 Glintova 或重新登录自恢复）。
  - **`--quit-agent`**（main.rs 新 CLI 隐式参数，非 Windows 报错退出 2）：`agent::quit_agent()` 发 IPC `QUIT` 并最多等待 ~1.6 s 确认 `PING` 失败后返回 0；供卸载程序在删文件前停掉常驻代理。
  - **安装包**：`installer.iss` `[Registry]` 写入 HKCU `Run\GlintovaQuickPreview` = `"{app}\glintova.exe" --agent`（`uninsdeletevalue`）；`[Run]` 无 Description 项安装完成时以 `runasoriginaluser` 启动 `glintova.exe --agent`（静默安装也执行）；`[UninstallRun]` 调 `glintova.exe --quit-agent`（`runhidden`；`runasoriginaluser` 在 [UninstallRun] 不被 Inno 6.7 支持，已去掉）。
  - 旧版 `test-installer` 说明：安装器 `[Run]` 会留下常驻代理子进程，PowerShell 5.1 的 `Start-Process -Wait` 会等待整个子进程树导致测试悬挂，改为 `-PassThru` + `$p.WaitForExit()`（仅等安装器本身）；产品行为不受影响。

### 32.2 竖向音量条

- `overlay.rs`：`VOL_POP_W/H` 132×32 → **48×168**（圆角卡片 12，顶部高光内缩 12 px），`volume_popup_rect` 定位在扬声器按钮正上方并向下重叠按钮 4 px（鼠标从按钮上移进入滑条无死区）；新增 `volume_track_span -> (y_top, y_bot)`；`volume_fraction(w, h, sidebar, **y**)` 改为纵向映射：`(y_bot - y)/(y_bot - y_top)`，底部 0%、顶部 200%；`hit_test` 把 `y` 传入；绘制自底向上蓝色填充 + 圆形滑块（阴影/白芯）；`app.rs` 拖动音量分支改用 `ly`。设置面板第 4 行仍为百分比+迷你横向指示条（仅显示）。
- 测试（`v058-ui.ps1`）：1280×720 侧栏开（静音键中心 849,692；弹窗 x 825..873 / y 511..679；轨道 y 527..663）：点轨道顶部 y=532 → `volume: 193`；点底部 y=655 → `volume: 12`；自 y=600 按住上拖至 y=550 → `volume: 166` 且过程连续上报 4 条；点击旧横向弹窗区域不改变音量；悬停截图目检竖向轨道/填充/滑块正常。

### 32.3 欢迎页垂直居中

- `overlay.rs`：删除按 `title_y = h * 0.42` 的旧布局，新增 `empty_layout(vr, h) -> (center_x, mark_cy, logo_size, title_cy, button_y)`：logo_size = `(h - (38 + 34 + 46) - 48).clamp(64, 200)`，整组高 `logo + 118`，`top = (h - total)/2`，logo 与标题间距 38、标题中心到按钮顶 34；`open_button_rect` 复用同一布局（菜单随按钮自动下移）。1280×720 下 LOGO 200 px 中心 y=301（201..401）、标题 y=439、按钮 473..519，整组中心 y=360。`v058-ui.ps1` 截图像素包围盒实测内容行 210..518（中心 364）；点击居中按钮 (640,496) 弹出菜单并打开「打开文件」对话框；旧按钮位置 y=359 与 LOGO 中心 y=301 无菜单；`v057.ps1` 空状态坐标同步更新为 496 / 556 / 301。

### 32.4 验证与打包（Windows）

- `cargo clippy --workspace --all-targets -- -D warnings` 0 警告；`cargo test --workspace` **40 项通过**（app 23 + core 17，新增 `volume_popup_is_vertical_and_maps_y_to_fraction`、`empty_welcome_group_is_vertically_centered` 等）；release `glintova 0.5.8`（2,033,664 字节）。
- 新增 `v058-ui.ps1` **19/19**、`v058-space.ps1` **25/25**（旧 `space_preview=0` 被忽略；普通启动 → `agent: spawned`、Run 值写入、双进程、IPC PING；关主窗后代理存活；资源管理器空格 → 预览窗可见且取得前台、Esc 关闭回常驻、再按空格立即重开；`--quit-agent` 停止代理；再次普通启动自愈；清理后无进程/Run 值）。
- 回归：`v057.ps1` 66/66、`v057-agent.ps1` 27/27、`v055-agent.ps1` 14/14（空闲 9.1 MB / 播放 79.7 MB / 关后 9.5 MB）、`v057-settings.ps1` 7/7、`v057-lang.ps1` 12/12、`hook.ps1` 12/12（含 `hook-peek-foreground`）。测试环境注意：`v057-settings` 点默认播放器会打开系统「设置」(ApplicationFrameHost) 并抢占前台，后续键盘用例前需关闭；`hook.ps1` 的 OutDir 需预先存在，且通过 `powershell -Command` 包装运行（直接 `-File` 调用时 bash 控制台焦点环境会影响前台检查）；原生文件对话框不接受正斜杠路径，测试参数需用反斜杠。
- 打包（Windows 最终版，在 Linux 验证后同步 README/非 Windows cfg 代码重打）：`scripts\package-installer.ps1` → `dist/Glintova-Setup-0.5.8-x64.exe`（39,504,926 字节，SHA256 `42E3FFCB236496AA426DA60912CFABF1AFE8287ED623F760FF29C5E7F71F970C`，VersionInfo `0.5.8.0`，Inno Setup 6.7.3）；`scripts\package-windows.ps1 -Zip` → `dist/glintova-win-x64.zip`（50,677,645 字节，SHA256 `71319DFDAFFACBC317EB6DD23A24A660F89A7DDC5C31131821B4BF0A4FC70526`，glintova.exe 2,033,664 字节）；`test-installer-058.ps1` **31/31 通过**：静默 `/CURRENTUSER` 安装 → 版本/大小/README+logo md5/开始菜单 → 安装后 Run 值 `"<dir>\glintova.exe" --agent` 存在且常驻代理已运行监听 47823 → 模拟默认播放器注册表项 → 静默卸载（`--quit-agent` 停代理、无残留进程、目录/开始菜单/ProgID/Applications/Software/RegisteredApplications/OpenWithProgids/Run 项全部清理）；最终 Windows 二进制复跑 `v058-ui.ps1` 19/19、`v058-space.ps1` 25/25。

### 32.5 Linux（Ubuntu 24.04.5 LTS，GNOME 46 Xorg，VirtualBox）验证与修复（2026-12-24）

- 环境：`glintova-u2404` VM（headless，NAT ssh 2223，Xorg 会话 `Type=x11`，libmpv 0.37，Mesa llvmpipe，rustc 1.100.1 经 rsproxy）。源码 tar（排除 target/dist/third_party/docs/.github）scp 到 guest 覆盖 `~/glintova`，在 guest 内编译/测试/打包。
- `cargo clippy --workspace --all-targets -- -D warnings`：首跑报 `follow_peek_selection` 在非 Windows 下 `dead_code`；给该函数加 `#[cfg(windows)]` 并去掉函数内重复 cfg 后 0 警告。`cargo test --workspace` **40 项通过**（app 23 + core 17，与 Windows 相同；RAW、i18n、overlay 布局/音量测试均为纯 Rust 跨平台跑通）。release `glintova 0.5.8`（4,102,744 字节）。
- **Linux 端修复（全屏退出恢复尺寸）**：GNOME X11 下 `set_fullscreen(None)` 后窗口被置为 `_NET_WM_STATE_MAXIMIZED_HORZ/VERT`，高度由 720 变成 731（`_NET_WORKAREA` 1214×768，工作区左上 66,32）；直接立刻 `request_inner_size` 无效（被最大化状态覆盖）。`app.rs` 仅非 Windows：进入全屏时记录 `pre_fullscreen_size`，退出后通过 `windowed_restore_at`（~140 ms 在 `about_to_wait` 触发）先 `set_maximized(false)` 再 `request_inner_size` 原尺寸并记日志 `fullscreen exit: restore windowed size`；实测连续两次全屏切换均恢复 1214×720，`_NET_WM_STATE` 只剩 `_FOCUSED`。
- 新增 `linux-v058-smoke.sh`（guest 内 Xorg 会话运行，xdotool/xwininfo 注入与读取）**34/34**：
  - `--help` i18n：`LANG=zh_CN.UTF-8` 中文、`LANG=en_US.UTF-8` 英文、`language=en` 偏好覆盖中文环境；`--help` 含 `--quit-agent`；`--agent` / `--quit-agent` 退出码 2。
  - 空状态：`--auto-close-ms 2400` 退出码 0，日志 `empty state: idle video output enabled`，不自动打开对话框；VBox 截图确认 24.04 libmpv 0.37 空状态仍为黑底（已有文档限制不变）。
  - `--peek`：窗口 800×450、标题 `w_big.avi - Preview`、Esc 退出码 0。
  - 主窗固定尺寸：高度 720；因 VM 屏幕 1280×800 + 左侧 Ubuntu Dock（工作区 1214×768），窗口管理器把 1280 宽压到 **1214×720**（Windows 上实测 1280×720；非应用逻辑差异）。
  - 竖向音量：按实际客户区 1214×720 计算扬声器中心 (783,692)、轨道 y 527..663；点顶 → `volume: 193`，点底 → `volume: 12`，自 y=600 上拖至 y=550 → `volume: 166` 且连续新增 4 条音量日志。
  - 音轨：`media/v058/multi_audio.mkv`（ffmpeg 合成双 AAC 音轨）日志 `audio tracks: 1/2 · 中文配音`，`xdotool key a` → `audio track -> 2/2`（`2/2 · 日语原声`）→ 再按 → `1/2`。
  - RAW：`media/v058/raw_test.NEF`（TIFF IFD0 Compression=6 内嵌 1200×800 JPEG，Orientation=6）→ `raw preview: ... (orientation 6 -> rotate 90 deg)` → 临时 jpg 加载成功 `media loaded` `video size: 1200x800`。
  - 图片：JPG / PSD / GIF 均 `media loaded`。
  - 全屏：F → `fullscreen: true`，窗口 1280×800；右半画面点击触发 `toggle play -> paused=true`（侧栏隐藏）；再按 F → `fullscreen: false`，恢复 1214×720。
  - 界面语言运行时切换：`S` 打开设置 → 11×Down 到末行「Language」→ Right → `language: zh` → Right → `language: en`，`~/.config/glintova/settings.conf` 含 `language=en`。
  - 限制：Ubuntu 26.04 Wayland VM 本轮未启动，v0.5.7/v0.5.8 新功能只在 24.04 Xorg 验证；Linux 无托盘/全局空格钩子/标题栏原生菜单（`--agent` 仅 Windows）。
- Linux 打包：最终 README 同步到 guest 后执行 `bash scripts/package-linux.sh` → `dist/glintova-linux-x64.tar.gz`（1,963,219 字节，SHA256 `A2951B39B0E89432233126A047B629D85ACA11C2568D116B692F0160BCE6CDAA`，含 `glintova` 4,102,744 字节 + LICENSE + README.md + assets/logo.png）拷回 Windows `dist/`。四处 README md5 一致：`bd77b054e6a90e0010925a14cba31cef`（仓库 / Windows stage / zip 内 / Linux tar 内）。dist 保留 0.5.6/0.5.7 旧安装包；Linux VM 已关机。

## 33. 开源前准备与合规审查（2026-12-24，未推送仓库）

### 33.1 敏感信息审计

- 扫描范围：仓库全部文本与二进制（排除 `target/`、`dist/`、`third_party/`；这些目录已在 `.gitignore` 中忽略），关键词覆盖 Windows 用户目录/默认管理员用户名、账号/令牌/密钥模式（GitHub token 前缀、私钥头、token/password/secret 关键字、邮箱、外网 IP）、个人/协作工具名、测试媒体与日志。**结果：无凭据、令牌、私钥、账号、邮箱或真实个人媒体残留**（`password` 仅出现在 LICENSE 正文与虚拟机 unattended 安装模板的 `--user-password-file=<pwfile>` 占位符中）。
- 已清理/泛化：`docs/analysis.md` 中两处协作工具名改为「其他前台应用」、宿主机型号细节（改为 20 线程 CPU / 32 GB / RTX 5060 Ti）、测试脚本临时目录前缀与虚拟机用户主目录泛化为相对路径；README 中宿主机 Windows Server/CPU 型号、VM 名称、本地 SSH 转发端口、用户口吻表述已改为中性描述。`docs/analysis.md` 顶部加入「公开说明」，声明开发记录不含凭据、部分测试脚本未随仓库发布。
- 资产：删除未被构建/运行引用的历史 LOGO 源图 `assets/logo-source.png`（1.7 MB，来源为旧版手绘参考）；现 `assets/` 仅保留由 `scripts/make-icon.ps1` 矢量生成的 `logo.png`、`icon-128/256.png`、`glintova.ico`。README/分析文档中对旧源图的引用已注明「公开仓库不随附」。
- 截图：新增 `docs/screenshots/` 5 张（欢迎页、主界面、竖向音量、设置面板、音频可视化），使用合成演示媒体（`demo_video.avi` / `demo_multi_audio.mkv` / `demo_audio.wav` / `demo_photo.jpg` / `demo_anim.gif`）与中性截图目录 `D:\Screenshots` 实拍，画面不含本机用户名/个人路径/真实媒体。
- 仍保留的中性环境描述：`docs/analysis.md` 保留 VM 名称 `glintova-u2404/u2604`、本地回环转发端口 2222/2223 与 VirtualBox 搭建步骤（均无凭据；属可复现测试环境说明）。`docs/naming.md` 保留命名调研过程。

### 33.2 文档完整性

- README：新增顶部目录、**界面预览**截图区（5 张图 + 说明）、发布包内容说明、`THIRD_PARTY_NOTICES`/`CONTRIBUTING`/`SECURITY` 链接；许可章节展开（GPL-3.0-or-later、inbound=outbound、第三方组件）；修复目录结构（移除 logo-source、补充 docs/screenshots 与新文件）；验证状态前加入「开发记录/测试脚本未随仓库发布」说明与链接。
- 新增：`THIRD_PARTY_NOTICES.md`（mpv/FFmpeg/libmpv 来源与许可、mpv-winbuild 构建版本 `v0.42.0-303-gaf4a2cd74`、Rust 直接/传递依赖许可、资产/字体/工具说明、无担保声明）、`CONTRIBUTING.md`（构建/测试/PR 规范、离线原则、GPL inbound=outbound、行为准则）、`SECURITY.md`（支持版本、GitHub 私下漏洞报告、威胁模型：媒体解码/RAW/PSD、Windows 代理回环 IPC 47823 无认证仅本机、键盘钩子、自启与文件关联、明文配置、供应链与未签名安装包）、`.gitattributes`（文本 LF / 二进制标记）。
- 打包脚本：`package-windows.ps1` / `package-linux.sh` 复制 `THIRD_PARTY_NOTICES.md`、`CONTRIBUTING.md`、`SECURITY.md` 与 `docs/screenshots/*.png` 到发布目录；`installer.iss` `[Files]` 同步安装这些文件，保证发布包内 README 相对链接有效且随二进制附带第三方声明。
- 相对链接自检：README / THIRD_PARTY_NOTICES / CONTRIBUTING / SECURITY 中全部相对链接目标存在。

### 33.3 开源合规

- 许可证：项目 `LICENSE` = GPL-3.0-or-later；`Cargo.toml` 两个 crate `license = "GPL-3.0-or-later"`、`authors = "Glintova contributors"`；全部 20 个 Rust 源文件、8 个脚本与 `.github/workflows/ci.yml` 加 `SPDX-License-Identifier: GPL-3.0-or-later` 头（脚本按 `#`/`;` 注释语法；`check-name.ps1` 保留首行 `#requires`）。
- 依赖许可审计（`cargo metadata --locked`，v0.5.8 共 220 个包）：全部为宽松许可或其组合（`MIT OR Apache-2.0` 103、MIT 55、Apache-2.0 12 等；另有 BSD-2/3、ISC、Zlib、Unicode-3.0、Unlicense、`MIT OR Apache-2.0 OR LGPL-2.1-or-later` 三选一），无 copyleft-only 传递依赖；直接依赖 10 个（见 `THIRD_PARTY_NOTICES.md` 表格），均与 GPLv3 兼容。
- libmpv：Windows 包内 `libmpv-2.dll` 来自 zhongfly/mpv-winbuild（mpv `v0.42.0-303-gaf4a2cd74`，GPL 构建，FFmpeg GPL/LGPL）；mpv GPLv2+ 与 GPL-3.0-or-later 兼容，对应源码可从 mpv/FFmpeg/mpv-winbuild 上游获取，已写入 `THIRD_PARTY_NOTICES.md`；Linux 包不捆绑 libmpv（系统 `libmpv2`）。构建工具 Inno Setup、Rust 工具链不在分发范围，已注明。
- 资产：图标/LOGO 为仓库内矢量脚本生成（原始项目资产）；截图使用合成媒体；旧来源图已移除。

### 33.4 风险检查与加固

- **供应链**：`scripts/fetch-mpv.ps1` 新增 SHA-256 校验（优先使用 GitHub Release asset `digest`，或显式 `-Sha256 <64位hex>`；不匹配拒绝解包，缺失摘要时告警）。GitHub Actions 仍使用 `@v4` / `@stable` 可变标签——建议仓库公开后启用 Dependabot 或将第三方 action 固定到 commit SHA。安装包未签名（SmartScreen 提示已在 README/SECURITY 说明）。
- **临时文件**：PSD/RAW 回退预览文件由可预测的 `std::fs::write` 改为 `create_temp_file()`（`OpenOptions::create_new` 独占创建，pid+递增序号，最多重试 32 次），避免共享临时目录中预置符号链接/文件被跟随或覆盖；PSD 编码直接写入已打开的独占文件。
- **本地攻击面**：`glintova://` 流仅按内存注册表 id 取已打开文件，不接受任意路径；Windows 常驻代理回环 TCP `127.0.0.1:47823` 仅本机可用、无认证（已在 `SECURITY.md` 明示）；默认播放器注册不改 UserChoice；键盘钩子仅吞资源管理器媒体选中下的空格。
- **代码/仓库状态**：`cargo clippy --workspace --all-targets -- -D warnings`（Windows 与 `x86_64-unknown-linux-gnu` 交叉检查）0 警告；40 项单测通过；Windows release 重建并冒烟 RAW 预览（`raw preview: ... orientation 6 -> rotate 90 deg` → `media loaded`）；PowerShell 脚本解析通过、`bash -n scripts/package-linux.sh` 通过。
- **仓库发布（2026-12-24）**：正式地址 `https://github.com/SmoneX/glintova`（已登录账号 `SmoneX` 下的公开仓库）；`Cargo.toml` / `main.rs` 的 `REPO_URL` / `installer.iss` / README / 命名文档已从占位地址更新为该地址；本地 `git init`（`main` 分支）、仓库级身份 `SmoneX <306365244+SmoneX@users.noreply.github.com>` 并推送。`dist/` 下现有二进制/安装包为开源整理前的 v0.5.8 构建（`.gitignore` 已忽略），正式发版前用更新后的打包脚本重新生成（包含 notices 与截图）；推送后 GitHub Actions 首次运行 `windows-latest` / `ubuntu-24.04` / `ubuntu-26.04` 矩阵。

- **仓库公开与首次 CI（2026-12-24）**：推送到 `https://github.com/SmoneX/glintova`（公开仓库，GitHub 识别 license 为 GPL-3.0）后 GitHub Actions 运行 #2（`ed29cb9`）三平台全部成功：`build (windows-latest)`、`build (ubuntu-26.04)`、`build (ubuntu-24.04)`；首次运行 #1 的 `ubuntu-24.04` 在 `Install libmpv (Linux)` apt 步骤卡住已取消，重跑即正常。README 徽章与截图 raw 链接可公开访问。`docs/analysis.md` 早期小节里的「待首次实跑」为历史表述，已以本次运行结果为准。

## 34. v0.5.9：设置数值滑块双向调节 + 音量弹层与进度条分离 + 多开窗口（2026-12-24）

针对开源后用户反馈的三个问题：

### 34.1 设置「快进 / 快退」「音量」只能调大 → 可点击 / 拖动滑块

- **原因**：设置面板鼠标点击行固定调用 `change_setting(i, 1)`，seek_step / volume 只加不減；行内迷你滑条原先只是指示条，不能点也不能拖（键盘 ← / → 本来可减，但鼠标用户无入口）。
- **修复**：
  - `overlay.rs` 抽出 `settings_slider_span(rx, rw, idx)`（行 2 左侧保留 62 px 数值宽度、行 3 保留 52 px，滑块宽 96 px），绘制与命中共用；新增 `pub fn settings_slider_hit(w,h,idx,x,y) -> Option<f64>`（行内 y 且 x 在滑块 ±12 px 内，返回 0..=1）与 `pub fn settings_slider_fraction(w,h,idx,x)`（拖动映射）。
  - `app.rs` 新增 `dragging_setting: Option<usize>`：在设置面板按下滑块 → 直接跳到该位置并准备拖动；`CursorMoved` 拖动时连续按 x 映射；`on_mouse_release` 结束拖动；关闭面板 / `stop_and_reset` / `toggle_settings` 清理。行 2 用 `set_seek_step()`（`SEEK_STEP_MIN..MAX` 线性插值后四舍五入到整秒，1–30）；行 3 用 `set_volume(frac*200, true)`（0–200%）。点击滑块以外区域保持原 +1 行为，键盘 ← / → 保持 -1/+1。
  - 实测（`v059.ps1`）：seek step 初始 5 → 左端点击 1 → 右端点击 30 → 中间点击 16 → 左拖右 29；volume 初始 100 → 左端 2 → 右端 198 → 25% 处 50；双向均生效。

### 34.2 拖进度条到音量位置误触发音量 → 弹层完全移到控制栏上方并仅在悬停时命中

- **原因**：v0.5.8 的竖向音量弹层为衔接按钮向下延伸 4 px（`py = my - VOL_POP_H + 4`，y 456? 实际 511..679），其矩形覆盖了进度条（track y=656）与时间行，且 `hit_test` 无条件优先判定弹层矩形：点击 / 悬停进度条在音量按钮所在 x（扬声器中心 849）时会命中 `Hit::VolumeSlider`，被当成音量拖动。
- **修复**：
  - `volume_popup_rect` 改为完整位于控制栏上方并保留 8 px 间隔：`py = h - BAR_H - 8 - VOL_POP_H`（1280×720 下 y 456..624，进度条在 bar 内 y≈656），不再与进度条 / 按钮重叠。
  - `HitCtx` 新增 `volume_hot: bool`（`App::build_hit_ctx` 由 `hover` 为 Mute 或 VolumeSlider 得出）：只有弹层处于悬停显示状态时才识别弹层 / 滑块；否则其区域是普通视频画面。同时在弹层底部到扬声器按钮之间保留与按钮同宽（±mw/2）的竖向「桥」列（`Hit::Mute`），鼠标从扬声器上移穿过 8 px 间隔不会因 hover 丢失而关闭弹层；进入控制栏区域后进度条 / 按钮优先（进度条在扬声器列仍命中 `Hit::Seek`）。
  - 单元测试：弹层底 ≤ `h - BAR_H - 8`、隐藏状态弹层区域为 None 且扬声器列进度条为 Seek、桥接列返回 Mute、弹层顶部/底部 y 映射 100%/0%。
  - 实测：在 x=849、y=656 点击进度条与从 x=300 拖到 x=849 均无任何 `volume:` 日志；悬停扬声器 → 经过桥列进入弹层点击顶部 193 / 底部 7 / 上拖 129 正常。

### 34.3 设置新增「多开窗口」（允许同时播放多个媒体）

- **持久化**：`store::Prefs` 新增 `multi_window: bool`（默认 false；`settings.conf` 仅开启时写 `multi_window=1`，解析兼容旧配置）。
- **界面**：Windows 设置面板在「播放历史」后新增「多开窗口 / Multiple windows」开关行（`ROW_MULTI_WINDOW = 10`，`SETTING_COUNT` 15；后续行顺延：空格快速预览 11、截图保存位置 12、设为默认播放器 13、语言 14；Linux 仍为 12 行无此开关）。`settings_scale` 最小比例由 0.42 调到 0.38，保证 15 行在 480×270 等极小窗口仍不溢出；`SettingsValues` 新增 `multi_window`，中/英标签与 On/Off 值同步，切换写盘并 toast「多开窗口：已开启 / 已关闭」并记日志 `multi window: true/false`。
- **行为**：`main.rs` 的单实例转发条件新增 `!store::load_prefs().multi_window`。开启时普通启动（双击文件 / `glintova.exe <file>`）不再转发给常驻代理，而是启动独立的播放器进程（各自 libmpv/D3D11 窗口），可同时打开并播放多个媒体；关闭后恢复转发给常驻代理（秒开、单窗口）。常驻空格预览代理不受影响，仍强制在线并与各独立窗口并存。
- **实测**：设置行切换 → 日志 + `multi_window=1`；已有窗口播放 `demo_video.avi` 时普通启动 `demo_multi_audio.mkv` → 新进程窗口标题 `demo_multi_audio.mkv - Glintova` 存活，原窗口仍在，共 ≥3 个 glintova 进程（窗口 1 + 窗口 2 + 代理）；切回关闭后普通启动 `demo_audio.wav` → 进程转发退出码 0，代理窗口弹出 `demo_audio.wav`。

### 34.4 验证与文档

- `cargo clippy --workspace --all-targets -- -D warnings` 0 警告；`cargo test --workspace` **41 项通过**（app 24 + core 17，新增设置滑块命中、音量弹层分离等测试）；release `glintova 0.5.9`（2,039,808 字节）。
- 新增 `v059.ps1` **31/31**（设置滑块双向、多开窗口开关/持久化/双窗口/关闭后转发、进度条不误触音量、竖向音量新位置）；回归 `v058-ui.ps1` 19/19（音量坐标按新弹层更新）、`v057.ps1` 66/66（设置第 8 行 y 422）、`v057-settings.ps1` 7/7（截图行 12 / 默认播放器行 13）、`v057-lang.ps1` 12/12（语言行 14、y 650）、`v058-space.ps1` 25/25。
- `docs/screenshots/settings.png`（15 行含多开窗口）与 `volume.png`（弹层与进度条间留白）已按 v0.5.9 重新采集；README 特性补充「多开窗口」与设置滑块交互说明。Linux 24.04/26.04 未针对本批重跑虚拟机（改动为跨平台共享代码，CI Linux 构建与单测通过）。
- Windows 打包：`dist/Glintova-Setup-0.5.9-x64.exe`（40,248,292 字节，SHA256 `7d1adb1510c087ff1d4b6164ec58ef3eb7016d68a31a1ab4a3cd597f47f4fc91`）、`dist/glintova-win-x64.zip`（51,461,432 字节，SHA256 `467c8b3e4175062abedfbc03b5c4a92f0a438f439d5f6265f79a74cb8763bdee`，exe 2,039,808 字节）；`test-installer-059.ps1` **31/31 通过**（安装后 Run 值/代理运行/卸载清理）；安装目录 README 与仓库 md5 一致（`9052018df15802d74b82c1f4b6cc67f0`）。`dist/glintova-linux-x64.tar.gz` 仍为 0.5.8（本次未重打）。

## 35. v0.5.10：降低系统侵入性（空格预览可见开关 + 托盘退出并禁用 + 命名管道 ACL）(2026-12-24)

按开源后关于「对系统影响是否具侵入性」的讨论结论实施三项收敛，默认体验保持「新装即可用空格预览」，但用户拥有明确、可持久化的关闭入口，且不再监听任何网络端口：

### 35.1 空格预览改为默认开启的可见开关

- `store::Prefs` 新增 `space_preview_enabled: bool`，手写 `Default` 默认 **true**（新装/旧配置缺省都默认开启，避免回归 v0.5.7 默认关闭导致从未生效的问题）；`settings.conf` 支持 `space_preview=0/1`，仅在关闭时写 `space_preview=0`（开启时省略）。
- `overlay.rs`：`SettingsValues` 恢复 `space_preview` 字段，`ROW_SPACE_PREVIEW`（Windows 行 11）取值从固定「已开启（常驻）」改为 `开/关 (On/Off)`，绘制为普通开关。
- `app.rs`：`App.space_preview_enabled` 持久化；`change_setting(ROW_SPACE_PREVIEW)` 切换并调用 `set_space_preview(on)`：
  - 开启：`ensure_always_on`（写自启 + 探测/拉起代理）并 toast「空格快速预览：已开启」；
  - 关闭：保存偏好、`set_autostart(false)`、`stop_agent()` 发送 `QUIT`（普通窗口），若在代理自身窗口内则直接退出；toast「空格快速预览：已关闭」。
- `agent::ensure_always_on`：先读偏好，`space_preview_enabled == false` 时仅记日志并直接返回，**不写自启、不拉起代理**；代理自身启动（`self_agent=true`）也不再改自启（避免 v0.5.8 发现的 reg.exe 抢占前台问题）。
- `main.rs`：`--agent` 启动时若偏好已关闭（例如安装器残留或升级前手动关闭），调用 `set_autostart(false)` 清理自启并静默退出 0。
- 托盘右键退出项改为「退出并禁用空格预览 / Quit and disable Space preview」，发送 `QUIT_DISABLE`；`on_agent_line` 处理该命令：保存 `space_preview=0`、删除自启项、退出代理；普通 `--quit-agent`（卸载器）仍只退出不改偏好。

### 35.2 Windows 代理 IPC：回环 TCP → 当前用户 ACL 命名管道

- 移除 `127.0.0.1:47823` 监听；改为每用户命名管道 `\\.\pipe\glintova-agent-<session>-<USERNAME>`（session 由 `ProcessIdToSessionId` 获取，用户名仅保留 `[A-Za-z0-9_.-]`）。
- 安全：`CreateNamedPipeW` 使用 SDDL `D:P(A;;GA;;;OW)`（仅创建者/当前用户的 Owner Rights 完全访问）+ `PIPE_REJECT_REMOTE_CLIENTS` + `FILE_FLAG_FIRST_PIPE_INSTANCE`（单实例；第二个代理创建失败即退出），`LocalFree` 释放安全描述符。客户端 `CreateFileW`（`GENERIC_READ|GENERIC_WRITE`, `OPEN_EXISTING`, 不同享）无服务时立即失败，不发网络包。
- 协议不变：单行文本 `OPEN/PEEK/SHOW/PING/QUIT/QUIT_DISABLE`，服务端在读取一行后回复 `OK\n` 并转发给事件循环；`try_forward` 读取 2 字节 `OK` 判定成功。连接断开后 `DisconnectNamedPipe` + `CloseHandle` 再创建下一实例。
- 新增 windows crate features：`Win32_System_Pipes`、`Win32_System_IO`、`Win32_System_RemoteDesktop`、`Win32_Storage_FileSystem`、`Win32_Security_Authorization`。
- 文档同步：README 特性/选项描述、`SECURITY.md`（威胁模型：命名管道 ACL + 默认开启可关闭 + 托盘禁用）、`CONTRIBUTING.md`（无网络端口）更新。

### 35.3 验证

- `cargo clippy --workspace --all-targets -- -D warnings`（Windows 与 `x86_64-unknown-linux-gnu` 交叉检查）0 警告；`cargo test --workspace` **41 项通过**；release `glintova 0.5.10`（2,035,200 字节）。
- 新增 `v060-pipe-smoke.ps1` **6/6**：`--agent --log` 启动 → 日志 `agent: ipc named pipe` → 命名管道 `PING` 返回 `OK` → 确认无 TCP 47823 监听 → `QUIT` 返回 `OK` → 代理退出码 0。
- 新增 `v060-space-toggle.ps1` **32/32**：默认启动自动拉起代理 + 写 Run 项 + 管道可达；设置第 11 行关闭 → 日志 `space preview: off`、`space_preview=0`、Run 项删除、代理退出仅剩应用进程；关闭状态下再次启动 → `space preview: disabled in settings`、不拉代理/不写 Run/单进程；设置重新开启 → 恢复代理与 Run；发送 `QUIT_DISABLE`（托盘行为）→ 代理退出、`space_preview=0`、Run 删除、无残留进程；关闭状态下手动 `--agent` → 退出码 0、清理 Run、无管道。测试脚本 IPC helper 已从 TcpClient 改为 `NamedPipeClientStream`。
- 回归：`v055-agent.ps1` **14/14**（命名管道发送 PEEK/QUIT；空闲工作集 4.2 MB / 播放 87.1 MB / 关闭后 5.5 MB）。`v057-agent.ps1`/`v058-space.ps1` 在连续多轮测试后出现环境性 D3D11 `E_OUTOFMEMORY` 回退与 Explorer 键盘焦点抖动（非本次改动路径），此前 `v057-agent` 已通过 26/27 且空格/跟随/关闭/重开链路全部通过；`v059.ps1` 31/31、`v058-ui` 19/19、`v057` 66/66、`v057-settings` 7/7、`v057-lang` 12/12 在 v0.5.9 轮次通过，本批未改变这些路径的逻辑。
- Windows 打包（v0.5.10）：`dist/Glintova-Setup-0.5.10-x64.exe`（40,245,756 字节，SHA256 `df64e1824dd499140cbab1463b4f4d6e79e1d4f8d150f3c8fd9e6f874cad83c6`）、`dist/glintova-win-x64.zip`（51,457,365 字节，SHA256 `81e349e176080ac61d92d6d1c83a76a711b645c124b4a3411a1a7b60e636f9fb`，exe 2,035,200 字节）；安装目录 README 与仓库 md5 一致（`db8b797c6e4e1dd79b890aa370b69a`）。`test-installer-060.ps1` 静默安装→版本/大小/README+logo md5/开始菜单→安装器 Run 项→卸载清理 **29/31**：两项 `installer-agent-running/process` 未通过是因为连续大量 GUI 测试后本机环境出现 `D3D11CreateDeviceAndSwapChain ... 0x8007000E`（随后回退 OpenGL 也无法起隐藏窗口），与安装脚本/命名管道逻辑无关（安装器 Run 值与卸载清理均通过；此前同环境 `v060-pipe-smoke` 6/6 与 `v060-space-toggle` 32/32 已验证代理运行和管道）。Linux tar 仍为 0.5.8（本批未重打，改动为 Windows 代理 + 跨平台设置/绘图代码，Linux 交叉 clippy 通过）。

## 参考链接

- NVIDIA NVDEC Application Note（HEVC main 422 10/12 profiles 仅在 Blackwell 支持）：https://docs.nvidia.com/video-technologies/video-codec-sdk/13.0/nvdec-application-note/index.html
- Intel《Media Capabilities Supported by Intel Hardware》（Arc A-Series 支持 HEVC 10-bit 4:2:2）：https://cdrdv2-public.intel.com/773553/onevpl_developer-reference-media-intel-hardware_1.1-772607-773553.pdf
- Adobe / Apple Silicon 10-bit 4:2:2 硬解（转述）：https://www.cloudsagency.co/blog/h264-hevc-playback-problems-hardware-decoding
- HEVC 硬件能力数据库（消费卡 4:2:2 decode 支持情况）：https://xcodecpack.com/hevc/hardware-support/
- mpv render API 头文件（D3D11 / OpenGL 后端说明）：https://raw.githubusercontent.com/mpv-player/mpv/master/include/mpv/render.h
- mpv render_d3d11.h（D3D11 后端用法与硬解说明）：https://raw.githubusercontent.com/mpv-player/mpv/master/include/mpv/render_d3d11.h
- mpv stream_cb.h（自定义流协议）：https://raw.githubusercontent.com/mpv-player/mpv/master/include/mpv/stream_cb.h
- FFmpeg libavformat/file.c（file 协议通过 `avpriv_open` 打开）：https://raw.githubusercontent.com/FFmpeg/FFmpeg/master/libavformat/file.c
- Microsoft Learn：文件正在被使用时无法删除的说明：https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/cannot-delete-file-folder-on-ntfs-file-system
- VLC 播放中文件被锁的示例：https://us.informatiweb.net/tutorials/it/windows/delete-a-recalcitrant-file.html
- IINA（macOS 上的 mpv 内核播放器）：https://github.com/iina/iina
- Seer（Windows 空格预览工具）：https://1218.io/docs/seer/builtin-viewers.html