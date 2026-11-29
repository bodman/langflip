<#
.SYNOPSIS
    Launches a clean, disposable Windows 11 Sandbox with LangFlip mounted and runs
    the automated clean-room smoke checks + interactive test desktop.

.EXAMPLE
    .\tests\sandbox\launch-sandbox.ps1
    .\tests\sandbox\launch-sandbox.ps1 -ExePath .\dist\langflip.exe
    .\tests\sandbox\launch-sandbox.ps1 -DownloadLatest
#>
[CmdletBinding()]
param(
    [string]$ExePath = "",
    [switch]$DownloadLatest
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$SandboxDir = $PSScriptRoot
$RepoRoot   = (Resolve-Path (Join-Path $SandboxDir "..\..")).Path

# Windows Sandbox <HostFolder> requires local drive paths (UNC/\\wsl$ paths are rejected).
if ($SandboxDir.StartsWith("\\")) {
    $LocalBase = Join-Path $env:TEMP "langflip-sandbox"
    $StageDir  = Join-Path $LocalBase "stage"
    $OutputDir = Join-Path $LocalBase "output"
    Write-Host "Detected UNC/WSL path; staging Sandbox folders locally under $LocalBase" -ForegroundColor Yellow
} else {
    $StageDir  = Join-Path $SandboxDir ".stage"
    $OutputDir = Join-Path $SandboxDir "output"
}

New-Item -ItemType Directory -Force -Path $StageDir, $OutputDir | Out-Null

# Locate langflip.exe unless -DownloadLatest is explicitly requested.
if (-not $DownloadLatest) {
    if ([string]::IsNullOrWhiteSpace($ExePath)) {
        $candidates = @(
            (Join-Path $RepoRoot "dist\langflip.exe"),
            (Join-Path $RepoRoot "target\x86_64-pc-windows-msvc\release\langflip.exe"),
            (Join-Path $RepoRoot "target\x86_64-pc-windows-gnu\release\langflip.exe")
        )
        $ExePath = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    }

    if ([string]::IsNullOrWhiteSpace($ExePath) -or -not (Test-Path $ExePath)) {
        throw "Could not find langflip.exe. Pass -ExePath <path> or use -DownloadLatest to test downloading the latest GitHub Release inside Sandbox."
    }

    Copy-Item -Force $ExePath (Join-Path $StageDir "langflip.exe")
    $shaPath = Join-Path (Split-Path $ExePath -Parent) "SHA256SUMS.txt"
    if (Test-Path $shaPath) {
        Copy-Item -Force $shaPath (Join-Path $StageDir "SHA256SUMS.txt")
    }
    Write-Host "Staged binary: $ExePath" -ForegroundColor Cyan
} else {
    Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $StageDir "langflip.exe")
    Write-Host "Sandbox will download the latest GitHub Release (with Mark-of-the-Web)." -ForegroundColor Cyan
}

Copy-Item -Force (Join-Path $SandboxDir "sandbox-bootstrap.ps1") (Join-Path $StageDir "sandbox-bootstrap.ps1")

$downloadArg = if ($DownloadLatest) { "-DownloadLatest" } else { "" }
$wsbPath = Join-Path $StageDir "langflip-generated.wsb"

$wsbXml = @"
<Configuration>
  <VGpu>Enable</VGpu>
  <Networking>Enable</Networking>
  <AudioInput>Disable</AudioInput>
  <VideoInput>Disable</VideoInput>
  <ProtectedClient>Disable</ProtectedClient>
  <MappedFolders>
    <MappedFolder>
      <HostFolder>$StageDir</HostFolder>
      <SandboxFolder>C:\LangFlipInput</SandboxFolder>
      <ReadOnly>true</ReadOnly>
    </MappedFolder>
    <MappedFolder>
      <HostFolder>$OutputDir</HostFolder>
      <SandboxFolder>C:\LangFlipOutput</SandboxFolder>
      <ReadOnly>false</ReadOnly>
    </MappedFolder>
  </MappedFolders>
  <LogonCommand>
    <Command>powershell.exe -NoExit -ExecutionPolicy Bypass -File C:\LangFlipInput\sandbox-bootstrap.ps1 $downloadArg</Command>
  </LogonCommand>
</Configuration>
"@

Set-Content -Path $wsbPath -Value $wsbXml -Encoding UTF8

# Verify Windows Sandbox is available (System32 on 23H2 or WindowsApps MSIX on 24H2+)
$wsbExe = Get-Command "WindowsSandbox.exe" -ErrorAction SilentlyContinue
if (-not $wsbExe) {
    Write-Warning "WindowsSandbox.exe was not found in PATH."
    Write-Host "If Windows Sandbox is not enabled yet on Windows 11 Pro, run this once in an Admin PowerShell and reboot:" -ForegroundColor Yellow
    Write-Host '  Enable-WindowsOptionalFeature -FeatureName "Containers-DisposableClientVM" -All -Online' -ForegroundColor White
    exit 1
}

Write-Host "Launching Windows Sandbox using $wsbPath ..." -ForegroundColor Green
Write-Host "Automated report will be written to: $(Join-Path $OutputDir 'sandbox-report.txt')" -ForegroundColor Gray
Invoke-Item -Path $wsbPath
