//! Terminal key encoding, independent of native text composition.
use alacritty_terminal::term::TermMode;
use gpui::{Keystroke, Modifiers};

/// Option must not start a dead key when configured as Meta. An existing IME
/// composition always retains ownership of its keys.
pub fn option_as_meta(mac: bool, enabled: bool, modifiers: Modifiers, marked: bool) -> bool {
    modifiers.alt && !modifiers.platform && !marked && (!mac || enabled)
}

pub fn encode_key(key: &Keystroke, mode: TermMode, mac: bool, option_alt: bool) -> Option<Vec<u8>> {
    let m = key.modifiers;
    let name = key.key.as_str();
    if mac && m.platform && !m.control && !m.alt {
        return match name {
            "left" => Some(vec![1]),
            "right" => Some(vec![5]),
            "backspace" => Some(vec![21]),
            _ => None,
        };
    }
    if m.platform {
        return None;
    }
    if mac && m.alt && !m.control {
        match name {
            "left" => return Some(b"\x1bb".to_vec()),
            "right" => return Some(b"\x1bf".to_vec()),
            _ => {}
        }
    }
    let alt = m.alt && (!mac || option_alt);
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(alt) + 4 * u8::from(m.control);
    let final_byte = match name {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    };
    if let Some(last) = final_byte {
        let sequence = if modifier > 1 {
            format!("\x1b[1;{modifier}{last}")
        } else if name.starts_with('f') || mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{last}")
        } else {
            format!("\x1b[{last}")
        };
        return Some(sequence.into_bytes());
    }
    let tilde = match name {
        "insert" => 2,
        "delete" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        "f5" => 15,
        "f6" => 17,
        "f7" => 18,
        "f8" => 19,
        "f9" => 20,
        "f10" => 21,
        "f11" => 23,
        "f12" => 24,
        _ => 0,
    };
    if tilde != 0 {
        return Some(
            if modifier == 1 {
                format!("\x1b[{tilde}~")
            } else {
                format!("\x1b[{tilde};{modifier}~")
            }
            .into_bytes(),
        );
    }
    let bytes = match name {
        "enter" => {
            if mode.contains(TermMode::LINE_FEED_NEW_LINE) {
                b"\r\n".to_vec()
            } else {
                vec![13]
            }
        }
        "escape" | "esc" => vec![27],
        "backspace" => vec![if m.control { 8 } else { 127 }],
        "tab" if m.shift => b"\x1b[Z".to_vec(),
        "tab" => vec![9],
        _ if m.control => {
            let c = if name == "space" {
                ' '
            } else {
                name.chars().next()?
            };
            if name != "space" && name.chars().count() != 1 {
                return None;
            }
            vec![match c {
                'a'..='z' => c as u8 - b'a' + 1,
                'A'..='Z' => c as u8 - b'A' + 1,
                ' ' | '@' | '2' | '`' => 0,
                '[' | '3' => 27,
                '\\' | '4' => 28,
                ']' | '5' => 29,
                '^' | '6' => 30,
                '_' | '7' | '/' => 31,
                '?' | '8' => 127,
                _ => return None,
            }]
        }
        _ if alt => {
            if name == "space" {
                vec![b' ']
            } else if name.chars().count() == 1 {
                shifted_key(name, m.shift).into_bytes()
            } else {
                return None;
            }
        }
        // Native text input owns printable characters, including non-US layouts.
        _ => return None,
    };
    Some(if alt {
        [vec![27], bytes].concat()
    } else {
        bytes
    })
}

fn shifted_key(key: &str, shift: bool) -> String {
    if !shift {
        return key.to_owned();
    }
    let c = key.chars().next().unwrap_or(' ');
    let plain = "`1234567890-=[]\\;',./";
    let shifted = "~!@#$%^&*()_+{}|:\"<>?";
    if let Some(i) = plain.chars().position(|p| p == c) {
        shifted.chars().nth(i).unwrap().to_string()
    } else {
        key.to_uppercase()
    }
}

