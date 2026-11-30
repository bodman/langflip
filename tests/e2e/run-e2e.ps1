<#
.SYNOPSIS
    Automated Windows E2E test suite for LangFlip (Env 1: GitHub Actions windows-latest
    or local Windows 10/11).

    Requires a binary built with `--features e2e-accept-injected` so external SendInput
    calls from this harness are treated as physical keystrokes while LangFlip's own
    LANGFLIP_INJECTED_MARKER events remain ignored.

.EXAMPLE
    pwsh -File tests/e2e/run-e2e.ps1 -ExePath target/x86_64-pc-windows-msvc/debug/langflip.exe
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string]$ExePath,
    [int]$SoakIterations = 30
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$ExePath = (Resolve-Path $ExePath).Path
$OutDir  = Join-Path $PSScriptRoot "output"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$winFormsRefs = @(
    [System.Windows.Forms.TextBox].Assembly.Location,
    [System.Windows.Forms.Message].Assembly.Location,
    [System.ComponentModel.Component].Assembly.Location
) | Select-Object -Unique

Add-Type -ReferencedAssemblies $winFormsRefs -TypeDefinition @"
using System;
using System.Diagnostics;
using System.Windows.Forms;

public class ReconcilingTextBox : TextBox {
    private const int WM_INPUTLANGCHANGE = 0x0051;
    private const int WM_KEYDOWN = 0x0100;
    private const int VK_BACK = 0x08;
    private readonly Stopwatch _sinceLangChange = new Stopwatch();

    public int DropBackspaceWindowMs { get; set; }
    public int DroppedBackspaces { get; set; }

    protected override void WndProc(ref Message m) {
        if (m.Msg == WM_INPUTLANGCHANGE) {
            _sinceLangChange.Restart();
        } else if (m.Msg == WM_KEYDOWN && m.WParam.ToInt32() == VK_BACK && DropBackspaceWindowMs > 0) {
            if (_sinceLangChange.IsRunning && _sinceLangChange.ElapsedMilliseconds < DropBackspaceWindowMs) {
                DroppedBackspaces++;
                return;
            }
        }
        base.WndProc(ref m);
    }
}
"@

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

public static class E2EWin32 {
    [StructLayout(LayoutKind.Sequential)]
    public struct INPUT {
        public uint type;
        public INPUTUNION U;
    }

    [StructLayout(LayoutKind.Explicit)]
    public struct INPUTUNION {
        [FieldOffset(0)] public KEYBDINPUT ki;
        [FieldOffset(0)] public MOUSEINPUT mi;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct MOUSEINPUT {
        public int dx, dy;
        public uint mouseData, dwFlags, time;
        public IntPtr dwExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct KEYBDINPUT {
        public ushort wVk;
        public ushort wScan;
        public uint dwFlags;
        public uint time;
        public IntPtr dwExtraInfo;
    }

    public const uint INPUT_KEYBOARD = 1;
    public const uint KEYEVENTF_EXTENDEDKEY = 0x0001;
    public const uint KEYEVENTF_KEYUP       = 0x0002;
    public const uint KEYEVENTF_SCANCODE    = 0x0008;
    public const uint WM_INPUTLANGCHANGEREQUEST = 0x0050;
    public const uint KLF_ACTIVATE = 0x00000001;

    [DllImport("user32.dll", SetLastError = true)]
    public static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr LoadKeyboardLayoutW(string pwszKLID, uint Flags);

    [DllImport("user32.dll")]
    public static extern bool PostMessageW(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern IntPtr GetKeyboardLayout(uint idThread);

    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("kernel32.dll")]
    public static extern void Sleep(uint dwMilliseconds);

    [DllImport("user32.dll")]
    public static extern int GetKeyboardLayoutList(int nBuff, [Out] IntPtr[] lpList);

    [DllImport("user32.dll")]
    public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);

