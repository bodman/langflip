//! Pure text helpers for the empty-buffer fallback and the login item.

/// Extracts the line that ends at the caret from `window`, the text just before it.
///
/// Returns `None` when the line is blank, longer than `max_len` characters, or cut off
/// because `window` does not reach back to its start.
pub fn line_before_caret(
    window: &str,
    window_reaches_start: bool,
    max_len: usize,
) -> Option<&str> {
    let line_start = window
        .char_indices()
        .rev()
        .find(|(_, c)| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
        .map(|(i, c)| i + c.len_utf8());
    let line = match line_start {
        Some(start) => &window[start..],
        None if window_reaches_start => window,
        None => return None,
    };
    if line.trim().is_empty() || line.chars().count() > max_len {
        return None;
    }
    Some(line)
}

/// `true` if macOS runs the app from a randomized read-only copy ("app translocation"),
/// whose path is useless as a login item.
pub fn is_translocated(exe_path: &str) -> bool {
    exe_path.contains("/AppTranslocation/")
}

/// Per-user LaunchAgent that starts `exe_path` at login.
pub fn launch_agent_plist(label: &str, exe_path: &str) -> String {
    let label = xml_escape(label);
    let exe_path = xml_escape(exe_path);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe_path}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
    <key>LimitLoadToSessionType</key>
    <string>Aqua</string>
</dict>
</plist>
"#
    )
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_the_text_after_the_last_line_break() {
        assert_eq!(line_before_caret("first\nakuo", false, 16), Some("akuo"));
        assert_eq!(line_before_caret("a\u{2028}akuo", false, 16), Some("akuo"));
        assert_eq!(line_before_caret("akuo", true, 16), Some("akuo"));
    }

    #[test]
    fn rejects_blank_truncated_and_overlong_lines() {
        assert_eq!(line_before_caret("", true, 16), None);
        assert_eq!(line_before_caret("text\n  ", true, 16), None);
        assert_eq!(line_before_caret("middle of a long line", false, 64), None);
        assert_eq!(line_before_caret("שלום", true, 3), None);
        assert_eq!(line_before_caret("שלום", true, 4), Some("שלום"));
    }

    #[test]
    fn plist_escapes_the_executable_path() {
        let plist = launch_agent_plist("x.langflip", "/Apps/R&D <1>/langflip");
        assert!(plist.contains("<string>/Apps/R&amp;D &lt;1&gt;/langflip</string>"));
        assert!(plist.contains("<string>x.langflip</string>"));
    }

    #[test]
    fn detects_translocated_apps() {
        assert!(is_translocated(
            "/private/var/folders/x/T/AppTranslocation/1-2/d/LangFlip.app/Contents/MacOS/langflip"
        ));
        assert!(!is_translocated(
            "/Applications/LangFlip.app/Contents/MacOS/langflip"
        ));
    }
}
