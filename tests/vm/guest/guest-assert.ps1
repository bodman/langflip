<#
.SYNOPSIS
    Guest-side helper executed over WinRM by `run-vm-e2e.ps1`.
    Uses an interactive scheduled task (`schtasks /it`) whenever launching GUI
    processes so they attach to the logged-in interactive desktop session
    (where WH_KEYBOARD_LL, tray icons, and SendInput operate).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet("setup", "open-target", "focus-target", "read-target", "set-clipboard", "get-clipboard", "restart-langflip", "verify-lifecycle", "read-logs", "sample-health")]
    [string]$Action,
    [string]$ExeSource = "C:\langflip\dist\langflip.exe",
    [string]$Target = "notepad",
    [string]$Layout = "he-IL",
    [string]$Text = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$WorkDir = "C:\LangFlipTest"
$ExePath = Join-Path $WorkDir "langflip.exe"
$OutFile = Join-Path $WorkDir "guest-action.out"

function Invoke-Interactive([string]$ScriptBlockText) {
    $scriptPath = Join-Path $WorkDir "interactive-step.ps1"
    Remove-Item -Force -ErrorAction SilentlyContinue $OutFile
    $wrapped = @"
`$ErrorActionPreference = 'Stop'
try {
$ScriptBlockText
} catch {
    "ERROR: `$_" | Set-Content -Path '$OutFile' -Encoding UTF8
    exit 1
}
"@
    Set-Content -Path $scriptPath -Value $wrapped -Encoding UTF8

    $taskName = "LangFlipInteractiveStep"
    $tr = "powershell.exe -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$scriptPath`""
    $st = (Get-Date).AddMinutes(10).ToString("HH:mm")
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $createOut = & schtasks /Create /TN $taskName /TR $tr /SC ONCE /ST $st /IT /F 2>&1
        if ($LASTEXITCODE -ne 0) { throw "schtasks /Create failed: $($createOut -join ' ')" }
        $runOut = & schtasks /Run /TN $taskName 2>&1
        if ($LASTEXITCODE -ne 0) { throw "schtasks /Run failed: $($runOut -join ' ')" }
    } finally {
        $ErrorActionPreference = $prevEap
    }

    # Wait up to 15s for the interactive step to finish writing its marker
    for ($i = 0; $i -lt 75; $i++) {
        if (Test-Path $OutFile) { break }
        Start-Sleep -Milliseconds 200
    }
    $ErrorActionPreference = "Continue"
    & schtasks /Delete /TN $taskName /F 2>&1 | Out-Null
    $ErrorActionPreference = $prevEap
    if (-not (Test-Path $OutFile)) {
        throw "Interactive step timed out (ensure a user is logged into the VM desktop)."
    }
    $content = (Get-Content -Path $OutFile -Raw -Encoding UTF8).Trim()
    if ($content.StartsWith("ERROR:")) { throw $content }
    return $content
}

