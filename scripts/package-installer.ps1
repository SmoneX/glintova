# SPDX-License-Identifier: GPL-3.0-or-later
<#
.SYNOPSIS
    Build the Windows installer (dist\Glintova-Setup-<version>-x64.exe) with
    Inno Setup 6. Refreshes dist\glintova-win-x64 first.

.EXAMPLE
    pwsh -File scripts\package-installer.ps1
#>
[CmdletBinding()]
param(
    [string]$Iscc
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot

$cargo = Get-Content (Join-Path $repoRoot 'Cargo.toml') -Raw
$m = [regex]::Match($cargo, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $m.Success) { throw 'Could not read the workspace version from Cargo.toml' }
$version = $m.Groups[1].Value

if (-not $Iscc) {
    $cands = @(
        $env:ISCC,
        (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
        (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
        (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')
    )
    foreach ($c in $cands) {
        if ($c -and (Test-Path $c)) { $Iscc = $c; break }
    }
}
if (-not $Iscc) {
    $cmd = Get-Command iscc.exe -ErrorAction SilentlyContinue
    if ($cmd) { $Iscc = $cmd.Source }
}
if (-not $Iscc) {
    throw 'ISCC.exe (Inno Setup 6) not found. Install Inno Setup 6 or pass -Iscc <path>.'
}

# Refresh the stage folder (glintova.exe, libmpv-2.dll, README, assets\logo.png).
& (Join-Path $PSScriptRoot 'package-windows.ps1')

$iss = Join-Path $PSScriptRoot 'installer.iss'
& $Iscc "/DMyAppVersion=$version" $iss
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }

$setup = Join-Path $repoRoot "dist\Glintova-Setup-$version-x64.exe"
if (-not (Test-Path $setup)) { throw "Expected installer not found: $setup" }
$size = [math]::Round((Get-Item $setup).Length / 1MB, 1)
Write-Host "Installer: $setup ($size MB)"
