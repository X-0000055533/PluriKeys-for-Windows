# SPDX-License-Identifier: MIT
# Copyright (c) 2026 PluriKeys Project
# PluriKeys for Windows — 测试 / 编译 / 打包 / SHA256 一键构建脚本
#
# 用法（在 PluriKeys-Windows 项目根目录运行）:
#   .\scripts\build-release.ps1
# 可选参数:
#   -SkipTests         跳过 cargo test
#   -Install           打包完成后直接启动安装向导
#   -SelfSign          仅限开发者本机测试：使用本地自签名证书签署产物（默认关闭）
#   -CertSubject "..." 自定义本地自签名证书主题（仅与 -SelfSign 联用）
#   -TimestampUrl "..." 时间戳服务器（仅与 -SelfSign 联用）

[CmdletBinding()]
param(
    [string]$RepoRoot = "",
    [string]$CertSubject = "CN=PluriKeys Local Dev",
    [string]$TimestampUrl = "http://timestamp.digicert.com",
    [switch]$SkipTests,
    [switch]$SelfSign,
    [switch]$Install
)

$ErrorActionPreference = "Stop"

function Write-Step([string]$Msg) {
    Write-Host ""
    Write-Host "==> $Msg" -ForegroundColor Cyan
}

function Test-IsAdmin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Resolve-RepoRoot([string]$Hint) {
    $candidates = @()
    if ($Hint) { $candidates += $Hint }
    $candidates += (Get-Location).Path
    if ($PSScriptRoot) {
        $candidates += $PSScriptRoot
        $candidates += (Split-Path -Parent $PSScriptRoot)
    }
    foreach ($dir in $candidates) {
        if ($dir -and (Test-Path (Join-Path $dir "Cargo.toml")) -and (Test-Path (Join-Path $dir "installer\plurikeys-setup.iss"))) {
            return (Resolve-Path $dir).Path
        }
    }
    throw "未找到 PluriKeys-Windows 项目根目录（需包含 Cargo.toml 与 installer\plurikeys-setup.iss）。请先 cd 到项目根目录，或传入 -RepoRoot 参数。"
}

function Get-OrCreate-CodeSignCert([string]$Subject) {
    $cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
        Where-Object { $_.Subject -eq $Subject -and $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date) } |
        Sort-Object NotAfter -Descending |
        Select-Object -First 1

    if (-not $cert) {
        Write-Host "未找到现有证书 '$Subject'，正在创建新的本地代码签名证书..." -ForegroundColor Yellow
        $cert = New-SelfSignedCertificate `
            -Type CodeSigningCert `
            -Subject $Subject `
            -CertStoreLocation "Cert:\CurrentUser\My" `
            -NotAfter (Get-Date).AddYears(5)
    } else {
        Write-Host "复用现有证书: $($cert.Subject) ($($cert.Thumbprint))" -ForegroundColor Green
    }

    $inRoot = Get-ChildItem Cert:\LocalMachine\Root | Where-Object { $_.Thumbprint -eq $cert.Thumbprint }
    $inPub  = Get-ChildItem Cert:\LocalMachine\TrustedPublisher | Where-Object { $_.Thumbprint -eq $cert.Thumbprint }
    if (-not $inRoot -or -not $inPub) {
        if (Test-IsAdmin) {
            $tmpCer = Join-Path $env:TEMP "PluriKeysLocalDev-$($cert.Thumbprint).cer"
            try {
                Export-Certificate -Cert $cert -FilePath $tmpCer -Force | Out-Null
                if (-not $inRoot) {
                    Import-Certificate -FilePath $tmpCer -CertStoreLocation "Cert:\LocalMachine\Root" | Out-Null
                }
                if (-not $inPub) {
                    Import-Certificate -FilePath $tmpCer -CertStoreLocation "Cert:\LocalMachine\TrustedPublisher" | Out-Null
                }
                Write-Host "已将证书导入本机受信任根证书颁发机构与受信任发布者。" -ForegroundColor Green
            } finally {
                Remove-Item $tmpCer -Force -ErrorAction SilentlyContinue
            }
        } else {
            Write-Warning "当前不是管理员 PowerShell，无法自动导入 LocalMachine\Root 信任库。签名仍会执行，但本机验证可能显示 UnknownError。"
        }
    }
    return $cert
}

