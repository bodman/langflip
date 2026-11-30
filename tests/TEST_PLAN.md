# LangFlip — Exhaustive Testing Plan

A practical, layered testing plan tailored to LangFlip's architecture (`WH_KEYBOARD_LL` hook, `SendInput` replay, `WM_INPUTLANGCHANGEREQUEST` layout switching, UIA Omnibox check, `Shift+Home+Ctrl+C` empty-buffer fallback, native system tray/Settings UI, and Registry auto-start).

---

## 1. Recommended Test Infrastructure (Best & Easiest Setup)

Rather than doing everything manually in heavy VMs, split testing into **3 fast layers**:

| Layer | Tooling | Effort / Speed | What It Covers |
|---|---|---|---|
| **1. Core Logic (Automated)** | `cargo test --workspace` (Linux + GitHub Actions) | ~2 seconds | Buffer, key classification, hotkey matching, layout resolution, injection planner, config parsing. |
| **2. Windows UI E2E (Automated)** | PowerShell / Python (`pywinauto` or `uiautomation`) running on **GitHub Actions `windows-latest`** or local Win11 | ~1–2 minutes | Real Win32 `Edit`, Notepad, PowerShell, Edge Omnibox, clipboard restore, Settings save/reload, single-instance guard. |
| **3. Clean-Room & Multi-OS Matrix** | **Windows Sandbox** *(fastest for Win11)* + **VirtualBox / Vagrant** *(for Win10 & multi-build Win11)* | ~5 sec (Sandbox) / ~30 sec (VM snapshot) | SmartScreen/Defender behavior, fresh first-run, Win10 vs Win11 23H2/24H2, DPI scaling, UAC/UIPI, Explorer restart, reboot auto-start. |

### Why Combine Windows Sandbox + VirtualBox/Vagrant?
- **Use Windows Sandbox first (built into Win11 Pro/Enterprise):** Boots a fresh, disposable Windows 11 desktop in ~5 seconds from a `.wsb` file with zero disk bloat. Ideal for testing fresh downloads, Defender/SmartScreen, first-run experience, and clean registry state.
- **Use VirtualBox + Vagrant for what Sandbox can't do:**
  - **Windows 10 22H2** (classic Win32 Notepad, legacy taskbar/tray, older ConHost/DWM).
  - **Windows 11 23H2 vs 24H2** (WinUI 3 Notepad differences, XAML taskbar, stricter Defender).
  - **Reboot persistence** (testing `Start with Windows` across sign-out/reboot — Sandbox wipes on close).
  - **Best Vagrant/VirtualBox workflow:** Provision once with English + Hebrew + Russian + Arabic keyboard layouts + Edge/Chrome/Firefox/VS Code, then take a **`clean-baseline` VirtualBox snapshot**. Restoring a snapshot takes ~3 seconds vs. minutes of Vagrant provisioning.

> [!WARNING]
> **VirtualBox Keyboard Gotcha:** VirtualBox Guest Additions can intercept `Pause/Break`, `ScrollLock`, or the configured VirtualBox **Host Key** (default: Right `Ctrl`). Before testing in VirtualBox, remap the VirtualBox Host Key to an unused key (e.g., Right `Alt` or `F12`) and verify physical scan codes reach the guest OS.

---

## 2. Matrix A — Windows Flavors & System Environments

