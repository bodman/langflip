<#
.SYNOPSIS
    Self-contained guest provisioner for LangFlip Windows 10 / 11 test VMs.
    Installs all target browsers, editors, terminals, and keyboard layouts
    (en-US, he-IL, ru-RU) so the VM is 100% reproducible and ready for testing.
#>
$ErrorActionPreference = "Stop"

Write-Host "=== Provisioning LangFlip Test VM ===" -ForegroundColor Cyan

# 1. Install Chocolatey if not already present
if (-not (Get-Command choco -ErrorAction SilentlyContinue)) {
    Write-Host "Installing Chocolatey..."
    Set-ExecutionPolicy Bypass -Scope Process -Force
    [System.Net.ServicePointManager]::SecurityProtocol = [System.Net.ServicePointManager]::SecurityProtocol -bor 3072
    Invoke-Expression ((New-Object System.Net.WebClient).DownloadString('https://community.chocolatey.org/install.ps1'))
    $env:Path = "$env:ALLUSERSPROFILE\chocolatey\bin;$env:Path"
}

# 2. Install self-contained suite of target apps (browsers, editors, terminals)
$packages = @(
    "googlechrome",
    "firefox",
    "vscode",
    "powershell-core",
    "microsoft-windows-terminal",
    "notepadplusplus"
)

foreach ($pkg in $packages) {
    Write-Host "Installing $pkg..." -ForegroundColor Gray
    choco install $pkg -y --no-progress --ignore-checksums 2>&1 | Out-Null
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "Chocolatey install for $pkg returned exit code $LASTEXITCODE (continuing)."
    }
}

# 3. Install & configure keyboard layouts: en-US, he-IL, ru-RU
#    (Covers primary 2-layout English<->Hebrew AND 3rd-layout Russian safety tests)
Write-Host "Configuring keyboard layouts: en-US, he-IL, ru-RU..."
$langList = New-WinUserLanguageList en-US
$langList.Add("he-IL")
$langList.Add("ru-RU")
Set-WinUserLanguageList $langList -Force

# 4. Disable sleep, monitor timeout, and lock screen; enable AutoAdminLogon for unattended E2E
powercfg /change standby-timeout-ac 0
powercfg /change monitor-timeout-ac 0
Set-ItemProperty -Path "HKCU:\Control Panel\Desktop" -Name "ScreenSaveActive" -Value "0" -ErrorAction SilentlyContinue
$winlogon = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon"
Set-ItemProperty -Path $winlogon -Name "AutoAdminLogon" -Value "1"
Set-ItemProperty -Path $winlogon -Name "DefaultUserName" -Value "vagrant"
Set-ItemProperty -Path $winlogon -Name "DefaultPassword" -Value "vagrant"

# 5. Prepare local test working directory
New-Item -ItemType Directory -Force -Path "C:\LangFlipTest" | Out-Null

Write-Host "=== Provisioning Complete ===" -ForegroundColor Green
Write-Host "Recommended next step on host: vagrant snapshot save <vm> clean-baseline" -ForegroundColor Yellow
