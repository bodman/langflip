# Privacy Policy

**Effective Date:** November 29, 2026

LangFlip is a local, offline open-source desktop utility. Your privacy is a core design requirement of the software.

## 1. No Data Collection or Network Activity

LangFlip **does not collect, store remotely, transmit, or share** any personal data, usage analytics, crash reports, or telemetry. The application makes **zero network connections**.

## 2. Keystroke & Text Handling

To convert mistyped text in-place when you press your configured hotkey:
- Keystrokes from your active typing burst are held strictly in a **bounded, volatile RAM-only buffer** and are cleared automatically on conversion, focus changes, navigation boundaries, or application exit.
- Keystrokes are **never** written to disk, logged (even when `--metrics` diagnostics are enabled), or transmitted anywhere.
- If you trigger the hotkey on an empty buffer, LangFlip may briefly use the local Windows clipboard to read the current line before the cursor and immediately restores your prior clipboard contents; no text is saved or sent outside your machine. On macOS, it reads that line through the Accessibility API and does not use the clipboard.

## 3. Local-Only Storage

The only data LangFlip writes locally on your device is:
- **Configuration file (`langflip.toml`)** in `%APPDATA%\langflip\` (or next to `langflip.exe` in portable mode), storing your selected keyboard layouts, hotkey, timing preferences, and auto-start toggle.
- **Windows auto-start setting** (when enabled by you): a standard per-user Registry value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

On macOS, the configuration file is in `~/Library/Application Support/langflip/`, and the auto-start setting is a LaunchAgent file, `~/Library/LaunchAgents/io.github.bodman.langflip.plist`.

## 4. Third-Party Services

LangFlip does not integrate with any third-party analytics, advertising, or cloud services. Downloads and release hosting are provided through GitHub, which is governed by [GitHub's Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).

## 5. Contact

If you have questions or concerns about this Privacy Policy, please open an issue on the project repository:
https://github.com/bodman/langflip/issues