/// ESC is removed from bracketed data so pasted text cannot terminate its own bracket.
pub fn encode_paste(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\n");
    if bracketed {
        format!("\x1b[200~{}\x1b[201~", text.replace(['\x1b', '\r'], "")).into_bytes()
    } else {
        text.replace('\n', "\r").into_bytes()
    }
}

/// Wheel reporting uses the application's protocol; primary drags stay local.
pub fn encode_wheel(
    up: bool,
    column: usize,
    row: usize,
    modifiers: Modifiers,
    mode: TermMode,
) -> Vec<u8> {
    let button = 64
        + u8::from(!up)
        + 4 * u8::from(modifiers.shift)
        + 8 * u8::from(modifiers.alt)
        + 16 * u8::from(modifiers.control);
    if mode.contains(TermMode::SGR_MOUSE) {
        return format!("\x1b[<{button};{};{}M", column + 1, row + 1).into_bytes();
    }
    if mode.contains(TermMode::UTF8_MOUSE) {
        if column > 2014 || row > 2014 {
            return Vec::new();
        }
        return format!(
            "\x1b[M{}{}{}",
            (button + 32) as char,
            char::from_u32(column as u32 + 33).unwrap(),
            char::from_u32(row as u32 + 33).unwrap()
        )
        .into_bytes();
    }
    if column > 222 || row > 222 {
        return Vec::new();
    }
    vec![
        27,
        b'[',
        b'M',
        button + 32,
        column as u8 + 33,
        row as u8 + 33,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(s: &'static str) -> Keystroke {
        Keystroke::parse(s).unwrap()
    }
    #[test]
    fn navigation_and_control() {
        for (k, want) in [
            ("up", "\x1b[A"),
            ("ctrl-left", "\x1b[1;5D"),
            ("shift-tab", "\x1b[Z"),
            ("ctrl-c", "\x03"),
            ("ctrl-space", "\x00"),
            ("f12", "\x1b[24~"),
        ] {
            assert_eq!(
                encode_key(&key(k), TermMode::empty(), false, false).unwrap(),
                want.as_bytes(),
                "{k}"
            );
        }
        assert_eq!(
            encode_key(&key("up"), TermMode::APP_CURSOR, false, false).unwrap(),
            b"\x1bOA"
        );
        assert!(encode_key(&key("a"), TermMode::empty(), true, false).is_none());
    }
    #[test]
    fn mac_editing_and_meta_use_physical_key() {
        for (k, want) in [
            ("cmd-left", "\x01"),
            ("cmd-right", "\x05"),
            ("cmd-backspace", "\x15"),
            ("alt-left", "\x1bb"),
            ("alt-right", "\x1bf"),
            ("alt-shift-1", "\x1b!"),
        ] {
            assert_eq!(
                encode_key(&key(k), TermMode::empty(), true, true).unwrap(),
                want.as_bytes()
            );
        }
        let mut k = key("alt-e");
        k.key_char = Some("´".into());
        assert_eq!(
            encode_key(&k, TermMode::empty(), true, true).unwrap(),
            b"\x1be"
        );
        assert!(encode_key(&k, TermMode::empty(), true, false).is_none());
        assert!(option_as_meta(true, true, k.modifiers, false));
        assert!(!option_as_meta(true, true, k.modifiers, true));
        assert!(!option_as_meta(true, false, k.modifiers, false));
    }
    #[test]
    fn paste_is_one_bracket_and_normalizes_newlines() {
        assert_eq!(encode_paste("a\r\nb", false), b"a\rb");
        assert_eq!(
            encode_paste("a\x1b[201~\nb", true),
            b"\x1b[200~a[201~\nb\x1b[201~"
        );
    }
    #[test]
    fn wheel_reports_sgr_and_legacy_coordinates() {
        assert_eq!(
            encode_wheel(true, 9, 2, Modifiers::default(), TermMode::SGR_MOUSE),
            b"\x1b[<64;10;3M"
        );
        assert_eq!(
            encode_wheel(false, 0, 0, Modifiers::default(), TermMode::empty()),
            b"\x1b[Ma!!"
        );
        assert!(encode_wheel(true, 300, 2, Modifiers::default(), TermMode::empty()).is_empty());
    }
}
