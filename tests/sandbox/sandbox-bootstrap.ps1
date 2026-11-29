<#
.SYNOPSIS
    Runs automatically inside Windows 11 Sandbox on logon.
    Configures en-US + he-IL layouts, runs automated clean-room checks,
    writes C:\LangFlipOutput\sandbox-report.txt, and opens Notepad + Edge
    for quick interactive verification.
#>
[CmdletBinding()]
param(
    [switch]$DownloadLatest
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Continue"

$WorkDir   = "C:\LangFlipTest"
$InputDir  = "C:\LangFlipInput"
$OutputDir = "C:\LangFlipOutput"
$Report    = Join-Path $OutputDir "sandbox-report.txt"

New-Item -ItemType Directory -Force -Path $WorkDir, $OutputDir | Out-Null

$lines = [System.Collections.Generic.List[string]]::new()
function Log([string]$Msg) {
    $ts = (Get-Date).ToString("HH:mm:ss")
    $entry = "[$ts] $Msg"
    Write-Host $entry
    $lines.Add($entry)
}

Log "=== LangFlip Windows Sandbox Clean-Room Test ==="
Log "OS: $([System.Environment]::OSVersion.VersionString)"

# 1. Configure en-US + he-IL keyboard layouts
Log "Configuring keyboard layouts (en-US, he-IL)..."
try {
    $langs = New-WinUserLanguageList en-US
    $langs.Add("he-IL")
    Set-WinUserLanguageList $langs -Force
    Log "PASS: Keyboard layouts configured (en-US, he-IL)."
} catch {
    Log "WARN: Failed to set keyboard layouts: $_"
}

# 2. Obtain langflip.exe (staged local build or fresh GitHub Release download)
$Exe = Join-Path $WorkDir "langflip.exe"
if ($DownloadLatest) {
    $url = "https://github.com/bodman/langflip/releases/latest/download/langflip.exe"
    Log "Downloading latest release from $url ..."
    Invoke-WebRequest -Uri $url -OutFile $Exe
    # Mark file with Internet Zone.Identifier to simulate browser download
    Set-Content -Path "${Exe}:Zone.Identifier" -Value "[ZoneTransfer]`r`nZoneId=3"
    Log "PASS: Downloaded langflip.exe with Mark-of-the-Web."
} else {
    Copy-Item -Force (Join-Path $InputDir "langflip.exe") $Exe
    Log "PASS: Copied staged langflip.exe into $WorkDir."
}

# 3. Verify PE VERSIONINFO metadata
$vi = (Get-Item $Exe).VersionInfo
Log "PE Metadata -> ProductName='$($vi.ProductName)' FileDescription='$($vi.FileDescription)' FileVersion='$($vi.FileVersion)' Copyright='$($vi.LegalCopyright)'"
if ($vi.ProductName -eq "LangFlip" -and $vi.OriginalFilename -eq "langflip.exe") {
    Log "PASS: PE VERSIONINFO metadata present."
} else {
    Log "FAIL: PE VERSIONINFO metadata missing or incomplete."
}

# 4. Verify SHA-256 and Authenticode signature
$hash = (Get-FileHash -Algorithm SHA256 $Exe).Hash.ToLower()
Log "SHA-256: $hash"
$shaFile = Join-Path $InputDir "SHA256SUMS.txt"
if (Test-Path $shaFile) {
    $expected = ((Get-Content $shaFile -Raw).Trim() -split '\s+')[0].ToLower()
    if ($hash -eq $expected) {
        Log "PASS: SHA-256 matches SHA256SUMS.txt."
    } else {
        Log "FAIL: SHA-256 mismatch (expected $expected)."
    }
}

$sig = Get-AuthenticodeSignature $Exe
Log "Authenticode Signature -> Status='$($sig.Status)' Signer='$($sig.SignerCertificate.Subject)'"

# 5. Config validation (invalid TOML must fail fast with non-zero exit)
$badCfgDir = Join-Path $WorkDir "bad-cfg"
New-Item -ItemType Directory -Force -Path $badCfgDir | Out-Null
Copy-Item -Force $Exe (Join-Path $badCfgDir "langflip.exe")
Set-Content -Path (Join-Path $badCfgDir "langflip.toml") -Value "not valid toml = [!!"
$badProc = Start-Process -FilePath (Join-Path $badCfgDir "langflip.exe") -Wait -PassThru -WindowStyle Hidden
if ($badProc.ExitCode -ne 0) {
    Log "PASS: Invalid langflip.toml failed fast (exit code $($badProc.ExitCode))."
} else {
    Log "FAIL: Invalid langflip.toml exited with 0."
}
Remove-Item -Recurse -Force $badCfgDir

# 6. Launch LangFlip (first instance) + verify single-instance guard
Log "Starting LangFlip..."
$p1 = Start-Process -FilePath $Exe -PassThru
Start-Sleep -Seconds 2
if (-not $p1.HasExited) {
    Log "PASS: LangFlip running cleanly (PID $($p1.Id))."
} else {
    Log "FAIL: LangFlip exited prematurely (code $($p1.ExitCode))."
}

$p2 = Start-Process -FilePath $Exe -Wait -PassThru
if ($p2.ExitCode -eq 0 -and -not $p1.HasExited) {
    Log "PASS: Single-instance guard worked (2nd launch exited 0, 1st still running)."
} else {
    Log "FAIL: Single-instance guard unexpected state (p2=$($p2.ExitCode))."
}

# 7. Check Registry Run entry (auto_start)
$runVal = (Get-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "LangFlip" -ErrorAction SilentlyContinue).LangFlip
Log "HKCU Run entry: '$runVal'"

# Save automated report
$lines | Set-Content -Path $Report -Encoding UTF8
Log "Report saved to $Report"

# Open Notepad & Edge for quick interactive verification
Write-Host ""
Write-Host "=== Interactive Sandbox Checklist ===" -ForegroundColor Yellow
Write-Host "1. Switch to Hebrew (Alt+Shift), type 'hello world' in Notepad, press Pause -> flips cleanly without dropping Backspace #1."
Write-Host "2. In Edge address bar, trigger an inline autocomplete suggestion, press Pause -> flips cleanly."
Write-Host "3. Right-click blue tray icon -> Settings... -> change hotkey/languages -> Save -> verify live reload."
Write-Host "4. Right-click tray icon -> Exit -> verify clean shutdown."
Write-Host ""

Start-Process "notepad.exe"
Start-Process "msedge.exe" "about:blank"
