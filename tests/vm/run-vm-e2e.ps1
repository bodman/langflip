<#
.SYNOPSIS
    Host-side automated E2E driver for LangFlip running inside a VirtualBox VM
    managed by Vagrant.

    Uses `VBoxManage controlvm <vm> keyboardputscancode` to inject genuine
    hardware PS/2 scan codes (LLKHF_INJECTED = 0 -> InjectedBy::Physical),
    testing the 100% UNMODIFIED release `langflip.exe`.

.EXAMPLE
    .\tests\vm\run-vm-e2e.ps1 -VmName win11
    .\tests\vm\run-vm-e2e.ps1 -VmName win10 -RestoreSnapshot
    .\tests\vm\run-vm-e2e.ps1 -VmName win11 -ExePath .\dist\langflip.exe
#>
[CmdletBinding()]
param(
    [ValidateSet("win10", "win11")]
    [string]$VmName = "win11",
    [string]$ExePath = "",
    [switch]$RestoreSnapshot,
    [string]$SnapshotName = "clean-baseline",
    [int]$SoakIterations = 0
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$VmDir    = $PSScriptRoot
$RepoRoot = (Resolve-Path (Join-Path $VmDir "..\..")).Path
$VbName   = "langflip-$VmName"

# Resolve VBoxManage.exe
$VBoxManage = (Get-Command VBoxManage -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source)
if (-not $VBoxManage) {
    $defaultVb = "C:\Program Files\Oracle\VirtualBox\VBoxManage.exe"
    if (Test-Path $defaultVb) { $VBoxManage = $defaultVb }
    else { throw "VBoxManage.exe not found in PATH or '$defaultVb'." }
}

# Resolve langflip.exe inside repo (synced to C:\langflip in guest)
if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $candidates = @(
        (Join-Path $RepoRoot "dist\langflip.exe"),
        (Join-Path $RepoRoot "target\x86_64-pc-windows-msvc\release\langflip.exe"),
        (Join-Path $RepoRoot "target\x86_64-pc-windows-gnu\release\langflip.exe")
    )
    $ExePath = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if ([string]::IsNullOrWhiteSpace($ExePath) -or -not (Test-Path $ExePath)) {
    throw "Could not locate langflip.exe. Build it or pass -ExePath <path>."
}
$ResolvedRepo = $RepoRoot.TrimEnd('\')
$ResolvedExe  = (Resolve-Path $ExePath).Path
if (-not $ResolvedExe.StartsWith($ResolvedRepo, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "ExePath '$ResolvedExe' must be inside '$ResolvedRepo' so it is synced to C:\langflip in the VM."
}
$RelExe = $ResolvedExe.Substring($ResolvedRepo.Length).TrimStart('\')
$GuestExeSource = "C:\langflip\$RelExe"

# AT Set 1 PS/2 make scan codes for US-layout physical keys
$ScanMap = @{
    'a'=0x1E; 'b'=0x30; 'c'=0x2E; 'd'=0x20; 'e'=0x12; 'f'=0x21; 'g'=0x22; 'h'=0x23
    'i'=0x17; 'j'=0x24; 'k'=0x25; 'l'=0x26; 'm'=0x32; 'n'=0x31; 'o'=0x18; 'p'=0x19
    'q'=0x10; 'r'=0x13; 's'=0x1F; 't'=0x14; 'u'=0x16; 'v'=0x2F; 'w'=0x11; 'x'=0x2D
    'y'=0x15; 'z'=0x2C; ' '=0x39; ','=0x33; '.'=0x34; '/'=0x35; ';'=0x27; "'"=0x28
    '1'=0x02; '2'=0x03; '3'=0x04; '4'=0x05; '5'=0x06; '6'=0x07; '7'=0x08; '8'=0x09
    '9'=0x0A; '0'=0x0B; '-'=0x0C; '='=0x0D
}

function Send-ScanCodes([string[]]$HexBytes) {
    & $VBoxManage controlvm $VbName keyboardputscancode @HexBytes | Out-Null
}

function Send-KeyTap([int]$MakeCode, [switch]$Shift) {
    $make  = "{0:X2}" -f $MakeCode
    $break = "{0:X2}" -f ($MakeCode -bor 0x80)
    if ($Shift) {
        Send-ScanCodes @("2A", $make, $break, "AA")
    } else {
        Send-ScanCodes @($make, $break)
    }
    Start-Sleep -Milliseconds 35
}

function Send-HardwareText([string]$Text) {
    foreach ($ch in $Text.ToCharArray()) {
        $lower = [string][char]::ToLowerInvariant($ch)
        if (-not $ScanMap.ContainsKey($lower)) {
            throw "Unsupported character '$ch' in Send-HardwareText."
        }
        $isUpper = [char]::IsUpper($ch)
        Send-KeyTap -MakeCode $ScanMap[$lower] -Shift:$isUpper
    }
}

function Send-HardwarePause {
    # Standard AT Set 1 Pause/Break sequence
    Send-ScanCodes @("E1", "1D", "45", "E1", "9D", "C5")
    Start-Sleep -Milliseconds 1300
}

function Send-HardwareBackspace { Send-KeyTap -MakeCode 0x0E }
function Send-HardwareEnter     { Send-KeyTap -MakeCode 0x1C }

function Invoke-Guest([string]$Action, [string]$ExtraArgs = "") {
    Push-Location $VmDir
    $prevEap = $ErrorActionPreference
    try {
        $cmd = "powershell.exe -ExecutionPolicy Bypass -File C:\langflip\tests\vm\guest\guest-assert.ps1 -Action $Action $ExtraArgs"
        $ErrorActionPreference = "Continue"
        $out = & vagrant winrm $VmName -c $cmd 2>&1
        $exitCode = $LASTEXITCODE
        $ErrorActionPreference = $prevEap
        if ($exitCode -ne 0) {
            throw "Guest command '$Action' failed (exit $exitCode):`n$($out -join "`n")"
        }
        $text = (($out | ForEach-Object { "$_" }) -join "`n").Trim()
        if ($text.StartsWith("B64:")) {
            return [System.Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($text.Substring(4)))
        }
        return $text
    } finally {
        $ErrorActionPreference = $prevEap
        Pop-Location
    }
}

$Results = [System.Collections.Generic.List[object]]::new()
function Record-Result([string]$Name, [bool]$Passed, [string]$Detail) {
    $status = if ($Passed) { "PASS" } else { "FAIL" }
    $color  = if ($Passed) { "Green" } else { "Red" }
    Write-Host "[$status] $Name — $Detail" -ForegroundColor $color
    $Results.Add([pscustomobject]@{ Test = $Name; Status = $status; Detail = $Detail })
}

try {
    if ($RestoreSnapshot) {
        Write-Host "Restoring snapshot '$SnapshotName' on $VmName..." -ForegroundColor Cyan
        Push-Location $VmDir
        try {
            & vagrant snapshot restore $VmName $SnapshotName
            if ($LASTEXITCODE -ne 0) { throw "Failed to restore snapshot '$SnapshotName'." }
        } finally { Pop-Location }
        Start-Sleep -Seconds 5
    }

    Write-Host "=== Running LangFlip VirtualBox E2E Suite on $VmName ===" -ForegroundColor Cyan
    Write-Host "Binary: $GuestExeSource" -ForegroundColor Gray

    # Setup: copy binary, verify PE metadata, invalid config, single-instance, start langflip
    $setupOut = Invoke-Guest "setup" "-ExeSource `"$GuestExeSource`""
    Record-Result "Setup + PE Metadata + Single-Instance" ($setupOut -match "SETUP_OK") $setupOut

    # TC-01a: Basic Hebrew->English burst conversion + round-trip in Notepad
    Invoke-Guest "open-target" "-Target notepad -Layout he-IL" | Out-Null
    Start-Sleep -Milliseconds 600
    Send-HardwareText "hello world"
    Start-Sleep -Milliseconds 250
    Send-HardwarePause
    $afterFlip = Invoke-Guest "read-target" "-Target notepad"
    Invoke-Guest "focus-target" "-Target notepad" | Out-Null
    Start-Sleep -Milliseconds 250
    Send-HardwarePause
    Start-Sleep -Milliseconds 600
    $afterRoundTrip = Invoke-Guest "read-target" "-Target notepad"
    $tc1aOk = ($afterFlip -eq "hello world") -and ($afterRoundTrip -ne "hello world") -and ($afterRoundTrip.Length -eq 11)
    Record-Result "TC-01a Flip & Round-Trip he->en (Notepad)" $tc1aOk "flip='$afterFlip' -> rt='$afterRoundTrip'"

    # TC-01b: Basic English->Hebrew burst conversion + round-trip in Notepad ("akuo" <-> "שלום")
    Invoke-Guest "open-target" "-Target notepad -Layout en-US" | Out-Null
    Start-Sleep -Milliseconds 600
    Send-HardwareText "akuo"
    Start-Sleep -Milliseconds 250
    Send-HardwarePause
    $heFlip = Invoke-Guest "read-target" "-Target notepad"
    Invoke-Guest "focus-target" "-Target notepad" | Out-Null
    Start-Sleep -Milliseconds 250
    Send-HardwarePause
    $enRt = Invoke-Guest "read-target" "-Target notepad"
    $expectedHe = [string]([char]0x05E9) + [char]0x05DC + [char]0x05D5 + [char]0x05DD
    $tc1bOk = ($heFlip -eq $expectedHe) -and ($enRt -eq "akuo")
    Record-Result "TC-01b Flip & Round-Trip en->he (Notepad)" $tc1bOk "flip='$heFlip' -> rt='$enRt'"

    # TC-02: Inline Backspace editing mid-burst
    Invoke-Guest "open-target" "-Target notepad -Layout he-IL" | Out-Null
    Start-Sleep -Milliseconds 500
    Send-HardwareText "hellx"
    Send-HardwareBackspace
    Send-HardwareText "o"
    Start-Sleep -Milliseconds 200
    Send-HardwarePause
    $tc2Text = Invoke-Guest "read-target" "-Target notepad"
    Record-Result "TC-02 Inline Backspace Editing" ($tc2Text -eq "hello") "result='$tc2Text'"

    # TC-03: Enter reset boundary (only line 2 flips; line 1 stays untouched)
    Invoke-Guest "open-target" "-Target notepad -Layout he-IL" | Out-Null
    Start-Sleep -Milliseconds 500
    Send-HardwareText "ab"
    Send-HardwareEnter
    Send-HardwareText "cd"
    Start-Sleep -Milliseconds 200
    Send-HardwarePause
    $tc3Text = Invoke-Guest "read-target" "-Target notepad"
    $lines = $tc3Text -split "`r`n|`r|`n"
    $l0 = if ($lines.Count -ge 1) { $lines[0] } else { "" }
    $l1 = if ($lines.Count -ge 2) { $lines[1] } else { "" }
    $tc3Ok = ($lines.Count -ge 2) -and ($l0 -ne "ab") -and ($l1 -eq "cd")
    Record-Result "TC-03 Enter Reset Boundary" $tc3Ok "line1='$l0' line2='$l1'"

    # TC-04: Empty-buffer fallback + clipboard preservation
    Invoke-Guest "set-clipboard" "-Text `"KEEP_CLIPBOARD_123`"" | Out-Null
    Invoke-Guest "open-target" "-Target notepad -Layout he-IL" | Out-Null
    Start-Sleep -Milliseconds 500
    Send-HardwareText "test"
    # Restart langflip so its in-memory buffer is empty while text remains in Notepad
    Invoke-Guest "restart-langflip" | Out-Null
    Invoke-Guest "focus-target" "-Target notepad" | Out-Null
    Start-Sleep -Milliseconds 400
    Send-HardwarePause
    $tc4Text = Invoke-Guest "read-target" "-Target notepad"
    $tc4Clip = Invoke-Guest "get-clipboard"
    $tc4Ok = ($tc4Text -eq "test") -and ($tc4Clip -eq "KEEP_CLIPBOARD_123")
    Record-Result "TC-04 Empty-Buffer Fallback + Clipboard Restore" $tc4Ok "text='$tc4Text' clip='$tc4Clip'"

    # TC-05: 3rd-layout safety (Russian ru-RU must never be erased when pair is en/he)
    Invoke-Guest "open-target" "-Target notepad -Layout ru-RU" | Out-Null
    Start-Sleep -Milliseconds 500
    Send-HardwareText "ghbdtn"
    Start-Sleep -Milliseconds 200
    $ruBefore = Invoke-Guest "read-target" "-Target notepad"
    Send-HardwarePause
    $ruAfter = Invoke-Guest "read-target" "-Target notepad"
    Record-Result "TC-05 3rd-Layout Safety (ru-RU)" ($ruBefore -eq $ruAfter -and $ruBefore.Length -gt 0) "before='$ruBefore' after='$ruAfter'"

    # TC-06: Auto-start registry key + Explorer.exe restart recovery
    $lifecycleOut = Invoke-Guest "verify-lifecycle"
    Record-Result "TC-06 Auto-Start Registry & Explorer Recovery" ($lifecycleOut -match "LIFECYCLE_OK") $lifecycleOut

    # Optional TC-07: Heavy-repetition soak test (handles, memory, GDI/USER, stuck modifiers)
    if ($SoakIterations -gt 0) {
        Write-Host "Running soak test ($SoakIterations alternating bidirectional flips)..." -ForegroundColor Cyan
        $beforeHealth = (Invoke-Guest "sample-health") | ConvertFrom-Json
        Invoke-Guest "open-target" "-Target notepad -Layout he-IL" | Out-Null
        Start-Sleep -Milliseconds 500
        $expectedHe = [string]([char]0x05E9) + [char]0x05DC + [char]0x05D5 + [char]0x05DD
        for ($iter = 1; $iter -le $SoakIterations; $iter++) {
            $startHe = (($iter % 2) -eq 1)
            $word = if ($startHe) { "test" } else { "akuo" }
            if ($iter -gt 1) { Send-HardwareEnter }
            Send-HardwareText $word
            Start-Sleep -Milliseconds 120
            Send-HardwarePause
        }
        $afterHealth = (Invoke-Guest "sample-health") | ConvertFrom-Json
        $soakText = Invoke-Guest "read-target" "-Target notepad"
        $soakLines = @($soakText -split "`r`n|`r|`n" | Where-Object { $_.Length -gt 0 })
        $mismatches = 0
        for ($i = 0; $i -lt $SoakIterations; $i++) {
            $exp = if ((($i + 1) % 2) -eq 1) { "test" } else { $expectedHe }
            $got = if ($i -lt $soakLines.Count) { $soakLines[$i] } else { "<missing>" }
            if ($got -ne $exp) { $mismatches++ }
        }
        $handleDelta = $afterHealth.handles - $beforeHealth.handles
        $gdiDelta    = $afterHealth.gdi - $beforeHealth.gdi
        $userDelta   = $afterHealth.user - $beforeHealth.user
        $memDeltaKB  = $afterHealth.workingSetKB - $beforeHealth.workingSetKB
        $noStuckMods = [string]::IsNullOrEmpty($afterHealth.stuckMods)
        $soakOk = ($mismatches -eq 0) -and $noStuckMods -and ($handleDelta -lt 50) -and ($gdiDelta -lt 20) -and ($userDelta -lt 20)
        $detail = "ok=$($SoakIterations - $mismatches)/$SoakIterations dHandles=$handleDelta dGDI=$gdiDelta dUSER=$userDelta dMemKB=$memDeltaKB stuck='$($afterHealth.stuckMods)'"
        Record-Result "TC-07 Soak ($SoakIterations alternating flips)" $soakOk $detail
    }
} finally {
    Write-Host ""
    Write-Host "=== E2E Summary ($VmName) ===" -ForegroundColor Cyan
    $Results | Format-Table -AutoSize
    $failed = @($Results | Where-Object { $_.Status -eq "FAIL" }).Count
    if ($failed -gt 0) {
        try {
            Write-Host "`n=== LangFlip --metrics Diagnostics ===" -ForegroundColor Yellow
            Write-Host (Invoke-Guest "read-logs")
        } catch {}
    }
}
if (@($Results | Where-Object { $_.Status -eq "FAIL" }).Count -gt 0) {
    throw "$(@($Results | Where-Object { $_.Status -eq 'FAIL' }).Count) E2E test(s) failed on $VmName."
}
