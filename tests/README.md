# LangFlip Isolated Test Environments

Reproducible, self-contained Windows test harnesses that test the **unmodified release `langflip.exe`** without polluting your host machine.

---

## 1. Windows 11 Sandbox (Fastest Clean-Room Check — ~5s)

Uses Windows Sandbox (built into Windows 11 Pro/Enterprise) to boot a fresh, disposable Windows 11 desktop, configure `en-US` + `he-IL` layouts, run automated checks (PE metadata, SHA-256, Authenticode signature, invalid-config fail-fast, single-instance guard, registry auto-start), write a report to `tests/sandbox/output/sandbox-report.txt`, and open Notepad + Edge for quick interactive checks.

```powershell
# Test a locally built binary (auto-detects dist\langflip.exe or target\...\langflip.exe):
.\tests\sandbox\launch-sandbox.ps1

# Or test a specific binary:
.\tests\sandbox\launch-sandbox.ps1 -ExePath .\dist\langflip.exe

# Or download the latest GitHub Release inside Sandbox (with Mark-of-the-Web for SmartScreen/Defender testing):
.\tests\sandbox\launch-sandbox.ps1 -DownloadLatest
```

---

## 2. Vagrant + VirtualBox Multi-OS Matrix (Windows 10 22H2 + Windows 11)

Self-contained VMs provisioned with **Google Chrome, Mozilla Firefox, VS Code, Windows Terminal, PowerShell 7, Notepad++**, and keyboard layouts **`en-US`, `he-IL`, and `ru-RU`**.

### One-Time Provisioning & Baseline Snapshot

```powershell
cd tests\vm

# Provision Windows 11 VM and save a 3-second-restore snapshot
vagrant up win11
vagrant snapshot save win11 clean-baseline

# Provision Windows 10 22H2 VM and save a 3-second-restore snapshot
vagrant up win10
vagrant snapshot save win10 clean-baseline
```

*(Override default Vagrant Cloud boxes with `$env:LANGFLIP_WIN10_BOX` or `$env:LANGFLIP_WIN11_BOX` if you use local boxes.)*

### Run Automated Hardware-Scan-Code E2E Suite

`run-vm-e2e.ps1` uses `VBoxManage controlvm <vm> keyboardputscancode` to inject **true PS/2 hardware scan codes** (`LLKHF_INJECTED = 0` → `InjectedBy::Physical`), testing the unmodified release `langflip.exe` end-to-end:

```powershell
# Run E2E suite on Windows 11 (optionally restoring clean-baseline first):
.\tests\vm\run-vm-e2e.ps1 -VmName win11 -RestoreSnapshot

# Run E2E suite on Windows 10 22H2:
.\tests\vm\run-vm-e2e.ps1 -VmName win10 -RestoreSnapshot
```

### Automated Test Cases Covered by `run-vm-e2e.ps1`
- **Setup**: PE `VERSIONINFO` metadata, invalid `langflip.toml` fail-fast, single-instance guard.
- **TC-01**: Basic `he-IL` → `en-US` burst conversion + round-trip in Notepad (Win32 Edit on Win10 / WinUI 3 RichEditD2DPT on Win11 via UI Automation).
- **TC-02**: Inline Backspace editing mid-burst.
- **TC-03**: `Enter` reset boundary (line 1 untouched, line 2 flips).
- **TC-04**: Empty-buffer fallback + clipboard preservation.
- **TC-05**: 3rd-layout safety (`ru-RU` never destructively erased when pair is `en`/`he`).
- **TC-06**: Auto-start registry entry (`HKCU\...\Run\LangFlip`) + `explorer.exe` restart recovery.

> **VirtualBox Tip:** Remap VirtualBox's Host Key (File → Preferences → Input → Virtual Machine → Host Key Combination) away from Right `Ctrl` if testing `Ctrl`-modifier hotkeys interactively.

---

## macOS End-to-End Test

Types into its own text window with synthetic key events and checks the converted text. CI runs it in [macos.yml](../.github/workflows/macos.yml). To run it on a Mac, quit LangFlip first, allow your terminal under **Privacy & Security → Accessibility**, and do not type during the run:

```bash
cargo build --locked -p langflip-app --features e2e-accept-injected
printf '[behavior]\nauto_start = false\n' > target/debug/langflip.toml
swiftc -o target/debug/langflip-e2e tests/e2e/macos/e2e.swift
./target/debug/langflip-e2e target/debug/langflip
```
