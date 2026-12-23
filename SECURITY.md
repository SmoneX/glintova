# Security Policy

## Supported versions

Only the latest release line receives security fixes. At the time of writing
that is **v0.5.8** (Windows x64 and Linux x64).

## Reporting a vulnerability

Please **do not** open a public issue for exploitable problems. After the
repository is public, use GitHub's private vulnerability reporting:
**Security → Report a vulnerability** on the repository page (or the repo's
"Advisories" tab). Include:

- affected version and OS (Windows / Linux, desktop session),
- steps to reproduce and impact,
- any relevant log excerpt (`--log <file>`), with personal paths removed.

This is a small volunteer project; reports are handled on a best-effort basis.
Please allow time for a fix before public disclosure.

## Scope and threat model

Glintova is a local, offline media viewer. It has no telemetry, no
auto-updater and makes no outbound network connections. Areas in scope:

- **Media decoding (libmpv / FFmpeg)**: parsing of untrusted media is done by
  libmpv/FFmpeg. Memory-safety bugs in those libraries are upstream issues;
  report them to mpv/FFmpeg, but do tell us so we can update the bundled
  Windows `libmpv-2.dll` (`scripts/fetch-mpv.ps1 -Tag <release>`) or advise
  Linux users to update their `libmpv2` package.
- **Raw preview extraction (`crates/glintova-app/src/raw.rs`)** and **PSD
  fallback (`psd` crate)**: these parse untrusted files locally; panics or
  out-of-bounds reads are in scope. Extraction is size-bounded (48 MB preview
  cap) and writes temporary JPEG/PNG previews to the OS temp directory, which
  are removed on file switch / exit.
- **Windows resident agent (`crates/glintova-app/src/agent.rs`)**:
  - Listens on loopback TCP `127.0.0.1:47823` (not configurable) and accepts
    line commands `OPEN <path>`, `PEEK <path>`, `SHOW`, `PING`, `QUIT` from
    **any local process of the same user session**, without authentication.
    It does not expose file contents over the socket; it only asks the warm
    player window to open a path or quit. On multi-user systems, other local
    users are not expected to reach the loopback port; report if you find
    otherwise.
  - Installs a global low-level keyboard hook (`WH_KEYBOARD_LL`). It only
    swallows Space when the foreground window is Explorer, the monitor cache
    says a single media file is selected, and focus is not an editable
    control. It never intercepts input in other applications, elevated
    windows or the secure desktop.
  - Writes HKCU `Run\GlintovaQuickPreview` to auto-start the agent and
    recreates it on each launch (forced preview mode); the uninstaller runs
    `glintova.exe --quit-agent` and removes the Run value. This is by design,
    not a persistence bug — but report bypasses or leftovers on uninstall.
- **File associations (Windows)**: `Set as default player` only writes HKCU
  ProgID/OpenWithProgids/Capabilities and opens Windows Default Apps; it does
  not bypass Windows UserChoice protection.
- **Local data**: `%APPDATA%\Glintova\settings.conf` and `history.txt` (only
  when history is enabled) are plain text; screenshots go to the configured
  folder (`Pictures\Glintova` by default). Paths of opened files may appear in
  logs when `--log` is used.
- **Supply chain / packaging**: Windows installers are unsigned (SmartScreen
  may warn). `scripts/fetch-mpv.ps1` verifies the downloaded libmpv archive's
  SHA-256 when the GitHub release publishes a digest, or when `-Sha256` is
  passed; always verify hashes of release artifacts from official sources.
  If you find a way to make the build download or embed unintended code,
  report it privately.

Out of scope: issues requiring an already-compromised machine or
administrator-level local attacker; lack of code signing certificates;
third-party FFmpeg/mpv/SDL/GPU-driver vulnerabilities (report upstream, but
we welcome a heads-up); social engineering.
