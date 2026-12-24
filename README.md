# LangFlip

**Fix accidentally mistyped text across keyboard languages in-place — in any app, including command-line terminals — with a single hotkey.**

![LangFlip animated terminal demo](docs/demo.svg)

---

## Download & Quick Start

- **Windows 11 (x64)**: **[Download `langflip.exe`](https://github.com/bodman/langflip/releases/latest/download/langflip.exe)** (~2.8 MB, standalone binary, zero runtime dependencies)
- **macOS 11+ (Apple Silicon & Intel)**: **[Download `LangFlip-macos.dmg`](https://github.com/bodman/langflip/releases/latest/download/LangFlip-macos.dmg)** (universal binary)
- **All Releases & Checksums**: [GitHub Releases](https://github.com/bodman/langflip/releases/latest)

### Windows 11

1. Download `langflip.exe` and double-click it (if Windows SmartScreen prompts for an unsigned open-source executable, click **More info → Run anyway**).
2. LangFlip starts silently in your **Windows 11 system tray** (no console window).
3. Start typing anywhere (Notepad, Edge/Chrome, Windows Terminal, PowerShell, CMD) — if you realize you're in the wrong language, hit **`Pause/Break`** to flip the text and switch layouts in-place.

### macOS (11 or later)

1. Download `LangFlip-macos.dmg`, open it, and drag LangFlip to **Applications**.
2. Open LangFlip. The app is not notarized by Apple, so macOS blocks the first launch: go to **System Settings → Privacy & Security** and click **Open Anyway**. A `⇄` icon then appears in the menu bar.
3. Allow LangFlip under **System Settings → Privacy & Security → Accessibility**. It starts working without a restart. After an update, remove the old entry there and allow the new version.
4. Add both languages under **System Settings → Keyboard → Input Sources**. Restart LangFlip if you add one later.
5. Type in the wrong language, then press **`Control+Shift+L`**.

To build the app and the disk image yourself, install [rustup](https://rustup.rs) and the Xcode Command Line Tools, then run `./scripts/build-macos-app.sh`.

The menu bar icon opens **Settings…** (languages, hotkey, start at login). If a full menu bar hides the icon, open LangFlip again from Applications to show Settings. Settings are stored in `~/Library/Application Support/langflip/langflip.toml`. See [the macOS spec](specs/007-macos-adapter/spec.md) for differences from Windows and known limitations.

---

## System Tray & Menu Bar

When running, LangFlip sits quietly in the **Windows 11 system tray** (blue rounded swap-arrow icon `⇄`; if hidden, click `^` in the bottom-right taskbar and drag it out) or the **macOS menu bar** (`⇄` icon).

- **Open the menu** (right-click on Windows, click on macOS):
  - **Settings...** — opens the native Settings window where you can select:
    - **Primary language** and **Secondary language** (automatically populated from the keyboard layouts installed on your system).
    - **Trigger hotkey** (`Pause`, `ScrollLock`, `Space`, `F1`–`F12`, `A`–`Z`) and optional modifiers (`Ctrl` / `Alt` / `Shift` / `Win` on Windows; `Control` / `Option` / `Shift` / `Command` on macOS). On macOS, click the hotkey and press the keys you want.
    - **Start at login** — toggles automatic startup when you sign in.
    - Clicking **Save** writes your choices to `langflip.toml` and applies them **immediately** with no restart required; **Cancel** discards changes.
  - **Exit / Quit** — removes the icon, cleanly unhooks all OS input listeners, and exits immediately.
- **Single-instance & Explorer recovery**: Launching LangFlip a second time avoids duplicate instances (on macOS, re-opening the app brings up Settings), and on Windows, if Explorer restarts, LangFlip automatically re-registers its tray icon.

---

## The Problem

If you regularly type in two keyboard languages on **Windows 11** or **macOS** (for example, **English** and **Hebrew**, or English and Russian/Ukrainian/Greek), you know this daily frustration:

1. You start typing a sentence, URL, or shell command — e.g., intending to type `hello world` or `dir`.
2. Halfway through, you look up and see gibberish: `יקךךם 'םרךג` or `גןר`.
3. You have to stop, delete everything you typed, switch the keyboard layout (`Alt+Shift` / `Win+Space` on Windows, `Control+Space` / `Globe` on macOS), and retype it from scratch.

**LangFlip** eliminates that loop. Hit one hotkey (**`Pause/Break`** on Windows, **`Control+Shift+L`** on macOS by default) and LangFlip:
1. Switches your active keyboard layout to the other configured language (and **confirms** the OS accepted the switch *before* erasing anything),
2. Erases the mistyped burst,
3. Replays your physical keystrokes under the new layout so the text flips cleanly in-place, and
4. Leaves you in the right language to keep typing seamlessly.

Pressing the hotkey a second time cleanly round-trips the text back.

---

## Why LangFlip? (What It Replaces)

Several utilities have tried to solve this over the years, each with trade-offs LangFlip was built to avoid:

| Existing Tool | Limitation | How LangFlip Differs |
|---|---|---|
| **LangOver / הפוך על הפוך (*Hafoch Al Hafoch*)** | Legacy Windows 7-era freeware; unmaintained and breaks in modern Windows 11 apps (WinUI Notepad, Chromium, Terminal). | Built natively for **Windows 11** (including WinUI 3 Notepad paced injection and Edge/Chrome Omnibox inline-autocomplete handling) and **macOS 11+**. |
| **Punto Switcher / Caramba Switcher** | Closed-source / freemium; automatic switching frequently misfires on code, acronyms, and terminal commands; telemetry concerns. | **100% open-source, manual-first** (only acts when you press the hotkey), zero network/telemetry, and keystrokes stay strictly in volatile RAM. |
| **Mahou** | Mature Windows tool, but Windows-only (.NET/C#) with a sprawling legacy UI. | **Written in Rust** (~2.8 MB standalone Windows binary, universal macOS app) with a cross-platform core (`langflip-core`) decoupled from thin OS adapters. |
| **Clipboard-based scripts / fixers** | Rely on `Ctrl+C` / `Ctrl+V` (or `⌘C` / `⌘V`), which break in terminals/SSH and clobber your clipboard. | Uses **physical keystroke replay** (`SendInput` on Windows, `CGEventPost` on macOS), so it works in terminals, browsers, and native apps without touching your clipboard. |

---

## Built in Rust with Safety & Privacy First

- **Language & Architecture**: Implemented in **Rust** (pinned `1.100.0`) as a 4-crate workspace:
  - `langflip-core` — 100% OS-independent domain engine (key classification, hotkey matching, layout resolution, bounded buffer, injection planner, config loader) with strict TDD unit & integration tests runnable natively on Linux.
  - `langflip-platform-win` — thin Windows 11 Win32 adapter (low-level hooks, `GetGUIThreadInfo` + `WM_INPUTLANGCHANGEREQUEST` layout switching, UI Automation Omnibox selection check, native system tray & Settings dialog).
  - `langflip-platform-mac` — thin macOS adapter (`CGEventTap`, Text Input Sources, Accessibility API, menu bar item & AppKit Settings window).
  - `langflip-app` — thin native binary (`langflip.exe` on Windows, `LangFlip.app` on macOS, no console window).
- **Safe Conversion Ordering**: Switches and confirms the target layout *before* sending a single Backspace, and cancels cleanly if focus or input changes — so rejected switches never delete your text.
- **Privacy by Design**: Bounded RAM-only keystroke buffer with redacted `Debug`; keystrokes are never written to disk, sent over the network, or logged in any build.
- **Native System Tray / Menu Bar Utility**: Launches silently with a swap-arrow icon (`⇄`), single-instance guard, and native Settings UI.

---

## Configuration Options

LangFlip works out of the box with zero configuration (defaulting to **English ↔ Hebrew**, with **`Pause/Break`** on Windows and **`Control+Shift+L`** on macOS), and can be configured either through the **Settings window** or via **`langflip.toml`**.

### 1. Native Settings Window
Open **Settings...** from the Windows 11 system tray or macOS menu bar:
- **Primary language** & **Secondary language** — populated automatically from your installed OS keyboard layouts.
- **Trigger hotkey** — choose any supported physical key (`Pause`, `ScrollLock`, `Space`, `F1`–`F12`, `A`–`Z`) plus optional modifier keys. On macOS, click the hotkey and press the new combination, which may also use digits and punctuation.
- **Start at login** — toggle automatic startup on login.
- Clicking **Save** persists to `langflip.toml` and applies **immediately** with no restart required.

### 2. Configuration File (`langflip.toml`)
Lookup precedence:
1. `langflip.toml` next to the executable *(portable override)*
2. `%APPDATA%\langflip\langflip.toml` *(Windows)* or `~/Library/Application Support/langflip/langflip.toml` *(macOS)*
3. Built-in defaults

See [langflip.example.toml](langflip.example.toml) for a ready-to-copy template:

```toml
[layouts]
# Primary language tags ("en", "he", "ru"), BCP-47 tags ("en-US", "en-IN", "he-IL"),
# or exact Windows KLIDs ("00000409" US, "00004009" India, "0000040D" Hebrew,
# "0002040D" Hebrew Standard, "0003040D" Hebrew Standard 2018).
primary = "en"
secondary = "he"

[hotkey]
# Physical key name (layout-independent): "Pause", "ScrollLock", "Space", "F1"-"F12", "A"-"Z"
key = "Pause"
ctrl = false
alt = false
shift = false
meta = false

[behavior]
# Maximum buffered keystrokes per burst (valid range: 1..=512).
max_buffer_len = 128
# Per-keystroke replay delay in ms (valid range: 0..=10; default 1 ms).
replay_delay_ms = 1
# When true, pressing the hotkey on an empty buffer toggles the keyboard layout.
toggle_on_empty_buffer = true
```

| Section & Key | Default | Valid Values | Description |
|---|---|---|---|
| `layouts.primary` | `"en"` | Language tag, BCP-47 tag, or exact OS layout ID | First layout in the toggle pair (must differ from `secondary`). |
| `layouts.secondary` | `"he"` | Language tag, BCP-47 tag, or exact OS layout ID | Second layout in the toggle pair. |
| `hotkey.key` | `"Pause"` | `Pause`, `ScrollLock`, `Space`, `F1`–`F12`, `A`–`Z` | Physical trigger key (matched by scan code, independent of active layout). |
| `hotkey.ctrl` / `alt` / `shift` / `meta` | `false` | `true` / `false` | Optional modifier keys required alongside `hotkey.key`. |
| `behavior.max_buffer_len` | `128` | `1..=512` | Hard upper bound on buffered keystrokes per burst. |
| `behavior.replay_delay_ms` | `1` | `0..=10` | Per-keystroke pacing in milliseconds during replay. |
| `behavior.toggle_on_empty_buffer` | `true` | `true` / `false` | Toggle the active keyboard layout when the hotkey is pressed on an empty buffer. |

*(Invalid syntax or out-of-range values fail fast at startup with a clear error message. Optional `--metrics` CLI flag attaches to a parent console to print non-sensitive timing diagnostics.)*

---

## Building from Source (Isolated Rust Toolchain)

All host and toolchain dependencies are declared in `toolchain/deps.conf` and `rust-toolchain.toml`, and installed strictly inside `<repo>/.toolchain/` without touching `~/.rustup`, `~/.cargo`, or shell profile files:

```bash
# 1. Audit host dependencies and bootstrap the isolated Rust toolchain
./scripts/setup-env.sh --install-system-deps

# 2. Run all core unit & integration tests natively on Linux
./scripts/cargo.sh test --workspace --locked

# 3. Run host + Windows cross-target Clippy lints
./scripts/cargo.sh clippy --workspace --all-targets --locked -- -D warnings
./scripts/cargo.sh clippy --target x86_64-pc-windows-gnu --workspace --locked -- -D warnings

# 4. Cross-compile standalone Windows 11 release binary
./scripts/cargo.sh build --release --locked --target x86_64-pc-windows-gnu -p langflip-app
# Output: target/x86_64-pc-windows-gnu/release/langflip.exe
```

See [specs/001-mvp-layout-converter/quickstart.md](specs/001-mvp-layout-converter/quickstart.md) for the full developer quickstart and verification checklist.

---

## Testing & Pre-Release Verification

Every change and release is verified across a **4-layer test pipeline** (see [tests/TEST_PLAN.md](tests/TEST_PLAN.md) and [tests/README.md](tests/README.md)):

| Layer | Environment | What It Verifies |
|---|---|---|
| **1. Core Unit & Integration Suite** | Linux, Windows & macOS CI (`cargo test --workspace --locked` + `clippy -D warnings`) | Unit & engine tests covering keystroke classification, hotkey matching, layout resolution, bounded buffer overflow, injection planning, config precedence/validation, and redacted `Debug`. |
| **2. Automated Windows & macOS E2E CI** | GitHub Actions `windows-latest` ([e2e-windows.yml](.github/workflows/e2e-windows.yml), [run-e2e.ps1](tests/e2e/run-e2e.ps1)) & `macos-15-intel` ([macos.yml](.github/workflows/macos.yml), [e2e.swift](tests/e2e/macos/e2e.swift)) | Automated end-to-end conversion, round-trip, Backspace/Enter boundaries, empty-buffer fallback, 3rd-layout safety, soak tests (Windows), and universal DMG verification (macOS). |
| **3. Clean-Room Disposable Sandbox** | Windows 11 Sandbox ([launch-sandbox.ps1](tests/sandbox/launch-sandbox.ps1)) | Tests the **unmodified release `langflip.exe`** on a fresh disposable Windows 11 desktop: first-run experience, clean registry/auto-start, PE metadata/SHA-256/Authenticode, and Windows Defender / SmartScreen behavior. |
| **4. Multi-OS Hardware Scan-Code VMs** | VirtualBox + Vagrant ([tests/vm/](tests/vm/)) — Windows 11 24H2 & Windows 10 22H2 | Injects genuine hardware PS/2 scan codes (`VBoxManage controlvm keyboardputscancode`, `LLKHF_INJECTED = 0`) against the **100% unmodified release binary** in real Win11 WinUI 3 Notepad and Win10 Win32 Notepad, including `explorer.exe` restart recovery, auto-start persistence, and optional multi-cycle soak runs. |

---

## Roadmap

- **Completed**:
  - **Spec 001**: Isolated Rust toolchain, cross-platform core engine, Windows 11 hook/injector/layout adapter (Notepad, browsers, Windows Terminal/PowerShell).
  - **Spec 002**: Browser address bar (Edge/Chrome Omnibox) inline-autocomplete detection via Windows UI Automation.
  - **Spec 003**: Native Windows 11 system tray icon, right-click menu (**Settings...** / **Exit**), live-reload Settings dialog, and single-instance guard.
  - **Spec 007**: macOS adapter with a menu bar item and Settings window.
- **Planned**:
  - Cursor-aware buffer editing (`Left`/`Right`/`Home`/`End`/`Delete` without resetting the burst).
  - Focus-aware multi-line buffers (`Enter` survives in multi-line editors while still resetting in terminals & single-line fields).
  - Automatic 2-layout OS discovery & Windows logon auto-start toggle.
  - Linux platform adapter reusing `langflip-core`.

---

## License & Privacy

- **License**: LangFlip is open-source software licensed under the [MIT License](LICENSE).
- **Privacy**: LangFlip is 100% offline with zero telemetry — see [PRIVACY.md](PRIVACY.md).

