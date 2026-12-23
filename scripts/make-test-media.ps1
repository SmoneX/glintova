# SPDX-License-Identifier: GPL-3.0-or-later
<#
.SYNOPSIS
    Generate small 10-bit 4:2:2 test clips (ProRes 422, HEVC 422 10-bit, H.264 422 10-bit)
    and a WAV tone, to verify how Glintova plays chroma-subsampled high-bit-depth sources.

.DESCRIPTION
    Requires ffmpeg on PATH (any full build, e.g. from zhongfly/mpv-winbuild or gyan.dev).
    Run glintova with --log to see which decoder / hwdec path was chosen:
        glintova.exe --log run.log test-media\prores_422_10bit.mov

.PARAMETER OutDir
    Output directory (default: <repo>\test-media)

.PARAMETER Seconds
    Clip duration in seconds (default: 5)

.PARAMETER Size
    Frame size (default: 1920x1080)
#>
[CmdletBinding()]
param(
    [string]$OutDir,
    [int]$Seconds = 5,
    [string]$Size = '1920x1080'
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $OutDir) { $OutDir = Join-Path $repoRoot 'test-media' }
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

$ffmpeg = Get-Command ffmpeg -ErrorAction SilentlyContinue
if (-not $ffmpeg) { throw "ffmpeg was not found on PATH. Install a full ffmpeg build and re-run." }
$ff = $ffmpeg.Source

function Invoke-Ffmpeg {
    param([string]$Name, [string[]]$FfArgs)
    $out = Join-Path $OutDir $Name
    Write-Host "==> $Name"
    & $ff -hide_banner -loglevel error -y @FfArgs $out
    if ($LASTEXITCODE -ne 0) {
        if (Test-Path $out) { Remove-Item -Force $out }
        Write-Warning "failed: $Name (ffmpeg exit $LASTEXITCODE)"
        return $false
    }
    Write-Host ("    OK  {0:N1} MB" -f ((Get-Item $out).Length / 1MB))
    return $true
}

$src = "testsrc2=s=${Size}:r=25:d=${Seconds}"

# 1) ProRes 422 (10-bit 4:2:2) in MOV — the classic NLE / camera intermediate.
Invoke-Ffmpeg 'prores_422_10bit.mov' @(
    '-f', 'lavfi', '-i', $src,
    '-vf', 'format=yuv422p10le',
    '-c:v', 'prores_ks', '-profile:v', '2', '-vendor', 'apl0',
    '-pix_fmt', 'yuv422p10le'
) | Out-Null

# 2) HEVC Main 422 10 (10-bit 4:2:2) in MP4 — XAVC / XF-HEVC / H.265 422 style.
$ok = Invoke-Ffmpeg 'hevc_422_10bit.mp4' @(
    '-f', 'lavfi', '-i', $src,
    '-vf', 'format=yuv422p10le',
    '-c:v', 'libx265', '-preset', 'fast',
    '-pix_fmt', 'yuv422p10le',
    '-x265-params', 'profile=main422-10:log-level=error',
    '-tag:v', 'hvc1'
)
if (-not $ok) {
    Write-Warning "libx265 in this ffmpeg build cannot encode 4:2:2 10-bit; skipping hevc_422_10bit.mp4."
}

# 3) H.264 High 4:2:2 10-bit in MP4 — GH5-style in-camera 422 10-bit.
$ok = Invoke-Ffmpeg 'h264_422_10bit.mp4' @(
    '-f', 'lavfi', '-i', $src,
    '-vf', 'format=yuv422p10le',
    '-c:v', 'libx264', '-preset', 'fast',
    '-pix_fmt', 'yuv422p10le',
    '-profile:v', 'high422'
)
if (-not $ok) {
    Write-Warning "libx264 in this ffmpeg build cannot encode 4:2:2 10-bit; skipping h264_422_10bit.mp4."
}

# 4) Plain 8-bit 4:2:0 HEVC baseline for comparison.
Invoke-Ffmpeg 'hevc_420_8bit.mp4' @(
    '-f', 'lavfi', '-i', $src,
    '-vf', 'format=yuv420p',
    '-c:v', 'libx265', '-preset', 'fast', '-pix_fmt', 'yuv420p',
    '-x265-params', 'log-level=error', '-tag:v', 'hvc1'
) | Out-Null

# 5) A short tone in WAV for audio / auto-close smoke tests.
Invoke-Ffmpeg 'tone_3s.wav' @(
    '-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=48000:duration=3',
    '-c:a', 'pcm_s16le'
) | Out-Null

Write-Host "Done. Output: $OutDir"