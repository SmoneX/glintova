# SPDX-License-Identifier: GPL-3.0-or-later
<#
.SYNOPSIS
    Download the latest libmpv-dev package (zhongfly/mpv-winbuild) and unpack it
    into third_party\mpv so glintova.exe can load libmpv-2.dll next to it.

.PARAMETER Tag
    Release tag to download, e.g. 2026-12-21-af4a2cd749. Default: latest release.

.PARAMETER Dest
    Destination directory. Default: <repo>\third_party\mpv

.PARAMETER Force
    Re-download even if libmpv-2.dll already exists in Dest.

.PARAMETER Sha256
    Expected SHA-256 (hex) of the downloaded .7z archive. When omitted, the
    release asset's `digest` field from the GitHub API is used if present;
    otherwise a warning is printed and the archive is not verified.

.EXAMPLE
    pwsh -File scripts\fetch-mpv.ps1
#>
[CmdletBinding()]
param(
    [string]$Tag = 'latest',
    [string]$Dest,
    [string]$Sha256,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $Dest) { $Dest = Join-Path $repoRoot 'third_party\mpv' }
$Dest = [System.IO.Path]::GetFullPath($Dest)

$target = Join-Path $Dest 'libmpv-2.dll'
if ((Test-Path $target) -and -not $Force) {
    Write-Host "libmpv already present: $target (use -Force to re-download)"
    exit 0
}

$apiBase = 'https://api.github.com/repos/zhongfly/mpv-winbuild/releases'
$headers = @{ 'User-Agent' = 'glintova-fetch-mpv'; 'Accept' = 'application/vnd.github+json' }
if ($env:GITHUB_TOKEN) { $headers['Authorization'] = "Bearer $($env:GITHUB_TOKEN)" }

if ($Tag -eq 'latest') {
    $release = Invoke-RestMethod -Uri "$apiBase/latest" -Headers $headers
} else {
    $release = Invoke-RestMethod -Uri "$apiBase/tags/$Tag" -Headers $headers
}
Write-Host "Release: $($release.tag_name)"

$asset = $release.assets | Where-Object { $_.name -match '^mpv-dev-x86_64-.*\.7z$' } | Select-Object -First 1
if (-not $asset) {
    throw "No mpv-dev-x86_64-*.7z asset found in release $($release.tag_name). Assets: $((($release.assets | ForEach-Object name) -join ', '))"
}

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("glintova-mpv-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp -Force | Out-Null
$archive = Join-Path $tmp $asset.name

# Expected SHA-256: explicit -Sha256 wins; else the release asset digest.
$expected = $null
if ($Sha256) {
    if ($Sha256 -notmatch '^[0-9a-fA-F]{64}$') { throw '-Sha256 must be a 64-character hex string.' }
    $expected = $Sha256.ToLowerInvariant()
} elseif ($asset.PSObject.Properties.Name -contains 'digest' -and $asset.digest -match '^sha256:([0-9a-fA-F]{64})$') {
    $expected = $Matches[1].ToLowerInvariant()
}
if (-not $expected) {
    Write-Warning "Release asset $($asset.name) has no sha256 digest; downloading without integrity verification (pass -Sha256 <hex> to pin)."
}

try {
    Write-Host "Downloading $($asset.name) ($([math]::Round($asset.size / 1MB, 1)) MB)..."
    $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
    if ($curl) {
        & $curl.Source -fL --retry 5 --retry-delay 2 -o $archive $asset.browser_download_url
        if ($LASTEXITCODE -ne 0) { throw "curl.exe failed with exit code $LASTEXITCODE" }
    } else {
        Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $archive -Headers @{ 'User-Agent' = 'glintova-fetch-mpv' }
    }

    $actual = (Get-FileHash -Path $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($expected -and $actual -ne $expected) {
        throw "SHA-256 mismatch for $($asset.name): expected $expected, got $actual. Refusing to extract."
    }
    if ($expected) { Write-Host "SHA-256 verified: $actual" }

    # Windows 10+ ships bsdtar which understands .7z archives.
    $extract = Join-Path $tmp 'x'
    New-Item -ItemType Directory -Path $extract -Force | Out-Null
    & tar.exe -xf $archive -C $extract
    if ($LASTEXITCODE -ne 0) { throw "tar.exe could not extract the archive (exit $LASTEXITCODE)" }

    New-Item -ItemType Directory -Path $Dest -Force | Out-Null
    Copy-Item -Path (Join-Path $extract '*') -Destination $Dest -Recurse -Force

    if (-not (Test-Path $target)) { throw "libmpv-2.dll not found after extraction" }
    $size = (Get-Item $target).Length
    Write-Host ("OK: {0} ({1:N1} MB)" -f $target, ($size / 1MB))
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}