    [DllImport("user32.dll")]
    public static extern short GetAsyncKeyState(int vKey);

    public static void TapScan(ushort scan, bool extended, bool shift) {
        if (shift) SendScan(0x2A, false, false);
        SendScan(scan, extended, false);
        Sleep(8);
        SendScan(scan, extended, true);
        if (shift) SendScan(0x2A, false, true);
        Sleep(15);
    }

    public static void SendScan(ushort scan, bool extended, bool keyUp) {
        uint flags = KEYEVENTF_SCANCODE;
        if (extended) flags |= KEYEVENTF_EXTENDEDKEY;
        if (keyUp)    flags |= KEYEVENTF_KEYUP;
        var inp = new INPUT[] {
            new INPUT {
                type = INPUT_KEYBOARD,
                U = new INPUTUNION {
                    ki = new KEYBDINPUT {
                        wVk = 0,
                        wScan = scan,
                        dwFlags = flags,
                        time = 0,
                        dwExtraInfo = IntPtr.Zero
                    }
                }
            }
        };
        SendInput(1, inp, Marshal.SizeOf(typeof(INPUT)));
    }

    public static void TapVk(ushort vk) {
        var down = new INPUT {
            type = INPUT_KEYBOARD,
            U = new INPUTUNION {
                ki = new KEYBDINPUT { wVk = vk, wScan = 0, dwFlags = 0, time = 0, dwExtraInfo = IntPtr.Zero }
            }
        };
        var up = new INPUT {
            type = INPUT_KEYBOARD,
            U = new INPUTUNION {
                ki = new KEYBDINPUT { wVk = vk, wScan = 0, dwFlags = KEYEVENTF_KEYUP, time = 0, dwExtraInfo = IntPtr.Zero }
            }
        };
        SendInput(1, new INPUT[] { down }, Marshal.SizeOf(typeof(INPUT)));
        Sleep(15);
        SendInput(1, new INPUT[] { up }, Marshal.SizeOf(typeof(INPUT)));
        Sleep(25);
    }

    public static ushort ActiveLangId(IntPtr hWnd) {
        uint pid;
        uint tid = GetWindowThreadProcessId(hWnd, out pid);
        IntPtr hkl = GetKeyboardLayout(tid);
        return (ushort)(hkl.ToInt64() & 0xFFFF);
    }
}
"@

# US-QWERTY AT Set 1 scan codes
$ScanMap = @{
    'a' = 0x1E; 'b' = 0x30; 'c' = 0x2E; 'd' = 0x20; 'e' = 0x12
    'f' = 0x21; 'g' = 0x22; 'h' = 0x23; 'i' = 0x17; 'j' = 0x24
    'k' = 0x25; 'l' = 0x26; 'm' = 0x32; 'n' = 0x31; 'o' = 0x18
    'p' = 0x19; 'q' = 0x10; 'r' = 0x13; 's' = 0x1F; 't' = 0x14
    'u' = 0x16; 'v' = 0x2F; 'w' = 0x11; 'x' = 0x2D; 'y' = 0x15
    'z' = 0x2C
    ' ' = 0x39; ',' = 0x33; '.' = 0x34; '/' = 0x35; ';' = 0x27; "'" = 0x28
}

$passed = 0
$failed = 0
$results = [System.Collections.Generic.List[string]]::new()

function Assert-Test([string]$Id, [string]$Name, [bool]$Condition, [string]$Detail = "") {
    if ($Condition) {
        $script:passed++
        $line = "PASS [$Id] $Name"
        Write-Host $line -ForegroundColor Green
        $results.Add($line)
    } else {
        $script:failed++
        $line = "FAIL [$Id] $Name -- $Detail"
        Write-Host $line -ForegroundColor Red
        $results.Add($line)
    }
}

function Pump-Events([int]$Ms = 150) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $Ms) {
        [System.Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 10
    }
}

