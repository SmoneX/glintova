# Contributing to Glintova

Thanks for taking a look! Glintova is a small, offline desktop media preview
player (Rust + libmpv). Contributions, bug reports and reproducible test
results are welcome. 中文或 English 均可。

## Reporting bugs

- Open an issue with: Glintova version (`glintova --version`), Windows/Linux
  version and desktop session (Xorg/Wayland), the file type that triggered the
  problem, and relevant lines from a log produced with `--log <file>`.
- Please avoid uploading personal media. A small synthetic file or a
  description of the format is enough; never include credentials, tokens or
  private paths.
- For security issues, follow [`SECURITY.md`](SECURITY.md) instead of opening
  a public issue.

## Development setup

Requirements: latest stable Rust toolchain (`rustup`), and:

- **Windows**: run `pwsh -File scripts\fetch-mpv.ps1` to download
  `libmpv-2.dll` into `third_party\mpv` (needs `curl.exe` or
  `Invoke-WebRequest`; the script checks the release's SHA-256 when published).
  For running, copy `third_party\mpv\libmpv-2.dll` next to
  `target\release\glintova.exe` or use `scripts\package-windows.ps1`.
- **Linux (Ubuntu 24.04+)**: install runtime `libmpv2` (and `fonts-noto-cjk`
  for Chinese UI); `sudo apt install libmpv2 fonts-noto-cjk` (build itself
  only needs Rust — libmpv is loaded at runtime).

Build and run:

```bash
cargo build --release
./target/release/glintova --log run.log path/to/media
```

Useful flags: `--peek` (borderless preview), `--gl` (OpenGL backend),
`--volume`, `--start`, `--help`. See README for the full feature list.

## Before opening a pull request

Run from the repository root:

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

For UI / platform changes, also do a quick real-window smoke test on the
affected OS (Windows or Linux Xorg) — unit tests cannot verify windowing,
libmpv rendering or hooks. If behavior or user-facing text changes, update
`README.md` and, for notable changes, add a short section to
`docs/analysis.md` (the project history log). Keep docs mostly Chinese like
the existing files; English comments in code are fine.

Guidelines:

- Keep changes focused; avoid unrelated refactors in the same PR.
- No telemetry, network calls or auto-updaters — Glintova is offline by
  design (the only socket is the loopback IPC used on Windows by the resident
  agent).
- Never commit `target/`, `dist/`, `third_party/`, real test media, logs,
  screenshots containing personal paths, or any secrets/keys.
- New source files should start with
  `SPDX-License-Identifier: GPL-3.0-or-later`.

## License

By contributing you agree that your contributions are licensed under
**GPL-3.0-or-later**, the same license as the project (inbound = outbound).
No CLA is required. You confirm that you have the right to submit the work
and that it contains no third-party code or assets incompatible with
GPL-3.0-or-later.

## Code of conduct

Be respectful and constructive. Harassment or discrimination is not
tolerated. Maintainers may edit or remove abusive content and block
participants when necessary.