switch ($Action) {
    "setup" {
        New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null
        Get-Process -Name "langflip" -ErrorAction SilentlyContinue | Stop-Process -Force
        Start-Sleep -Milliseconds 300
        Copy-Item -Force $ExeSource $ExePath

        # Verify PE VERSIONINFO
        $vi = (Get-Item $ExePath).VersionInfo
        if ($vi.ProductName -ne "LangFlip") {
            throw "Expected ProductName='LangFlip', got '$($vi.ProductName)'"
        }

        # Invalid config must fail fast
        $badDir = Join-Path $WorkDir "bad-cfg"
        New-Item -ItemType Directory -Force -Path $badDir | Out-Null
        Copy-Item -Force $ExePath (Join-Path $badDir "langflip.exe")
        Set-Content -Path (Join-Path $badDir "langflip.toml") -Value "broken = [!!"
        $badProc = Start-Process -FilePath (Join-Path $badDir "langflip.exe") -Wait -PassThru -WindowStyle Hidden
        Remove-Item -Recurse -Force $badDir
        if ($badProc.ExitCode -eq 0) { throw "Invalid config unexpectedly exited 0." }

        # Launch LangFlip in the interactive desktop + test single-instance guard
        $outLog = Join-Path $WorkDir "langflip.out.log"
        $errLog = Join-Path $WorkDir "langflip.err.log"
        Remove-Item -Force -ErrorAction SilentlyContinue $outLog, $errLog, (Join-Path $WorkDir "langflip-2.out.log"), (Join-Path $WorkDir "langflip-2.err.log")
        $res = Invoke-Interactive @"
Start-Process -FilePath '$ExePath' -ArgumentList '--metrics' -RedirectStandardOutput '$outLog' -RedirectStandardError '$errLog'
Start-Sleep -Seconds 2
`$p2 = Start-Process -FilePath '$ExePath' -Wait -PassThru
`$running = @(Get-Process -Name 'langflip' -ErrorAction SilentlyContinue).Count
if (`$p2.ExitCode -eq 0 -and `$running -eq 1) {
    'SETUP_OK' | Set-Content -Path '$OutFile' -Encoding UTF8
} else {
    throw "Single-instance check failed: exit=`$(`$p2.ExitCode) running=`$running"
}
"@
        Write-Output $res
    }

    "restart-langflip" {
        Get-Process -Name "langflip" -ErrorAction SilentlyContinue | Stop-Process -Force
        Start-Sleep -Milliseconds 300
        $outLog = Join-Path $WorkDir "langflip-2.out.log"
        $errLog = Join-Path $WorkDir "langflip-2.err.log"
        $res = Invoke-Interactive @"
Start-Process -FilePath '$ExePath' -ArgumentList '--metrics' -RedirectStandardOutput '$outLog' -RedirectStandardError '$errLog'
Start-Sleep -Seconds 2
'RESTART_OK' | Set-Content -Path '$OutFile' -Encoding UTF8
"@
        Write-Output $res
    }

    "read-logs" {
        $chunks = @()
        foreach ($name in @("langflip.out.log", "langflip.err.log", "langflip-2.out.log", "langflip-2.err.log")) {
            $p = Join-Path $WorkDir $name
            if (Test-Path $p) { $chunks += "--- $name ---`n" + (Get-Content -Path $p -Raw -ErrorAction SilentlyContinue) }
        }
        Write-Output ($chunks -join "`n")
    }

    "sample-health" {
        $res = Invoke-Interactive @"
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WinHealth {
    [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);
    [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int vKey);
}
'@
`$p = Get-Process -Name 'langflip' -ErrorAction Stop | Select-Object -First 1
`$gdi  = [WinHealth]::GetGuiResources(`$p.Handle, 0)
`$user = [WinHealth]::GetGuiResources(`$p.Handle, 1)
`$modVks = @(0x10, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5)
`$stuck = @()
foreach (`$vk in `$modVks) {
    if (([WinHealth]::GetAsyncKeyState(`$vk) -band 0x8000) -ne 0) { `$stuck += ('0x{0:X2}' -f `$vk) }
}
`$obj = [pscustomobject]@{
    handles      = `$p.HandleCount
    workingSetKB = [int](`$p.WorkingSet64 / 1KB)
    gdi          = [int]`$gdi
    user         = [int]`$user
    stuckMods    = (`$stuck -join ',')
}
(`$obj | ConvertTo-Json -Compress) | Set-Content -Path '$OutFile' -Encoding ASCII -NoNewline
"@
        Write-Output $res
    }

    "open-target" {
        $targetLangId = switch ($Layout) {
            "en-US" { 0x0409 }
            "he-IL" { 0x040D }
            "ru-RU" { 0x0419 }
            default { 0x0409 }
        }
        $fallbackKlid = switch ($Layout) {
            "en-US" { "00000409" }
            "he-IL" { "0000040D" }
            "ru-RU" { "00000419" }
            default { "00000409" }
        }
        $scratchFile = Join-Path $WorkDir "scratch.txt"
        Set-Content -Path $scratchFile -Value "" -NoNewline -Encoding UTF8
        $res = Invoke-Interactive @"
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WinApi {
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr childAfter, string className, string windowName);
    [DllImport("user32.dll")] public static extern int GetKeyboardLayoutList(int nBuff, [Out] IntPtr[] lpList);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr LoadKeyboardLayout(string pwszKLID, uint Flags);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
    public static IntPtr FindInstalledHkl(ushort langId, string fallbackKlid) {
        int count = GetKeyboardLayoutList(0, null);
        if (count > 0) {
            var list = new IntPtr[count];
            GetKeyboardLayoutList(count, list);
            foreach (var hkl in list) {
                ushort low = (ushort)((ulong)hkl.ToInt64() & 0xFFFF);
                if (low == langId) return hkl;
            }
        }
        return LoadKeyboardLayout(fallbackKlid, 1);
    }
}
'@
Get-Process -Name 'notepad' -ErrorAction SilentlyContinue | Stop-Process -Force
for (`$w = 0; `$w -lt 25; `$w++) {
    if (-not (Get-Process -Name 'notepad' -ErrorAction SilentlyContinue)) { break }
    Start-Sleep -Milliseconds 200
}
`$hwnd = [IntPtr]::Zero
`$hEdit = [IntPtr]::Zero
for (`$attempt = 0; `$attempt -lt 2 -and `$hwnd -eq [IntPtr]::Zero; `$attempt++) {
    Start-Process 'notepad.exe' -ArgumentList '"$scratchFile"'
    for (`$i = 0; `$i -lt 40; `$i++) {
        `$p = Get-Process -Name 'notepad' -ErrorAction SilentlyContinue | Where-Object { `$_.MainWindowHandle -ne [IntPtr]::Zero } | Select-Object -First 1
        if (`$p) { `$hwnd = `$p.MainWindowHandle; break }
        Start-Sleep -Milliseconds 150
    }
}
if (`$hwnd -eq [IntPtr]::Zero) { throw 'Timed out waiting for Notepad window.' }
Start-Sleep -Milliseconds 400
[WinApi]::SetForegroundWindow(`$hwnd) | Out-Null
`$hEdit = [WinApi]::FindWindowEx(`$hwnd, [IntPtr]::Zero, 'Edit', `$null)
if (`$hEdit -eq [IntPtr]::Zero) {
    `$hBox = [WinApi]::FindWindowEx(`$hwnd, [IntPtr]::Zero, 'NotepadTextBox', `$null)
    if (`$hBox -ne [IntPtr]::Zero) {
        `$hEdit = [WinApi]::FindWindowEx(`$hBox, [IntPtr]::Zero, 'RichEditD2DPT', `$null)
    }
}
if (`$hEdit -eq [IntPtr]::Zero) { throw 'Notepad launched but editor control was not ready.' }
`$hkl = [WinApi]::FindInstalledHkl($targetLangId, '$fallbackKlid')
[WinApi]::PostMessage(`$hwnd, 0x0050, [IntPtr]::Zero, `$hkl) | Out-Null
if (`$hEdit -ne [IntPtr]::Zero) {
    [WinApi]::PostMessage(`$hEdit, 0x0050, [IntPtr]::Zero, `$hkl) | Out-Null
}
Start-Sleep -Milliseconds 350
'OPEN_OK' | Set-Content -Path '$OutFile' -Encoding UTF8
"@
        Write-Output $res
    }

    "focus-target" {
        $res = Invoke-Interactive @"
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WinFocus {
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
}
'@
`$proc = Get-Process -Name 'notepad' -ErrorAction Stop | Where-Object { `$_.MainWindowHandle -ne [IntPtr]::Zero } | Select-Object -First 1
[WinFocus]::SetForegroundWindow(`$proc.MainWindowHandle) | Out-Null
Start-Sleep -Milliseconds 200
'FOCUS_OK' | Set-Content -Path '$OutFile' -Encoding UTF8
"@
        Write-Output $res
    }

    "read-target" {
        # Reads the text of Notepad directly via Win32 WM_GETTEXT on Edit (Win10) or
        # RichEditD2DPT (Win11), avoiding WinUI 3 XAML UIA FindFirst crashes.
        $res = Invoke-Interactive @"
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class WinRead {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr hWndParent, EnumWindowsProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr hWnd, uint Msg, IntPtr wParam, StringBuilder lParam);
    public static IntPtr FindEditorHwnd(IntPtr root) {
        IntPtr visibleMatch = IntPtr.Zero;
        IntPtr anyMatch = IntPtr.Zero;
        EnumChildWindows(root, (h, lp) => {
            var cls = new StringBuilder(64);
            GetClassName(h, cls, cls.Capacity);
            string name = cls.ToString();
            if (name == "RichEditD2DPT" || name == "Edit") {
                if (anyMatch == IntPtr.Zero) anyMatch = h;
                if (IsWindowVisible(h)) { visibleMatch = h; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return visibleMatch != IntPtr.Zero ? visibleMatch : anyMatch;
    }
    public static string GetControlText(IntPtr hWnd) {
        int len = (int)SendMessage(hWnd, 0x000E, IntPtr.Zero, IntPtr.Zero); // WM_GETTEXTLENGTH
        if (len <= 0) return string.Empty;
        var sb = new StringBuilder(len + 2);
        SendMessage(hWnd, 0x000D, (IntPtr)sb.Capacity, sb); // WM_GETTEXT
        return sb.ToString();
    }
}
'@
`$proc = Get-Process -Name 'notepad' -ErrorAction Stop | Where-Object { `$_.MainWindowHandle -ne [IntPtr]::Zero } | Select-Object -First 1
if (-not `$proc) { throw 'Notepad main window not found.' }
`$hEdit = [WinRead]::FindEditorHwnd(`$proc.MainWindowHandle)
if (`$hEdit -eq [IntPtr]::Zero) {
    throw 'Could not locate Notepad Edit or RichEditD2DPT child control.'
}
`$text = [WinRead]::GetControlText(`$hEdit).TrimEnd("`r", "`n")
`$b64 = [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes(`$text))
"B64:`$b64" | Set-Content -Path '$OutFile' -Encoding ASCII -NoNewline
"@
        Write-Output $res
    }

    "set-clipboard" {
        $escaped = $Text.Replace("'", "''")
        $res = Invoke-Interactive @"
Set-Clipboard -Value '$escaped'
'CLIP_SET_OK' | Set-Content -Path '$OutFile' -Encoding UTF8
"@
        Write-Output $res
    }

    "get-clipboard" {
        $res = Invoke-Interactive @"
`$clip = Get-Clipboard -Raw
if (`$null -eq `$clip) { `$clip = '' }
`$b64 = [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes(`$clip))
"B64:`$b64" | Set-Content -Path '$OutFile' -Encoding ASCII -NoNewline
"@
        Write-Output $res
    }

    "verify-lifecycle" {
        $res = Invoke-Interactive @"
`$runVal = (Get-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'LangFlip' -ErrorAction SilentlyContinue).LangFlip
if ([string]::IsNullOrWhiteSpace(`$runVal)) {
    throw 'Expected HKCU Run\LangFlip entry to be populated.'
}
# Restart explorer.exe and verify langflip stays alive
Stop-Process -Name 'explorer' -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 3
if (-not (Get-Process -Name 'explorer' -ErrorAction SilentlyContinue)) {
    Start-Process 'explorer.exe'
    Start-Sleep -Seconds 3
}
`$stillRunning = @(Get-Process -Name 'langflip' -ErrorAction SilentlyContinue).Count
if (`$stillRunning -ne 1) {
    throw "LangFlip did not survive explorer.exe restart (count=`$stillRunning)."
}
'LIFECYCLE_OK' | Set-Content -Path '$OutFile' -Encoding UTF8
"@
        Write-Output $res
    }
}
