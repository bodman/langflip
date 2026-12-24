// End-to-end test for the macOS adapter.
//
//   swiftc -o /tmp/langflip-e2e tests/e2e/macos/e2e.swift
//   /tmp/langflip-e2e target/debug/langflip
//
// Needs a langflip binary built with `--features e2e-accept-injected` and the
// Accessibility permission for both programs. Opens a text window, types into it with
// synthetic key events, and compares the text. Do not type while it runs.
//
// Quit LangFlip first. A test config with `auto_start = false` removes the LaunchAgent of
// an installed LangFlip; back up ~/Library/LaunchAgents/io.github.bodman.langflip.plist.

import AppKit
import Carbon

let keyL = CGKeyCode(kVK_ANSI_L)
let shalomKeys = [kVK_ANSI_A, kVK_ANSI_K, kVK_ANSI_U, kVK_ANSI_O].map { CGKeyCode($0) }

func property(_ source: TISInputSource, _ key: CFString) -> AnyObject? {
    guard let raw = TISGetInputSourceProperty(source, key) else { return nil }
    return Unmanaged<AnyObject>.fromOpaque(raw).takeUnretainedValue()
}

func keyboardLayouts(includeDisabled: Bool) -> [TISInputSource] {
    let filter = [kTISPropertyInputSourceType as String: kTISTypeKeyboardLayout as String]
    return TISCreateInputSourceList(filter as CFDictionary, includeDisabled)?
        .takeRetainedValue() as? [TISInputSource] ?? []
}

/// The layout LangFlip picks for a language: the first enabled one.
func enabledLayout(_ language: String) -> TISInputSource? {
    keyboardLayouts(includeDisabled: false).first { source in
        (property(source, kTISPropertyInputSourceLanguages) as? [String])?.first == language
    }
}

let originalSource = TISCopyCurrentKeyboardInputSource().takeRetainedValue()
var addedSources: [TISInputSource] = []

/// Puts the user's keyboard settings back.
func restoreInputSources() {
    TISSelectInputSource(originalSource)
    addedSources.forEach { _ = TISDisableInputSource($0) }
}

final class Harness: NSObject, NSApplicationDelegate {
    let executable: URL
    let textView = NSTextView(frame: NSRect(x: 0, y: 0, width: 500, height: 200))
    var window: NSWindow!
    var langflip: Process?
    var failures = 0

