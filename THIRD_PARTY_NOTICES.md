# Third-Party Notices

Glintova itself is licensed under **GPL-3.0-or-later** (see [`LICENSE`](LICENSE)).
This file summarizes the third-party components involved in building and
distributing Glintova and how their licenses are satisfied.

## Runtime / distributed binaries

### libmpv, mpv and FFmpeg (Windows release)

The Windows release (`dist/glintova-win-x64`, the installer and the zip)
bundles `libmpv-2.dll`, taken unmodified from the third-party build project
[zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild)
(`mpv-dev-x86_64-*.7z`, release asset; the build shipped with v0.5.8 reports
`v0.42.0-303-gaf4a2cd74`).

- **mpv** — <https://github.com/mpv-player/mpv> — GPLv2-or-later (this build
  enables GPL components). License text:
  <https://www.gnu.org/licenses/old-licenses/gpl-2.0.html>.
- **FFmpeg** (statically linked into `libmpv-2.dll` by the build) —
  <https://ffmpeg.org> / <https://github.com/FFmpeg/FFmpeg> — GPL/LGPL
  (components enabled by the build; GPLv2+ / LGPLv2.1+). License texts:
  <https://www.gnu.org/licenses/old-licenses/gpl-2.0.html>,
  <https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html>.
- **mpv-winbuild** (build scripts, patches, packaging) —
  <https://github.com/zhongfly/mpv-winbuild> — see its repository for build
  scripts and source downloads.

GPLv2-or-later components are compatible with Glintova's GPL-3.0-or-later
license. The corresponding source code for mpv, FFmpeg and the mpv-winbuild
build recipe is available from the upstream repositories above (and from the
mpv-winbuild release/source archives). `scripts/fetch-mpv.ps1` downloads the
same build; pass the matching release tag via `-Tag` and verify the SHA-256
digest (`-Sha256`) for reproducible builds.

**Linux releases do not bundle libmpv.** Install the distribution package at
runtime (`sudo apt install libmpv2` on Ubuntu 24.04+); its source and license
are provided by the distribution (mpv / FFmpeg, GPL/LGPL).

### Fonts

No font files are bundled. On Linux the UI uses the system `Noto Sans CJK SC`
(or whatever fontconfig substitutes); on Windows the system CJK UI font is
used.

## Rust dependencies

All Rust crates compiled into Glintova are permissively licensed (MIT,
Apache-2.0, BSD-2/3-Clause, ISC, Zlib, Unicode-3.0 or Unlicense, or a
disjunction that includes one of these), and are compatible with
GPL-3.0-or-later. Exact resolved versions are pinned in `Cargo.lock`; the full
license texts ship with each crate from crates.io and can be listed with
`cargo metadata --format-version 1`.

Direct dependencies:

| Crate | Version | License | Used for |
|---|---|---|---|
| `winit` | 0.30 | Apache-2.0 | Window creation and input |
| `raw-window-handle` | 0.6 | MIT OR Apache-2.0 OR Zlib | Native window handle interop |
| `rfd` | 0.18 | MIT | Native file/folder dialogs (xdg-portal on Linux) |
| `glutin` | 0.32 | Apache-2.0 | OpenGL context creation (Linux / `--gl`) |
| `glutin-winit` | 0.5 | MIT | glutin/winit glue |
| `gl` | 0.14 | Apache-2.0 | OpenGL function loader |
| `png` | 0.18 | MIT OR Apache-2.0 | Decoding the embedded app icon; PSD fallback PNG encode |
| `psd` | 0.3 | MIT/Apache-2.0 | PSD composite fallback decoder |
| `windows` | 0.101 | MIT OR Apache-2.0 | Win32 bindings (Windows only) |
| `libloading` | 0.8 | ISC | Runtime loading of libmpv |

Transitive dependencies (resolved in `Cargo.lock`, 220 packages in total at
v0.5.8) are under MIT / Apache-2.0 / BSD / ISC / Zlib / Unicode-3.0 /
Unlicense or compatible dual licenses. No transitive dependency is
copyleft-only.

## Development / packaging tools (not distributed with the app)

- **Inno Setup 6** — used to compile the Windows installer; see the Inno
  Setup license (<https://jrsoftware.org/isinfo.php>). Setup binaries embed
  Inno Setup's own code, not Glintova code.
- **Rust toolchain**, **Cargo**, **GitHub Actions** runners, **VirtualBox**,
  **Ubuntu** — build/test infrastructure only.
- **`scripts/make-test-media.ps1`** requires a user-installed `ffmpeg`; no
  ffmpeg binary is redistributed.
- **PowerShell scripts** (`scripts/*.ps1`) are part of this repository under
  GPL-3.0-or-later and only run on the developer/CI machine.

## Assets

The application icon and logo (`assets/logo.png`, `icon-128.png`,
`icon-256.png`, `glintova.ico`) are vector-drawn by `scripts/make-icon.ps1`
in this repository and are original project artwork released under
GPL-3.0-or-later. UI screenshots under `docs/screenshots/` show the app with
synthetic test media generated for this project.

## No warranty

Third-party components are provided under their own licenses, without
warranty of any kind. See each upstream project for details.