function Type-PhysicalString([string]$Text) {
    foreach ($ch in $Text.ToCharArray()) {
        $lower = [string][char]::ToLowerInvariant($ch)
        $shift = [char]::IsUpper($ch)
        if (-not $ScanMap.ContainsKey($lower)) {
            throw "Unsupported character '$ch' in Type-PhysicalString"
        }
        [E2EWin32]::TapScan([uint16]$ScanMap[$lower], $false, $shift)
        [System.Windows.Forms.Application]::DoEvents()
    }
    Pump-Events 120
}

function Press-Pause {
    [E2EWin32]::TapVk(0x13) # VK_PAUSE
    Pump-Events 450
}

function Set-BoxLayout([System.Windows.Forms.TextBox]$Box, [string]$Klid, [uint16]$ExpectedLangId) {
    $hkl = [E2EWin32]::LoadKeyboardLayoutW($Klid, [E2EWin32]::KLF_ACTIVATE)
    [E2EWin32]::PostMessageW($Box.Handle, [E2EWin32]::WM_INPUTLANGCHANGEREQUEST, [IntPtr]::Zero, $hkl) | Out-Null
    for ($i = 0; $i -lt 30; $i++) {
        Pump-Events 25
        if ([E2EWin32]::ActiveLangId($Box.Handle) -eq $ExpectedLangId) { return $true }
    }
    return ([E2EWin32]::ActiveLangId($Box.Handle) -eq $ExpectedLangId)
}

Write-Host "=== LangFlip Automated Windows E2E Suite ===" -ForegroundColor Cyan
Write-Host "Binary: $ExePath"
Write-Host "OS: $([System.Environment]::OSVersion.VersionString)"

# Configure en-US, he-IL, and ru-RU layouts in the session
try {
    $langs = New-WinUserLanguageList en-US
    $langs.Add("he-IL")
    $langs.Add("ru-RU")
    Set-WinUserLanguageList $langs -Force
} catch {
    Write-Warning "Set-WinUserLanguageList warning (falling back to LoadKeyboardLayoutW): $_"
}
$hklEn = [E2EWin32]::LoadKeyboardLayoutW("00000409", [E2EWin32]::KLF_ACTIVATE)
$hklHe = [E2EWin32]::LoadKeyboardLayoutW("0000040D", 0)
$hklRu = [E2EWin32]::LoadKeyboardLayoutW("00000419", 0)
$listBuf = New-Object IntPtr[] 16
$hklCount = [E2EWin32]::GetKeyboardLayoutList(16, $listBuf)
$loadedHex = ($listBuf[0..($hklCount-1)] | ForEach-Object { "0x{0:X8}" -f ($_.ToInt64() -band 0xFFFFFFFF) }) -join ", "
Write-Host "Loaded HKLs ($hklCount): $loadedHex" -ForegroundColor Gray

# ------------------------------------------------------------------
# TC-01: PE VERSIONINFO metadata
# ------------------------------------------------------------------
$vi = (Get-Item $ExePath).VersionInfo
Assert-Test "TC-01" "PE VERSIONINFO metadata present" `
    ($vi.ProductName -eq "LangFlip" -and $vi.OriginalFilename -eq "langflip.exe") `
    "ProductName='$($vi.ProductName)' OriginalFilename='$($vi.OriginalFilename)'"

