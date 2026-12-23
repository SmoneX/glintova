# SPDX-License-Identifier: GPL-3.0-or-later
<#
.SYNOPSIS
    Assemble a redistributable Windows folder (dist\glintova-win-x64) containing
    glintova.exe, libmpv-2.dll, LICENSE and README.

.EXAMPLE
    pwsh -File scripts\package-windows.ps1
    pwsh -File scripts\package-windows.ps1 -Zip
#>
[CmdletBinding()]
param(
    [switch]$Zip
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot

$exe = Join-Path $repoRoot 'target\release\glintova.exe'
$dll = Join-Path $repoRoot 'third_party\mpv\libmpv-2.dll'
if (-not (Test-Path $exe)) { throw "Missing $exe — run `cargo build --release` first." }
if (-not (Test-Path $dll)) { throw "Missing $dll — run `scripts\fetch-mpv.ps1` first." }

$out = Join-Path $repoRoot 'dist\glintova-win-x64'
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Path $out -Force | Out-Null

Copy-Item $exe $out
Copy-Item $dll $out
foreach ($f in 'LICENSE', 'README.md', 'THIRD_PARTY_NOTICES.md', 'CONTRIBUTING.md', 'SECURITY.md') {
    $src = Join-Path $repoRoot $f
    if (Test-Path $src) { Copy-Item $src $out }
}
# README logo (assets/logo.png); the exe icon itself is compiled into glintova.exe.
$logo = Join-Path $repoRoot 'assets\logo.png'
if (Test-Path $logo) {
    New-Item -ItemType Directory -Path (Join-Path $out 'assets') -Force | Out-Null
    Copy-Item $logo (Join-Path $out 'assets')
}
# README screenshots (docs/screenshots); keeps README image links valid in the package.
$shots = Join-Path $repoRoot 'docs\screenshots'
if (Test-Path $shots) {
    $shotOut = Join-Path $out 'docs\screenshots'
    New-Item -ItemType Directory -Path $shotOut -Force | Out-Null
    Copy-Item (Join-Path $shots '*.png') $shotOut
}

# A tiny launcher so users can drop a file onto it or run it from anywhere.
@'
@echo off
rem Glintova launcher: pass all arguments to glintova.exe next to this script.
"%~dp0glintova.exe" %*
'@ | Set-Content -Path (Join-Path $out 'glintova.cmd') -Encoding ascii

$exeSize = [math]::Round((Get-Item $exe).Length / 1KB, 1)
$dllSize = [math]::Round((Get-Item $dll).Length / 1MB, 1)
Write-Host "Packaged: $out (glintova.exe ${exeSize} KB + libmpv-2.dll ${dllSize} MB)"

if ($Zip) {
    $zipPath = Join-Path $repoRoot 'dist\glintova-win-x64.zip'
    if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
    Compress-Archive -Path (Join-Path $out '*') -DestinationPath $zipPath
    Write-Host "Zip: $zipPath"
}