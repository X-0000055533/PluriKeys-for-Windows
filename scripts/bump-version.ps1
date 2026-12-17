# SPDX-License-Identifier: MIT
# Copyright (c) 2026 PluriKeys Project
#
# Interactive / CLI version bumper for PluriKeys for Windows.
# Usage:
#   .\scripts\bump-version.ps1           # prompts for target version
#   .\scripts\bump-version.ps1 1.3.2     # updates directly to 1.3.2

[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [string]$Version
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$cargoPath = Join-Path $repoRoot "Cargo.toml"
$cargoContent = [System.IO.File]::ReadAllText($cargoPath)
$currentMatch = [regex]::Match($cargoContent, '(?m)^version\s*=\s*"([^"]+)"')
$currentVer = if ($currentMatch.Success) { $currentMatch.Groups[1].Value } else { "unknown" }

if ([string]::IsNullOrWhiteSpace($Version)) {
    $Version = Read-Host "请输入要更新到的版本号 (当前: $currentVer，例如 1.3.2)"
}

$Version = $Version.Trim().TrimStart('v', 'V')
if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "版本号格式无效: '$Version'，请使用 X.Y.Z 格式（例如 1.3.2）。"
}

$parts = $Version.Split('.')
$commaVer = "$($parts[0]),$($parts[1]),$($parts[2]),0"
$quadVer  = "$Version.0"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function Update-FilePattern {
    param(
        [string]$RelPath,
        [hashtable[]]$Replacements
    )
    $fullPath = Join-Path $repoRoot $RelPath
    if (-not (Test-Path $fullPath)) {
        throw "找不到文件: $RelPath"
    }
    $text = [System.IO.File]::ReadAllText($fullPath)
    foreach ($rep in $Replacements) {
        $pattern = $rep.Pattern
        $replacement = $rep.Replacement
        if (-not [regex]::IsMatch($text, $pattern)) {
            throw "在 $RelPath 中未匹配到预期版本字段: $pattern"
        }
        $text = [regex]::Replace($text, $pattern, $replacement)
    }
    [System.IO.File]::WriteAllText($fullPath, $text, $utf8NoBom)
    Write-Host "  [OK] $RelPath"
}

Write-Host "Updating PluriKeys version: $currentVer -> $Version"

Update-FilePattern "Cargo.toml" @(
    @{ Pattern = '(?m)^(version\s*=\s*")[^"]+(")'; Replacement = "`${1}$Version`${2}" }
)

Update-FilePattern "installer/plurikeys-setup.iss" @(
    @{ Pattern = '(?m)^(#define\s+MyAppVersion\s+")[^"]+(")'; Replacement = "`${1}$Version`${2}" }
)

Update-FilePattern "installer/version.wxi" @(
    @{ Pattern = '(Version\s*=\s*")[^"]+(")'; Replacement = "`${1}$Version`${2}" }
)

Update-FilePattern "tip/rc/version.rc" @(
    @{ Pattern = '(?m)^(#define\s+VER_FILEVERSION\s+)\d+,\d+,\d+,\d+'; Replacement = "`${1}$commaVer" },
    @{ Pattern = '(?m)^(#define\s+VER_FILEVERSION_STR\s+")[^"]+(")'; Replacement = "`${1}$quadVer\0`${2}" },
    @{ Pattern = '(?m)^(#define\s+VER_PRODUCTVERSION\s+)\d+,\d+,\d+,\d+'; Replacement = "`${1}$commaVer" },
    @{ Pattern = '(?m)^(#define\s+VER_PRODUCTVERSION_STR\s+")[^"]+(")'; Replacement = "`${1}$Version\0`${2}" }
)

Update-FilePattern "crates/plurikeys_settings/rc/settings.rc" @(
    @{ Pattern = '(?m)^(\s*FILEVERSION\s+)\d+,\d+,\d+,\d+'; Replacement = "`${1}$commaVer" },
    @{ Pattern = '(?m)^(\s*PRODUCTVERSION\s+)\d+,\d+,\d+,\d+'; Replacement = "`${1}$commaVer" },
    @{ Pattern = '(VALUE\s+"FileVersion",\s*")[^"]+(")'; Replacement = "`${1}$quadVer\0`${2}" },
    @{ Pattern = '(VALUE\s+"ProductVersion",\s*")[^"]+(")'; Replacement = "`${1}$Version\0`${2}" }
)

Write-Host ""
Write-Host "已全部更新至 $Version。如需同步 Cargo.lock，可运行: cargo check --workspace"
