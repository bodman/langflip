# Feature Specification: macOS Adapter

**Feature Branch**: `007-macos-adapter`
**Created**: 2026-12-22
**Status**: Implemented

## Summary

Adds `langflip-platform-mac`, which implements the existing `langflip-core` ports on macOS 11 and later. The conversion engine is unchanged.

## Design

| Port | macOS implementation |
|---|---|
| `InputListener` | Session-level `CGEventTap` on its own thread. Waits for the Accessibility permission and removes the tap if it is revoked. |
| `InputInjector` | `CGEventPost` with a marker in `EventSourceUserData`. |
| `LayoutController` | Text Input Sources (`TISSelectInputSource`) on the main thread; `UCKeyTranslate` for reverse mapping. |
| `FocusObserver` | Front app process ID; Accessibility API for selections and the empty-buffer fallback. |
| `TrayHost` | `NSStatusItem` menu and an AppKit Settings window. |

## Behavior that differs from Windows

1. **Default hotkey is Control+Shift+L.** Mac keyboards have no Pause key. A PC keyboard's Pause and Scroll Lock arrive as F15 and F14. If `langflip.toml` names a `hotkey.key`, omitted modifiers are off.
2. **Replayed events carry their text.** The injector translates each key under the new layout and attaches the result, so an app that handles the layout switch late still receives the right characters.
3. **Held modifiers are not released.** Each posted event has its own modifier flags, so `MaskKey` and `ReleaseModifier` steps do nothing.
4. **The empty-buffer fallback does not use the clipboard.** It selects the line through the Accessibility API and reads it back before anything is erased. It skips password fields, terminals, and controls without that support.
5. **Start at login** is a LaunchAgent at `~/Library/LaunchAgents/io.github.bodman.langflip.plist`.
6. **Settings records the hotkey** instead of offering a key list. While it records, the event tap lets every key through, so the current hotkey can be pressed too. Letters, digits, punctuation, and Space need Control, Option, or Command.

## Limitations

- Only keyboard layouts can be paired, not input methods such as Pinyin or Kotoeri.
- Layouts enabled while LangFlip runs appear after a restart.
- macOS hides keystrokes from all apps while a password field has focus.
- Characters typed with Option reset the buffer.
- Focus is tracked per app. Switching windows with the mouse or keyboard resets the buffer, but a window that an app opens by itself does not.