    init(executable: URL) {
        self.executable = executable
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        window = NSWindow(
            contentRect: textView.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = textView
        window.center()
        textView.isAutomaticSpellingCorrectionEnabled = false
        textView.isAutomaticTextCompletionEnabled = false
        NSApp.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(textView)
        Thread.detachNewThread { self.runAll() }
    }

    // MARK: Helpers (test thread)

    func press(_ key: CGKeyCode, flags: CGEventFlags = []) {
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: down)!
            event.flags = flags
            event.post(tap: .cghidEventTap)
            usleep(15_000)
        }
    }

    func pressHotkey() {
        press(keyL, flags: [.maskControl, .maskShift])
    }

    func select(_ language: String) {
        DispatchQueue.main.sync {
            _ = TISSelectInputSource(enabledLayout(language)!)
        }
        usleep(400_000)
    }

    func setText(_ text: String) {
        DispatchQueue.main.sync {
            textView.string = text
            textView.setSelectedRange(NSRange(location: (text as NSString).length, length: 0))
        }
        // An arrow key makes LangFlip forget earlier keystrokes.
        press(CGKeyCode(kVK_RightArrow))
        usleep(100_000)
    }

    func expect(_ expected: String, _ name: String) {
        var actual = ""
        for _ in 0..<40 {
            actual = DispatchQueue.main.sync { textView.string }
            if actual == expected { break }
            usleep(50_000)
        }
        // Catch late extra characters too.
        usleep(150_000)
        actual = DispatchQueue.main.sync { textView.string }
        let passed = actual == expected
        if !passed { failures += 1 }
        print("\(passed ? "PASS" : "FAIL") \(name): expected \"\(expected)\", got \"\(actual)\"")
    }

    // MARK: Settings window (through the Accessibility API)

    func attribute(_ element: AXUIElement, _ name: String) -> AnyObject? {
        var value: AnyObject?
        AXUIElementCopyAttributeValue(element, name as CFString, &value)
        return value
    }

    /// First button or menu item below `root` with one of these titles.
    func find(_ titles: [String], under root: AXUIElement) -> AXUIElement? {
        if let title = attribute(root, kAXTitleAttribute) as? String, titles.contains(title),
            [kAXButtonRole, kAXMenuItemRole].contains(attribute(root, kAXRoleAttribute) as? String)
        {
            return root
        }
        let children = attribute(root, kAXChildrenAttribute) as? [AXUIElement] ?? []
        return children.lazy.compactMap { self.find(titles, under: $0) }.first
    }

    func waitFor(_ titles: [String], in attributeName: String) -> AXUIElement? {
        let app = AXUIElementCreateApplication(langflip!.processIdentifier)
        for _ in 0..<40 {
            var roots: [AXUIElement] = []
            if let list = attribute(app, attributeName) as? [AXUIElement] {
                roots = list
            } else if let single = attribute(app, attributeName) {
                roots = [single as! AXUIElement]
            }
            if let found = roots.lazy.compactMap({ self.find(titles, under: $0) }).first {
                return found
            }
            usleep(50_000)
        }
        return nil
    }

    func click(_ title: String, in attributeName: String = kAXWindowsAttribute) {
        guard let element = waitFor([title], in: attributeName) else {
            check(false, "find \"\(title)\"")
            return
        }
        AXUIElementPerformAction(element, kAXPressAction as CFString)
        usleep(300_000)
    }

    func check(_ passed: Bool, _ name: String) {
        if !passed { failures += 1 }
        print("\(passed ? "PASS" : "FAIL") \(name)")
    }

    /// Records a hotkey in Settings, saves it, and returns to the text window.
    func changeHotkey(from old: String, to new: String, key: CGKeyCode, flags: CGEventFlags) {
        click("Settings…", in: "AXExtrasMenuBar")
        click(old)
        check(
            waitFor(["Press the new hotkey…"], in: kAXWindowsAttribute) != nil,
            "clicking the hotkey starts recording")
        press(CGKeyCode(kVK_ANSI_K))
        check(
            waitFor(["Add ⌃, ⌥, or ⌘"], in: kAXWindowsAttribute) != nil,
            "a letter without a modifier is rejected")
        press(key, flags: flags)
        check(waitFor([new], in: kAXWindowsAttribute) != nil, "\(new) is recorded")
        click("Save")
        DispatchQueue.main.sync {
            NSApp.activate(ignoringOtherApps: true)
            window.makeKeyAndOrderFront(nil)
        }
        usleep(500_000)
    }

    // MARK: Tests

    func runAll() {
        guard AXIsProcessTrusted() else {
            print("FAIL: this program needs the Accessibility permission")
            DispatchQueue.main.sync { restoreInputSources() }
            exit(2)
        }
        let process = Process()
        process.executableURL = executable
        process.arguments = ["--metrics"]
        try! process.run()
        langflip = process
        sleep(3)
        guard process.isRunning else {
            print("FAIL: langflip exited during startup (is another copy running?)")
            DispatchQueue.main.sync { restoreInputSources() }
            exit(1)
        }

        select("en")
        setText("")
        shalomKeys.forEach { press($0) }
        expect("akuo", "typing passes through")
        pressHotkey()
        expect("שלום", "English to Hebrew")
        pressHotkey()
        expect("akuo", "round trip back to English")

        select("he")
        setText("")
        [kVK_ANSI_H, kVK_ANSI_E, kVK_ANSI_L, kVK_ANSI_L, kVK_ANSI_O].forEach {
            press(CGKeyCode($0))
        }
        expect("יקךךם", "typing Hebrew passes through")
        pressHotkey()
        expect("hello", "Hebrew to English")

        select("en")
        setText("keep ")
        shalomKeys.forEach { press($0) }
        press(CGKeyCode(kVK_Delete))
        pressHotkey()
        expect("keep שלו", "only the typed burst is converted")

        select("en")
        setText("first line\nakuo")
        pressHotkey()
        expect("first line\nשלום", "empty buffer converts the current line")

        select("en")
        setText("akuo")
        for round in 1...10 {
            pressHotkey()
            expect(round % 2 == 1 ? "שלום" : "akuo", "soak round \(round)")
        }

        changeHotkey(
            from: "⌃⇧L", to: "⌃⌥K", key: CGKeyCode(kVK_ANSI_K),
            flags: [.maskControl, .maskAlternate])
        select("en")
        setText("")
        shalomKeys.forEach { press($0) }
        press(CGKeyCode(kVK_ANSI_K), flags: [.maskControl, .maskAlternate])
        expect("שלום", "the recorded hotkey converts")
        // Recording must also accept the hotkey that is in use.
        changeHotkey(
            from: "⌃⌥K", to: "⌃⌥K", key: CGKeyCode(kVK_ANSI_K),
            flags: [.maskControl, .maskAlternate])
        changeHotkey(
            from: "⌃⌥K", to: "⌃⇧L", key: keyL, flags: [.maskControl, .maskShift])

        select("en")
        finish()
    }

    func finish() {
        langflip?.terminate()
        DispatchQueue.main.sync { restoreInputSources() }
        print(failures == 0 ? "All tests passed" : "\(failures) test(s) failed")
        exit(failures == 0 ? 0 : 1)
    }
}

setvbuf(stdout, nil, _IOLBF, 0)
guard CommandLine.arguments.count == 2 else {
    print("usage: langflip-e2e <path to langflip>")
    exit(2)
}
// LangFlip reads the enabled layouts at startup, so enable both before launching it.
for (language, id) in [("en", "com.apple.keylayout.US"), ("he", "com.apple.keylayout.Hebrew")]
where enabledLayout(language) == nil {
    let source = keyboardLayouts(includeDisabled: true).first {
        property($0, kTISPropertyInputSourceID) as? String == id
    }
    guard let source else {
        print("FAIL: no \(language) keyboard layout on this system")
        exit(2)
    }
    TISEnableInputSource(source)
    addedSources.append(source)
}
let harness = Harness(executable: URL(fileURLWithPath: CommandLine.arguments[1]))
NSApplication.shared.setActivationPolicy(.regular)
NSApplication.shared.delegate = harness
NSApplication.shared.run()