function Invoke-SignFile([string]$FilePath, $Cert, [string]$TsUrl) {
    if (-not (Test-Path $FilePath)) {
        throw "待签名文件不存在: $FilePath"
    }
    if ($TsUrl) {
        $sig = Set-AuthenticodeSignature -FilePath $FilePath -Certificate $Cert -HashAlgorithm SHA256 -TimestampServer $TsUrl
        if ($sig.Status -eq "UnknownError" -and $sig.StatusMessage -like "*timestamp*") {
            Write-Warning "时间戳服务器不可达，回退为无时间戳签名: $FilePath"
            $sig = Set-AuthenticodeSignature -FilePath $FilePath -Certificate $Cert -HashAlgorithm SHA256
        }
        return $sig
    }
    return Set-AuthenticodeSignature -FilePath $FilePath -Certificate $Cert -HashAlgorithm SHA256
}

$root = Resolve-RepoRoot $RepoRoot
Push-Location $root
try {
    Write-Host "项目根目录: $root" -ForegroundColor DarkGray

    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "未找到 cargo，请先安装 Rust 工具链。"
    }

    # 1. 单元测试
    if (-not $SkipTests) {
        Write-Step "[1/4] 运行工作区测试 (cargo test --workspace)"
        & cargo test --workspace
        if ($LASTEXITCODE -ne 0) { throw "cargo test 失败 (exit code $LASTEXITCODE)" }
    } else {
        Write-Step "[1/4] 已跳过测试 (-SkipTests)"
    }

    # 2. 编译 x64 + x86 Release 全部二进制
    Write-Step "[2/4] 编译 x64 + x86 Release 二进制 (cargo xtask build-installer --release)"
    & cargo xtask build-installer --release
    if ($LASTEXITCODE -ne 0) { throw "cargo xtask build-installer 失败 (exit code $LASTEXITCODE)" }

    $innerFiles = @(
        (Join-Path $root "build\x64\plurikeys_tip.dll"),
        (Join-Path $root "build\x86\plurikeys_tip.dll"),
        (Join-Path $root "build\tsfreg.exe"),
        (Join-Path $root "build\plurikeys_settings.exe")
    )

    $cert = $null
    if ($SelfSign) {
        Write-Step "[可选] 正在使用本机自签名证书签署 DLL / EXE (-SelfSign)"
        $cert = Get-OrCreate-CodeSignCert $CertSubject
        foreach ($f in $innerFiles) {
            $res = Invoke-SignFile -FilePath $f -Cert $cert -TsUrl $TimestampUrl
            Write-Host ("  [Signed] {0} -> {1}" -f (Split-Path -Leaf $f), $res.Status)
        }
    }

    # 3. 打包 35 语 Inno Setup 安装包
    Write-Step "[3/4] 打包 35 语 Inno Setup 安装程序 (cargo xtask package-installer)"
    & cargo xtask package-installer
    if ($LASTEXITCODE -ne 0) { throw "cargo xtask package-installer 失败 (exit code $LASTEXITCODE)" }

    $setupExe = Join-Path $root "build\PluriKeys-Windows-Setup.exe"
    if (-not (Test-Path $setupExe)) {
        throw "未找到生成的安装程序: $setupExe"
    }

    if ($SelfSign) {
        $null = Invoke-SignFile -FilePath $setupExe -Cert $cert -TsUrl $TimestampUrl
        $allFiles = $innerFiles + @($setupExe)
        $report = foreach ($f in $allFiles) {
            $s = Get-AuthenticodeSignature $f
            [PSCustomObject]@{
                File   = $f.Substring($root.Length + 1)
                Status = $s.Status
                Signer = if ($s.SignerCertificate) { $s.SignerCertificate.Subject } else { "-" }
            }
        }
        $report | Format-Table -AutoSize
    }

    # 4. 生成 SHA256SUMS.txt
    Write-Step "[4/4] 计算 SHA-256 校验值"
    $hash = (Get-FileHash -Algorithm SHA256 -Path $setupExe).Hash.ToLowerInvariant()
    $sumsPath = Join-Path $root "build\SHA256SUMS.txt"
    "$hash  PluriKeys-Windows-Setup.exe" | Out-File -FilePath $sumsPath -Encoding ascii
    Write-Host "  $hash  PluriKeys-Windows-Setup.exe" -ForegroundColor Green

    Write-Host ""
    Write-Host "完成! 安装包路径: $setupExe" -ForegroundColor Green
    Write-Host "校验文件: $sumsPath" -ForegroundColor Green

    if ($Install) {
        Write-Step "启动安装向导..."
        Start-Process -FilePath $setupExe
    }
} finally {
    Pop-Location
}