# ------------------------------------------------------------------
# TC-02: Invalid langflip.toml fails fast
# ------------------------------------------------------------------
$badDir = Join-Path $OutDir "bad-cfg"
New-Item -ItemType Directory -Force -Path $badDir | Out-Null
Copy-Item -Force $ExePath (Join-Path $badDir "langflip.exe")
Set-Content -Path (Join-Path $badDir "langflip.toml") -Value "not valid = [!!"
$badProc = Start-Process -FilePath (Join-Path $badDir "langflip.exe") -Wait -PassThru -WindowStyle Hidden
Assert-Test "TC-02" "Invalid langflip.toml fails fast (non-zero exit)" `
    ($badProc.ExitCode -ne 0) "ExitCode=$($badProc.ExitCode)"
Remove-Item -Recurse -Force $badDir

# ------------------------------------------------------------------
# TC-03 & TC-04: Start LangFlip in isolated run dir + single-instance guard
# ------------------------------------------------------------------
$runDir = Join-Path $OutDir "run-default"
New-Item -ItemType Directory -Force -Path $runDir | Out-Null
$runExe = Join-Path $runDir "langflip.exe"
Copy-Item -Force $ExePath $runExe
# Portable config: auto_start = false so CI doesn't touch HKCU Run
Set-Content -Path (Join-Path $runDir "langflip.toml") -Value @"
[layouts]
primary = "00000409"
secondary = "0000040D"

[hotkey]
key = "Pause"
ctrl = false
alt = false
shift = false
meta = false

[behavior]
max_buffer_len = 128
replay_delay_ms = 1
toggle_on_empty_buffer = true
auto_start = false
"@

$stdoutLog = Join-Path $OutDir "langflip-metrics.stdout.txt"
$stderrLog = Join-Path $OutDir "langflip-metrics.stderr.txt"
Get-Process -Name "langflip" -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300

$lfProc = Start-Process -FilePath $runExe -ArgumentList "--metrics" -PassThru `
    -RedirectStandardOutput $stdoutLog -RedirectStandardError $stderrLog
