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
    [ValidateSet("setup", "open-target", "focus-target", "read-target", "set-clipboard", "get-clipboard", "restart-langflip", "verify-lifecycle")]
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
    schtasks /Create /TN $taskName /TR $tr /SC ONCE /ST 00:00 /IT /F | Out-Null
    schtasks /Run /TN $taskName | Out-Null

    # Wait up to 15s for the interactive step to finish writing its marker
    for ($i = 0; $i -lt 75; $i++) {
        if (Test-Path $OutFile) { break }
        Start-Sleep -Milliseconds 200
    }
    schtasks /Delete /TN $taskName /F 2>&1 | Out-Null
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
        $res = Invoke-Interactive @"
Start-Process -FilePath '$ExePath'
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
        $res = Invoke-Interactive @"
Start-Process -FilePath '$ExePath'
Start-Sleep -Seconds 2
'RESTART_OK' | Set-Content -Path '$OutFile' -Encoding UTF8
"@
        Write-Output $res
    }

    "open-target" {
        $klid = switch ($Layout) {
            "en-US" { "00000409" }
            "he-IL" { "0000040D" }
            "ru-RU" { "00000419" }
            default { "00000409" }
        }
        $res = Invoke-Interactive @"
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WinApi {
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr LoadKeyboardLayout(string pwszKLID, uint Flags);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
}
'@
Get-Process -Name 'notepad' -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300
`$proc = Start-Process 'notepad.exe' -PassThru
for (`$i = 0; `$i -lt 30; `$i++) {
    `$proc.Refresh()
    if (`$proc.MainWindowHandle -ne [IntPtr]::Zero) { break }
    Start-Sleep -Milliseconds 150
}
[WinApi]::SetForegroundWindow(`$proc.MainWindowHandle) | Out-Null
`$hkl = [WinApi]::LoadKeyboardLayout('$klid', 1)
[WinApi]::PostMessage(`$proc.MainWindowHandle, 0x0050, [IntPtr]::Zero, `$hkl) | Out-Null
Start-Sleep -Milliseconds 300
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
`$proc = Get-Process -Name 'notepad' -ErrorAction Stop | Select-Object -First 1
[WinFocus]::SetForegroundWindow(`$proc.MainWindowHandle) | Out-Null
Start-Sleep -Milliseconds 200
'FOCUS_OK' | Set-Content -Path '$OutFile' -Encoding UTF8
"@
        Write-Output $res
    }

    "read-target" {
        # Reads the text of Notepad using UI Automation (works on both Win10 Win32 Edit & Win11 WinUI 3 RichEditD2DPT)
        $res = Invoke-Interactive @"
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
`$proc = Get-Process -Name 'notepad' -ErrorAction Stop | Select-Object -First 1
`$root = [System.Windows.Automation.AutomationElement]::FromHandle(`$proc.MainWindowHandle)
`$cond = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::Document
)
`$doc = `$root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, `$cond)
if (-not `$doc) {
    `$condEdit = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Edit
    )
    `$doc = `$root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, `$condEdit)
}
`$text = ''
if (`$doc) {
    `$pat = `$null
    if (`$doc.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]`$pat)) {
        `$text = `$pat.DocumentRange.GetText(-1).TrimEnd("`r", "`n")
    } elseif (`$doc.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]`$pat)) {
        `$text = `$pat.Current.Value
    }
}
`$text | Set-Content -Path '$OutFile' -Encoding UTF8 -NoNewline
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
(Get-Clipboard -Raw) | Set-Content -Path '$OutFile' -Encoding UTF8 -NoNewline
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
