<#
.SYNOPSIS
    Stages the LangFlip Vagrant/VirtualBox harness and release binary onto a local
    Windows NTFS folder (default: C:\langflip-vm) so Vagrant and VirtualBox Shared
    Folders never hit UNC / \\wsl$ path restrictions.

.EXAMPLE
    powershell.exe -ExecutionPolicy Bypass -File "\\wsl$\Ubuntu\home\omri\projects\langflip\tests\vm\prepare-vm-host.ps1"
#>
[CmdletBinding()]
param(
    [string]$DestRoot = "C:\langflip-vm",
    [string]$ExePath = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$VmSrc    = $PSScriptRoot
$RepoRoot = (Resolve-Path (Join-Path $VmSrc "..\..")).Path

if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $candidates = @(
        (Join-Path $RepoRoot "dist\langflip.exe"),
        (Join-Path $RepoRoot "target\x86_64-pc-windows-msvc\release\langflip.exe"),
        (Join-Path $RepoRoot "target\x86_64-pc-windows-gnu\release\langflip.exe")
    )
    $ExePath = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if ([string]::IsNullOrWhiteSpace($ExePath) -or -not (Test-Path $ExePath)) {
    throw "Could not find langflip.exe. Build it or pass -ExePath <path>."
}

$DestVm   = Join-Path $DestRoot "tests\vm"
$DestDist = Join-Path $DestRoot "dist"
New-Item -ItemType Directory -Force -Path $DestVm, (Join-Path $DestVm "guest"), $DestDist | Out-Null

Copy-Item -Force (Join-Path $VmSrc "Vagrantfile") $DestVm
Copy-Item -Force (Join-Path $VmSrc "provision.ps1") $DestVm
Copy-Item -Force (Join-Path $VmSrc "run-vm-e2e.ps1") $DestVm
Copy-Item -Force (Join-Path $VmSrc "guest\guest-assert.ps1") (Join-Path $DestVm "guest")
Copy-Item -Force $ExePath (Join-Path $DestDist "langflip.exe")

Write-Host "Staged Vagrant/VirtualBox harness to: $DestRoot" -ForegroundColor Green
Write-Host "Staged binary: $DestDist\langflip.exe" -ForegroundColor Cyan
Write-Host ""
Write-Host "Next steps (in Windows PowerShell):" -ForegroundColor Yellow
Write-Host "  cd $DestVm"
Write-Host "  vagrant up win11"
Write-Host "  vagrant snapshot save win11 clean-baseline"
Write-Host "  .\run-vm-e2e.ps1 -VmName win11"