Start-Sleep -Seconds 2
Assert-Test "TC-03" "LangFlip starts cleanly with portable langflip.toml" `
    (-not $lfProc.HasExited) "Exited prematurely with $($lfProc.ExitCode)"

$secondProc = Start-Process -FilePath $runExe -Wait -PassThru
Assert-Test "TC-04" "Single-instance guard (2nd launch exits 0, 1st stays alive)" `
    ($secondProc.ExitCode -eq 0 -and -not $lfProc.HasExited) `
    "2nd=$($secondProc.ExitCode) 1stExited=$($lfProc.HasExited)"

# ------------------------------------------------------------------
# Create interactive WinForms Win32 Edit test window
# ------------------------------------------------------------------
$form = New-Object System.Windows.Forms.Form
$form.Text = "LangFlip E2E Target"
$form.Size = New-Object System.Drawing.Size(520, 260)
$form.StartPosition = "CenterScreen"
$form.TopMost = $true

$box = New-Object ReconcilingTextBox
$box.Multiline = $true
$box.Dock = "Fill"
$box.Font = New-Object System.Drawing.Font("Segoe UI", 12)
$form.Controls.Add($box)
$form.Show()
$form.Activate()
[E2EWin32]::SetForegroundWindow($form.Handle) | Out-Null
$box.Focus() | Out-Null
Pump-Events 300

function Reset-Box([string]$Klid, [uint16]$LangId) {
    $box.Clear()
    $form.Activate()
    [E2EWin32]::SetForegroundWindow($form.Handle) | Out-Null
    $box.Focus() | Out-Null
    $null = Set-BoxLayout $box $Klid $LangId
    # Send Escape to ensure LangFlip buffer is empty before each test case
    [E2EWin32]::TapScan(0x01, $false, $false)
    Pump-Events 120
}

try {
    # ------------------------------------------------------------------
    # TC-05: Basic he-IL -> en-US burst conversion + round-trip
    # ------------------------------------------------------------------
    Reset-Box "0000040D" 0x040D
    Type-PhysicalString "hello world"
    $before = $box.Text
    Press-Pause
    $afterEn = $box.Text
    $langAfterEn = [E2EWin32]::ActiveLangId($box.Handle)
    Press-Pause
    $afterRoundTrip = $box.Text
    $langAfterHe = [E2EWin32]::ActiveLangId($box.Handle)
    Assert-Test "TC-05" "Basic he-IL -> en-US burst conversion + round-trip" `
        ($afterEn -eq "hello world" -and $langAfterEn -eq 0x0409 -and $afterRoundTrip -eq $before -and $langAfterHe -eq 0x040D) `
        "before='$before' afterEn='$afterEn'(0x$($langAfterEn.ToString('X4'))) rt='$afterRoundTrip'(0x$($langAfterHe.ToString('X4')))"

    # ------------------------------------------------------------------
    # TC-05b: Basic en-US -> he-IL burst conversion + round-trip ("akuo" <-> "שלום")
    # ------------------------------------------------------------------
    Reset-Box "00000409" 0x0409
    Type-PhysicalString "akuo"
    $expectedHe = [string]([char]0x05E9) + [char]0x05DC + [char]0x05D5 + [char]0x05DD
    Press-Pause
    $afterHe = $box.Text
    $langAfterHe2 = [E2EWin32]::ActiveLangId($box.Handle)
    Press-Pause
    $afterEnRt = $box.Text
    $langAfterEn2 = [E2EWin32]::ActiveLangId($box.Handle)
    Assert-Test "TC-05b" "Basic en-US -> he-IL burst conversion + round-trip" `
        ($afterHe -eq $expectedHe -and $langAfterHe2 -eq 0x040D -and $afterEnRt -eq "akuo" -and $langAfterEn2 -eq 0x0409) `
        "afterHe='$afterHe'(0x$($langAfterHe2.ToString('X4'))) rt='$afterEnRt'(0x$($langAfterEn2.ToString('X4')))"

    # ------------------------------------------------------------------
    # TC-05c: Single-character burst + 10ms WM_INPUTLANGCHANGE reconciliation guard
    # Simulates Lexical/React contenteditable swallowing Backspace within 10ms
    # of a layout change (fails if POST_SWITCH_SETTLE_MS is removed, passes with 15ms).
    # ------------------------------------------------------------------
    Reset-Box "00000409" 0x0409
    $box.DroppedBackspaces = 0
    $box.DropBackspaceWindowMs = 10
    try {
        Type-PhysicalString "a"
        $expectedSingleHe = [string]([char]0x05E9)
        Press-Pause
        $singleHe = $box.Text
        Press-Pause
        $singleEn = $box.Text
        Assert-Test "TC-05c" "Single-char burst survives 10ms WM_INPUTLANGCHANGE reconciliation window" `
            ($singleHe -eq $expectedSingleHe -and $singleEn -eq "a" -and $box.DroppedBackspaces -eq 0) `
            "singleHe='$singleHe' singleEn='$singleEn' droppedBs=$($box.DroppedBackspaces)"
    } finally {
        $box.DropBackspaceWindowMs = 0
    }

    # ------------------------------------------------------------------
    # TC-06: Punctuation & Shift keys (en -> he -> en)
    # ------------------------------------------------------------------
    Reset-Box "0000040D" 0x040D
    Type-PhysicalString "Hello, world."
    Press-Pause
    $afterPunct = $box.Text
    Assert-Test "TC-06" "Shift uppercase & punctuation keys convert accurately" `
        ($afterPunct -eq "Hello, world.") `
        "got='$afterPunct'"

    # ------------------------------------------------------------------
    # TC-07: Inline Backspace editing mid-burst
    # ------------------------------------------------------------------
    Reset-Box "0000040D" 0x040D
    Type-PhysicalString "hellxxx"
    for ($b = 0; $b -lt 3; $b++) { [E2EWin32]::TapScan(0x0E, $false, $false) }
    Pump-Events 100
    Type-PhysicalString "o"
    Press-Pause
    Assert-Test "TC-07" "Inline Backspace mid-burst preserves exact length" `
        ($box.Text -eq "hello") `
        "got='$($box.Text)'"

    # ------------------------------------------------------------------
    # TC-08: Reset boundary on Enter (line 1 untouched, line 2 flips)
    # ------------------------------------------------------------------
    Reset-Box "0000040D" 0x040D
    Type-PhysicalString "first"
    $line1He = $box.Text
    [E2EWin32]::TapScan(0x1C, $false, $false) # Enter
    Pump-Events 120
    Type-PhysicalString "second"
    Press-Pause
    $linesOut = $box.Text -split "`r?`n"
    Assert-Test "TC-08" "Enter resets buffer (line 1 untouched, line 2 flips)" `
        ($linesOut.Count -ge 2 -and $linesOut[0] -eq $line1He -and $linesOut[1] -eq "second") `
        "got='$($box.Text.Replace("`r`n","\n"))' expectedLine1='$line1He'"

    # ------------------------------------------------------------------
    # TC-09: Empty-buffer fallback + Unicode clipboard preservation
    # ------------------------------------------------------------------
    $sentinel = "KEEP-CLIPBOARD-שלום-12345"
    [System.Windows.Forms.Clipboard]::SetText($sentinel)
    Reset-Box "0000040D" 0x040D
    Type-PhysicalString "fallback"
    # Clear LangFlip buffer via Escape (does not alter TextBox text or caret)
    [E2EWin32]::TapScan(0x01, $false, $false)
    Pump-Events 150
    Press-Pause
    Pump-Events 250
    $clipAfter = [System.Windows.Forms.Clipboard]::GetText()
    Assert-Test "TC-09" "Empty-buffer fallback converts line & restores Unicode clipboard" `
        ($box.Text -eq "fallback" -and $clipAfter -eq $sentinel) `
        "text='$($box.Text)' clip='$clipAfter'"

    # ------------------------------------------------------------------
    # TC-10: 3rd-layout safety (ru-RU never destructively erased)
    # ------------------------------------------------------------------
    Reset-Box "00000419" 0x0419
    Type-PhysicalString "privet"
    $ruBefore = $box.Text
    Press-Pause
    $ruAfter = $box.Text
    Assert-Test "TC-10" "3rd-layout safety (ru-RU never destructively erased)" `
        ($ruAfter -eq $ruBefore -and $ruBefore.Length -eq 6) `
        "before='$ruBefore' after='$ruAfter'"

    # ------------------------------------------------------------------
    # TC-13: Heavy-repetition soak test (alternating he<->en flips + leak/modifier check)
    # ------------------------------------------------------------------
    if ($SoakIterations -gt 0) {
        $lfProc.Refresh()
        $beforeHandles = $lfProc.HandleCount
        $beforeGdi     = [int][E2EWin32]::GetGuiResources($lfProc.Handle, 0)
        $beforeUser    = [int][E2EWin32]::GetGuiResources($lfProc.Handle, 1)
        $beforeMemKB   = [int]($lfProc.WorkingSet64 / 1KB)

        Reset-Box "0000040D" 0x040D
        $expectedHeSoak = [string]([char]0x05E9) + [char]0x05DC + [char]0x05D5 + [char]0x05DD
        for ($iter = 1; $iter -le $SoakIterations; $iter++) {
            $startHe = (($iter % 2) -eq 1)
            $word = if ($startHe) { "test" } else { "akuo" }
            if ($iter -gt 1) {
                [E2EWin32]::TapScan(0x1C, $false, $false) # Enter
                Pump-Events 40
            }
            Type-PhysicalString $word
            Press-Pause
        }

        $soakLines = @($box.Text -split "`r`n|`r|`n" | Where-Object { $_.Length -gt 0 })
        $mismatches = 0
        for ($i = 0; $i -lt $SoakIterations; $i++) {
            $exp = if ((($i + 1) % 2) -eq 1) { "test" } else { $expectedHeSoak }
            $got = if ($i -lt $soakLines.Count) { $soakLines[$i] } else { "<missing>" }
            if ($got -ne $exp) { $mismatches++ }
        }

        $lfProc.Refresh()
        $dHandles = $lfProc.HandleCount - $beforeHandles
        $dGdi     = [int][E2EWin32]::GetGuiResources($lfProc.Handle, 0) - $beforeGdi
        $dUser    = [int][E2EWin32]::GetGuiResources($lfProc.Handle, 1) - $beforeUser
        $dMemKB   = [int]($lfProc.WorkingSet64 / 1KB) - $beforeMemKB
        $modVks = @(0x10, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5)
        $stuck = @($modVks | Where-Object { ([E2EWin32]::GetAsyncKeyState($_) -band 0x8000) -ne 0 } | ForEach-Object { "0x{0:X2}" -f $_ })
        $soakOk = (-not $lfProc.HasExited) -and ($mismatches -eq 0) -and ($stuck.Count -eq 0) -and ($dHandles -lt 50) -and ($dGdi -lt 20) -and ($dUser -lt 20)
        Assert-Test "TC-13" "Soak ($SoakIterations alternating he<->en flips + resource/modifier check)" `
            $soakOk `
            "ok=$($SoakIterations - $mismatches)/$SoakIterations dHandles=$dHandles dGDI=$dGdi dUSER=$dUser dMemKB=$dMemKB stuck='$($stuck -join ',')'"
    }

    # ------------------------------------------------------------------
    # TC-11: Buffer overflow (max_buffer_len = 8 via portable config)
    # ------------------------------------------------------------------
    Stop-Process -Id $lfProc.Id -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 400
    $ovDir = Join-Path $OutDir "run-overflow"
    New-Item -ItemType Directory -Force -Path $ovDir | Out-Null
    Copy-Item -Force $ExePath (Join-Path $ovDir "langflip.exe")
    Set-Content -Path (Join-Path $ovDir "langflip.toml") -Value @"
[layouts]
primary = "00000409"
secondary = "0000040D"

[hotkey]
key = "Pause"
ctrl = false
alt = false
shift = false
meta = false

[behavior]
max_buffer_len = 8
replay_delay_ms = 1
toggle_on_empty_buffer = true
auto_start = false
"@
    $lfProc = Start-Process -FilePath (Join-Path $ovDir "langflip.exe") -PassThru
    Start-Sleep -Seconds 2

    Reset-Box "0000040D" 0x040D
    Type-PhysicalString "aaaa"
    $prefixHe = $box.Text
    Type-PhysicalString "abcdefgh"
    Press-Pause
    Assert-Test "TC-11" "Buffer overflow converts only retained tail (max_buffer_len=8)" `
        ($box.Text -eq ($prefixHe + "abcdefgh")) `
        "got='$($box.Text)' expected='$($prefixHe + 'abcdefgh')'"

    # ------------------------------------------------------------------
    # TC-12: --metrics privacy audit (zero keystrokes leaked to logs)
    # ------------------------------------------------------------------
    $metricsOut = ""
    if (Test-Path $stdoutLog) { $metricsOut += (Get-Content $stdoutLog -Raw) }
    if (Test-Path $stderrLog) { $metricsOut += (Get-Content $stderrLog -Raw) }
    $leaked = ($metricsOut -match "hello|fallback|privet|KEEP-CLIPBOARD")
    Assert-Test "TC-12" "--metrics privacy audit (zero keystrokes or clipboard text leaked)" `
        (-not $leaked) "Found sensitive text in metrics output!"
} finally {
    $form.Close()
    $form.Dispose()
    Get-Process -Name "langflip" -ErrorAction SilentlyContinue | Stop-Process -Force
}

$reportPath = Join-Path $OutDir "e2e-report.txt"
$results | Set-Content -Path $reportPath -Encoding UTF8

Write-Host ""
Write-Host "=== E2E Summary: $passed passed, $failed failed ===" -ForegroundColor $(if ($failed -eq 0) { "Green" } else { "Red" })
if ($failed -gt 0) {
    exit 1
}
