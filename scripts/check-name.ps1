#requires -Version 7.0
# SPDX-License-Identifier: GPL-3.0-or-later
<#
.SYNOPSIS
    Re-check whether a candidate product / repository name is still unused on
    GitHub (user, repo, repository search), npm, crates.io, PyPI, Homebrew and DNS.

.EXAMPLE
    pwsh -File scripts\check-name.ps1 -Name glintova
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^[a-z][a-z0-9-]{1,30}$')]
    [string]$Name
)

$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'

function Get-Status {
    param([string]$Url, [hashtable]$Headers = @{ 'User-Agent' = 'glintova-name-check' })
    try {
        $r = Invoke-WebRequest -Uri $Url -Headers $Headers -MaximumRedirection 3 -SkipHttpErrorCheck -TimeoutSec 20
        return [int]$r.StatusCode
    } catch {
        return 0
    }
}

$results = [ordered]@{}

$results['github user']        = Get-Status "https://api.github.com/users/$Name"
$results['github repo (self)'] = Get-Status "https://api.github.com/repos/$Name/$Name"
$results['npm package']        = Get-Status "https://registry.npmjs.org/$Name"
$results['crates.io crate']    = Get-Status "https://crates.io/api/v1/crates/$Name"
$results['pypi project']       = Get-Status "https://pypi.org/pypi/$Name/json"
$results['homebrew formula']   = Get-Status "https://formulae.brew.sh/api/formula/$Name.json"
$results['homebrew cask']      = Get-Status "https://formulae.brew.sh/api/cask/$Name.json"

# GitHub repository search (exact token in the repo name).
$searchTotal = 'n/a'
try {
    $s = Invoke-RestMethod -Uri "https://api.github.com/search/repositories?q=$Name+in:name&per_page=1" -Headers @{ 'User-Agent' = 'glintova-name-check'; 'Accept' = 'application/vnd.github+json' } -TimeoutSec 20
    $searchTotal = [string]$s.total_count
} catch {
    if ($_.Exception.Response) { $searchTotal = "HTTP $([int]$_.Exception.Response.StatusCode)" }
}

# DNS: does <name>.com have NS records (i.e. a real site / parked domain)?
$dns = 'no NS'
try {
    $ns = Resolve-DnsName -Name "$Name.com" -Type NS -ErrorAction Stop -DnsOnly
    if ($ns) { $dns = 'has NS: ' + (($ns | Where-Object { $_.QueryType -eq 'NS' } | ForEach-Object NameHost) -join ', ') }
} catch {
    $dns = 'no NS (NXDOMAIN / none)'
}

$free = $true
Write-Host ""
Write-Host "Name check for '$Name'  ($(Get-Date -Format 'yyyy-MM-dd HH:mm'))"
Write-Host ("{0,-22} {1}" -f 'source', 'result')
Write-Host ("{0,-22} {1}" -f '------', '------')
foreach ($k in $results.Keys) {
    $code = $results[$k]
    $verdict = if ($code -eq 404) { 'free (404)' } else { "TAKEN or unknown ($code)" }
    if ($code -ne 404) { $free = $false }
    Write-Host ("{0,-22} {1}" -f $k, $verdict)
}
Write-Host ("{0,-22} {1}" -f 'github repo search', $searchTotal)
if ($searchTotal -notin @('0', 'n/a')) { $free = $false }
Write-Host ("{0,-22} {1}" -f 'domain NS', $dns)
Write-Host ""
if ($free) { Write-Host "RESULT: all direct lookups are 404 and repository search is 0 -> name looks FREE." }
else       { Write-Host "RESULT: name is NOT clearly free -> review the rows above." }