| Category | Test Variants | What to Verify |
|---|---|---|
| **OS Versions** | Windows 10 22H2 (Home/Pro), Windows 11 23H2, Windows 11 24H2 | Tray icon rendering, DWM dark/light titlebar & menu styling, `GetGUIThreadInfo` + `WM_INPUTLANGCHANGEREQUEST` reliability, Win32 vs WinUI 3 Notepad. |
| **Keyboard Layout Modes** | Windows default (shared layout) **AND** *"Let me use a different input method for each app window"* enabled | Layout switch confirms properly in both modes without reverting when switching windows. |
| **Installed Layout Sets** | 1) `en-US` + `he-IL` (`0000040D`)<br>2) `en-US` + Hebrew Standard (`0002040D` / `0003040D`)<br>3) `en-IN` (`00004009`) + `he-IL`<br>4) **3+ layouts** (`en-US` + `he-IL` + `ru-RU`)<br>5) **Single layout only** (`en-US`)<br>6) **Dead-key layout** (`en-US` + `de-DE` / `fr-FR`) | Correct layout resolution, 3rd-layout safety (never erases text when typing in `ru-RU` if pair is `en`/`he`), graceful warning on single layout, no stuck dead-key state. |
| **Privilege / UIPI** | Standard `langflip.exe` vs **Elevated (Admin)** PowerShell, CMD, Task Manager, Admin Notepad | Windows UIPI blocks `SendInput` into elevated windows from non-elevated processes. Verify LangFlip **aborts/fails safely without hanging, crashing, or leaving stuck modifiers**. |
| **Display & Theme** | 100%, 125%, 150%, 200% DPI; dual monitors with mixed DPI (e.g. 100% + 150%); Light mode, Dark mode, High Contrast mode | Settings dialog layout, fonts, Nord Calm dark dropdowns, modifier toggle pills, and tray icon stay crisp and unclipped (`PerMonitorV2`). |
| **Security Posture** | Default Windows Defender + SmartScreen on fresh Windows Sandbox (downloaded via Edge/Chrome with Mark-of-the-Web `Zone.Identifier`) | Document exact SmartScreen/Defender behavior, verify zero false-positive quarantine after signing / Microsoft submission. |

---

## 3. Matrix B — Target Applications & Text Box Engines

Different Windows UI frameworks handle `SendInput`, Backspace timing, `WM_INPUTLANGCHANGEREQUEST`, and `Shift+Home+Ctrl+C` very differently. Test at least one representative app from every row:

| Engine / Category | Representative Targets | Specific Risks to Probe |
|---|---|---|
| **Win32 Classic** | Win10 Notepad, `Win+R` Run dialog, File Explorer rename (`F2`), Save-As filename box | Fast injection, autocomplete dropdown in `Win+R`, selection behavior in `F2` rename. |
| **WinUI 3 / UWP** | Win11 Notepad, Windows Start/Search bar, Settings search box, Sticky Notes | Dropped first Backspace (`15ms` settle + `replay_delay_ms`), search result popup stealing focus/selection. |
| **Chromium Browsers** | Edge & Chrome: `<input>`, `<textarea>`, `contenteditable` (Gmail, Google Docs, Notion), **Omnibox address bar** | Inline greyed-out Omnibox autocomplete (Spec 002 UIA check), `contenteditable` rich editors swallowing rapid Backspaces. |
| **Gecko Browser** | Firefox: address bar (URL autocomplete) + web forms | Verify whether Firefox's UIA autocomplete behaves identically to Chromium Omnibox. |
| **Electron Apps** | VS Code (editor, Command Palette, integrated terminal), Slack / Discord / Teams | Editor auto-closing quotes/brackets (`"`, `(`, `'`) interfering with replayed scan codes; chat composer `Shift+Home` behavior. |
| **Terminals / Shells** | Windows Terminal (PowerShell 7, PS 5.1, CMD, WSL bash/zsh, SSH), legacy `conhost.exe` | **Empty-buffer fallback** (`Shift+Home+Ctrl+C` in terminals — `Ctrl+C` sends `SIGINT` in bash/CMD if not careful!), RTL display quirks in terminal, scan-code replay speed. |
| **Microsoft Office** | Word (RTL/LTR paragraphs), Excel (in-cell edit vs formula bar), OneNote | Excel cell-edit mode (`Shift+Home` vs cell navigation), Word auto-correct interfering with replay. |
| **Password / Secure Fields** | Browser `<input type="password">`, KeePass / Bitwarden / 1Password | Verify keystrokes are never logged/leaked, and accidental hotkey press doesn't corrupt hidden password input. |
| **Remote / Nested** | Remote Desktop (`mstsc.exe`), WSLg GUI apps | Verify whether hook/layout switch applies locally vs remotely without stuck keys. |

> [!IMPORTANT]
> **High-Priority Edge Case Spotted for Terminals:** In **Spec 005** (empty-buffer fallback), LangFlip uses `Shift+Home` + `Ctrl+C` when the buffer is empty. In **CMD, PowerShell, WSL, or SSH**, sending `Ctrl+C` when nothing is selected sends **`SIGINT`** (canceling the running command or printing `^C`)! Definitely include this in your test matrix and verify whether terminals should be excluded from the `Ctrl+C` empty-buffer fallback.

---

## 4. Matrix C — Functional & Edge-Case Scenarios

### 4.1 Core Conversion & Keystroke Edge Cases
- [ ] **Basic burst & round-trip (both directions):**
  - `he-IL` → `en-US`: Type `יקךךם 'םרךג` → press hotkey → `hello world` → press hotkey again → `יקךךם 'םרךג`.
  - `en-US` → `he-IL`: Type `akuo` → press hotkey → `שלום` → press hotkey again → `akuo`.
- [ ] **Punctuation & symbol keys:** Keys whose physical scan codes map to letters in Hebrew (e.g., `,` → `ת`, `.` → `ץ`, `/` → `.`, `;` → `ף`, `'` → `,`, `[` / `]`).
- [ ] **Shift & CapsLock:** Mixed-case English (`Hello World!`), Shift+digits (`!@#$%`), CapsLock ON during burst, Shift held across multiple keys.
- [ ] **Numpad keys:** Digits with `NumLock ON` (buffered) vs navigation with `NumLock OFF` (resets buffer).
- [ ] **Inline Backspace editing:** Type 10 chars, press Backspace 3 times, type 2 more chars, then flip — exact 9 chars erased and replayed.
- [ ] **Buffer overflow (`max_buffer_len = 128`):** Type 150 chars and flip — only the retained 128-char tail is erased and replayed; first 22 chars remain untouched.
- [ ] **Reset boundaries:** Verify buffer clears cleanly on `Enter`, `Tab`, `Esc`, Arrow keys, `Home`/`End`/`PgUp`/`PgDn`, `Delete`, mouse click, `Alt+Tab`, `Ctrl+A`/`C`/`V`/`X`/`Z`.

### 4.2 Empty-Buffer Fallback & Clipboard Preservation (Spec 005)
- [ ] **Fallback trigger:** Type text, click away and back (or restart LangFlip), place caret at end of mistyped text, press hotkey → flips the line before caret.
- [ ] **Existing selection:** Highlight a mistyped word with mouse/Shift+Arrows, press hotkey → replaces only the selected word.
- [ ] **Empty / whitespace-only line:** Press hotkey on blank line → toggles layout cleanly without erasing previous line.
- [ ] **Clipboard restoration:** Test fallback when clipboard previously held:
  1. Plain text (`"keep me"`)
  2. Multi-line Unicode/Hebrew text
  3. An image/screenshot (`CF_DIB` / bitmap)
  4. Copied files in File Explorer (`CF_HDROP`)
  5. Completely empty clipboard
- [ ] **Terminal safety:** Press hotkey on an empty buffer inside PowerShell, CMD, and WSL bash (confirm no accidental `^C` / `SIGINT` or destructive behavior).

### 4.3 Hotkey & Timing Edge Cases
- [ ] **All hotkey types:** Single key (`Pause`, `ScrollLock`, `F9`) and modifier combos (`Ctrl+Shift+Space`, `Alt+Z`, `Win+Shift+X`).
- [ ] **Left vs Right modifiers & `AltGr`:** Trigger combo using right-side `RShift`/`RCtrl`; type `AltGr` characters on international layouts without false triggers.
- [ ] **Auto-repeat suppression:** Hold hotkey down for 2 seconds — triggers **once**, does not rapidly ping-pong.
- [ ] **Rapid typing / focus change mid-conversion:** Start typing or press `Alt+Tab` immediately after hitting hotkey → stale abort triggers, layout restores, no text injected into wrong window.
- [ ] **Rejected layout switch:** Target app ignores `WM_INPUTLANGCHANGEREQUEST` → **zero Backspaces sent**, text stays intact.
- [ ] **Replay pacing:** Test `replay_delay_ms = 0`, `1` (default), and `10` in both Win11 Notepad and VS Code.

### 4.4 System Tray, Settings UI, Config & Lifecycle
- [ ] **Config precedence:** Portable `langflip.toml` next to `langflip.exe` overrides `%APPDATA%\langflip\langflip.toml`, which overrides built-in defaults.
- [ ] **Invalid config:** Syntax error, `primary == secondary`, `max_buffer_len = 0` or `999`, `replay_delay_ms = 50` → fails fast with clear error, never corrupts existing config.
- [ ] **Live-reload Settings dialog:** Change languages, hotkey, and `Start with Windows` → click **Save** → new settings work immediately without restart. Click **Cancel** → changes discarded.
- [ ] **Duplicate Settings click:** Click **Settings...** while dialog is already open → focuses existing window (no crash / `RefCell` panic / duplicate window).
- [ ] **Single-instance guard:** Launch `langflip.exe` a second time → exits cleanly with no duplicate tray icon or double hooks.
- [ ] **Explorer.exe restart:** Kill and restart `explorer.exe` via Task Manager → LangFlip tray icon automatically reappears and remains functional.
- [ ] **Auto-start (`HKCU\...\Run`):** Enable → sign out & sign back in (in VM) → LangFlip starts automatically. Disable → sign out & back in → does not start. Move `langflip.exe` to a new folder → verify updated path on next launch.
- [ ] **Clean Exit:** Right-click tray → **Exit** → icon disappears immediately (no ghost icon on hover), process terminates, keyboard typing unaffected.

### 4.5 Security & Privacy Audit
- [ ] **`--metrics` log audit:** Run `langflip.exe --metrics`, type sensitive strings + passwords, trigger conversions/aborts/fallbacks → verify **zero keystrokes, scan codes, or clipboard text** ever appear in console output.
- [ ] **Zero network activity:** Verify with Windows Resource Monitor / Process Monitor (or firewall block rule) that `langflip.exe` makes **0 outbound/inbound connections**.
- [ ] **Signature & Hash verification:** After SignPath is active, verify `Get-AuthenticodeSignature langflip.exe` returns `Valid` with timestamp, and `SHA256SUMS.txt` matches.

### 4.6 Soak & Heavy-Repetition Stress Testing
- [ ] **Repeated bidirectional bursts (50–100+ cycles):** Alternate `he-IL -> en-US` and `en-US -> he-IL` flips continuously (e.g. `.\run-vm-e2e.ps1 -VmName win11 -SoakIterations 50`) — verify 100% conversion accuracy with zero dropped chars or layout desync.
- [ ] **Repeated empty-buffer fallbacks:** Trigger 25+ consecutive empty-buffer fallbacks with clipboard content present — verify clipboard never degrades or leaks and `OpenClipboard` never stalls.
- [ ] **Resource & handle stability:** Sample `langflip.exe` `HandleCount`, `WorkingSet64`, `GDI` objects, and `USER` objects before vs. after soak — confirm no monotonic leak.
- [ ] **Zero stuck modifiers:** After heavy repetition, verify `GetAsyncKeyState` for `Shift`, `Ctrl`, `Alt`, and `Win` reports all keys released.
- [ ] **Hook health & latency:** Confirm `max_hook_us` stays well under `LowLevelHooksTimeout` and `WH_KEYBOARD_LL` is never silently evicted by Windows.
- [ ] **Settings UI open/close repetition:** Open and Save/Cancel the Settings dialog 20 times consecutively — verify zero GDI/USER handle leaks or UI freezes.

---

## 5. Recommended Execution Cadence

1. **Every Commit / PR (Automated, ~2 min):**
   - `cargo test --workspace --locked` + `clippy -D warnings` + MSVC build on GitHub Actions.
2. **Every Release Tag (`v*`, ~10 min):**
   - Run automated Windows E2E smoke script (Win32 Edit, Win11 Notepad, PowerShell, Edge Omnibox, clipboard restore).
   - Boot **Windows Sandbox** (`.wsb`), download the release binary via Edge, verify SmartScreen/Defender, tray, Settings, and basic flip.
   - Check VirusTotal + Authenticode signature.
3. **Major Releases / Platform Changes (~30–45 min):**
   - Run full **VirtualBox/Vagrant** snapshot matrix: Windows 10 22H2 + Windows 11 23H2/24H2, 3-layout safety, UIPI/Admin window test, DPI scaling, Office/VS Code/Firefox, and reboot auto-start test.
