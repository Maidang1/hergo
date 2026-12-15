//! Prefix-key chord state machine, literal attach encoding, and platform direct keys.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Outcome of handling one normalized key string in [`PrefixMachine`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrefixResult {
    pub consumed: bool,
    pub action: String,
    pub index: usize,
    pub send: Vec<u8>,
}

/// A custom user command bound under `keys.command`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CustomCommand {
    pub command: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub description: String,
}

/// Prefix and chord binding table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bindings {
    pub prefix: String,
    pub actions: BTreeMap<String, String>,
    pub indices: BTreeMap<String, usize>,
    pub commands: Vec<CustomCommand>,
    pub diagnostics: Vec<String>,
}

impl Default for Bindings {
    fn default() -> Self {
        Self::defaults()
    }
}

impl Bindings {
    /// Standard Herdr prefix chords (`ctrl+b` prefix).
    #[must_use]
    pub fn defaults() -> Self {
        let mut actions = BTreeMap::new();
        let mut indices = BTreeMap::new();
        for (key, action) in [
            ("prefix+?", "help"),
            ("prefix+s", "settings"),
            ("prefix+shift+n", "new_workspace"),
            ("prefix+shift+g", "new_worktree"),
            ("prefix+shift+w", "rename_workspace"),
            ("prefix+shift+d", "close_workspace"),
            ("prefix+w", "workspace_picker"),
            ("prefix+g", "goto"),
            ("prefix+b", "toggle_sidebar"),
            ("prefix+q", "detach"),
            ("prefix+shift+r", "reload_config"),
            ("prefix+o", "open_notification_target"),
            ("prefix+c", "new_tab"),
            ("prefix+shift+t", "rename_tab"),
            ("prefix+p", "previous_tab"),
            ("prefix+n", "next_tab"),
            ("prefix+shift+x", "close_tab"),
            ("prefix+shift+p", "rename_pane"),
            ("prefix+e", "edit_scrollback"),
            ("prefix+[", "copy_mode"),
            ("prefix+v", "split_vertical"),
            ("prefix+%", "split_vertical"),
            ("prefix+d", "split_vertical"),
            ("prefix+-", "split_horizontal"),
            ("prefix+minus", "split_horizontal"),
            ("prefix+\"", "split_horizontal"),
            ("prefix+shift+h", "swap_pane_left"),
            ("prefix+shift+j", "swap_pane_down"),
            ("prefix+shift+k", "swap_pane_up"),
            ("prefix+shift+l", "swap_pane_right"),
            ("prefix+shift+left", "swap_pane_left"),
            ("prefix+shift+down", "swap_pane_down"),
            ("prefix+shift+up", "swap_pane_up"),
            ("prefix+shift+right", "swap_pane_right"),
            ("prefix+z", "zoom"),
            ("prefix+x", "close_pane"),
            ("prefix+r", "resize_mode"),
            ("prefix+h", "focus_pane_left"),
            ("prefix+left", "focus_pane_left"),
            ("prefix+j", "focus_pane_down"),
            ("prefix+down", "focus_pane_down"),
            ("prefix+k", "focus_pane_up"),
            ("prefix+up", "focus_pane_up"),
            ("prefix+l", "focus_pane_right"),
            ("prefix+right", "focus_pane_right"),
            ("prefix+space", "cycle_pane_next"),
        ] {
            actions.insert(key.to_owned(), action.to_owned());
        }
        for n in 1..=9_usize {
            let chord = format!("prefix+{n}");
            actions.insert(chord.clone(), "switch_tab".to_owned());
            indices.insert(chord, n - 1);
        }
        Self {
            prefix: "ctrl+b".to_owned(),
            actions,
            indices,
            commands: Vec::new(),
            diagnostics: Vec::new(),
        }
    }
}

/// UI-thread owned state machine for Herdr's prefix chords and interactive split resize mode.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrefixMachine {
    pub bindings: Bindings,
    pub awaiting: bool,
    pub resize: bool,
}

impl PrefixMachine {
    #[must_use]
    pub fn new(bindings: Bindings) -> Self {
        Self {
            bindings,
            awaiting: false,
            resize: false,
        }
    }

    pub fn reset(&mut self) {
        self.awaiting = false;
        self.resize = false;
    }

    /// Handles a key normalized as lowercase `mod+code` (e.g. `ctrl+b`, `shift+n`, `left`).
    /// Cancels local modes immediately when an IME owns composition.
    pub fn handle(&mut self, key: &str, composing: bool) -> PrefixResult {
        if composing {
            self.reset();
            return PrefixResult::default();
        }
        let key = normalize_key(key);

        if self.resize {
            let (_, code) = split_key(&key);
            if code == "esc"
                || code == "enter"
                || self
                    .bindings
                    .actions
                    .get(&format!("prefix+{key}"))
                    .map(String::as_str)
                    == Some("resize_mode")
                || self.bindings.actions.get(&key).map(String::as_str) == Some("resize_mode")
            {
                self.reset();
                return PrefixResult {
                    consumed: true,
                    ..Default::default()
                };
            }
            let action = match code {
                "h" | "left" => "resize_left",
                "j" | "down" => "resize_down",
                "k" | "up" => "resize_up",
                "l" | "right" => "resize_right",
                _ => "",
            };
            return PrefixResult {
                consumed: true,
                action: action.to_owned(),
                ..Default::default()
            };
        }

        if self.awaiting {
            self.awaiting = false;
            if key == self.bindings.prefix {
                return PrefixResult {
                    consumed: true,
                    send: literal_key(&key),
                    ..Default::default()
                };
            }
            let (_, code) = split_key(&key);
            if code == "esc" {
                return PrefixResult {
                    consumed: true,
                    ..Default::default()
                };
            }
            let chord = format!("prefix+{key}");
            let action = self
                .bindings
                .actions
                .get(&chord)
                .cloned()
                .unwrap_or_default();
            let index = self.bindings.indices.get(&chord).copied().unwrap_or(0);
            self.resize = action == "resize_mode";
            return PrefixResult {
                consumed: true,
                action,
                index,
                send: Vec::new(),
            };
        }

        if key == self.bindings.prefix {
            self.awaiting = true;
            return PrefixResult {
                consumed: true,
                ..Default::default()
            };
        }

        if let Some(action) = self.bindings.actions.get(&key) {
            self.resize = action == "resize_mode";
            return PrefixResult {
                consumed: true,
                action: action.clone(),
                index: self.bindings.indices.get(&key).copied().unwrap_or(0),
                send: Vec::new(),
            };
        }

        if key == "ctrl+b" {
            return PrefixResult {
                consumed: true,
                send: vec![2, 2],
                ..Default::default()
            };
        }

        PrefixResult::default()
    }
}

/// Normalizes modifier aliases and casing into canonical `mod+code` order (`ctrl+alt+shift+cmd+code`).
#[must_use]
pub fn normalize_key(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    let parts: Vec<&str> = trimmed
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return String::new();
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut cmd = false;
    for &part in &parts[..parts.len() - 1] {
        match part {
            "ctrl" | "control" => ctrl = true,
            "alt" | "opt" | "option" | "meta" => alt = true,
            "shift" => shift = true,
            "cmd" | "super" | "command" | "win" => cmd = true,
            _ => {}
        }
    }
    let code = parts[parts.len() - 1];
    let mut out = Vec::new();
    if ctrl {
        out.push("ctrl");
    }
    if alt {
        out.push("alt");
    }
    if shift {
        out.push("shift");
    }
    if cmd {
        out.push("cmd");
    }
    out.push(code);
    out.join("+")
}

fn split_key(normalized: &str) -> ([bool; 4], &str) {
    let mut mods = [false; 4]; // ctrl, alt, shift, cmd
    let mut parts = normalized.rsplitn(2, '+');
    let code = parts.next().unwrap_or("");
    if let Some(prefix) = parts.next() {
        for part in prefix.split('+') {
            match part {
                "ctrl" => mods[0] = true,
                "alt" => mods[1] = true,
                "shift" => mods[2] = true,
                "cmd" => mods[3] = true,
                _ => {}
            }
        }
    }
    (mods, code)
}

/// Encodes a literal prefix key for transmission over the core attach stream.
/// Doubling `0x02` preserves Ctrl+B because attach control uses `0x02` as its sentinel.
#[must_use]
pub fn literal_key(key: &str) -> Vec<u8> {
    let normalized = normalize_key(key);
    if normalized.is_empty() || normalized.starts_with("prefix+") {
        return Vec::new();
    }
    let ([ctrl, alt, shift, cmd], code) = split_key(&normalized);
    let modifier = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl) + 8 * u8::from(cmd);

    let out = match code {
        "up" | "down" | "right" | "left" | "home" | "end" => {
            let final_ch = match code {
                "up" => 'A',
                "down" => 'B',
                "right" => 'C',
                "left" => 'D',
                "home" => 'H',
                _ => 'F',
            };
            if modifier == 1 {
                format!("\x1b[{final_ch}")
            } else {
                format!("\x1b[1;{modifier}{final_ch}")
            }
        }
        "insert" | "delete" | "pageup" | "pagedown" | "f5" | "f6" | "f7" | "f8" | "f9" | "f10"
        | "f11" | "f12" => {
            let number = match code {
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
                _ => 24,
            };
            if modifier == 1 {
                format!("\x1b[{number}~")
            } else {
                format!("\x1b[{number};{modifier}~")
            }
        }
        "f1" | "f2" | "f3" | "f4" => {
            let final_ch = match code {
                "f1" => 'P',
                "f2" => 'Q',
                "f3" => 'R',
                _ => 'S',
            };
            if modifier == 1 {
                format!("\x1bO{final_ch}")
            } else {
                format!("\x1b[1;{modifier}{final_ch}")
            }
        }
        _ => {
            let ch = match code {
                "enter" => '\r',
                "esc" => '\x1b',
                "tab" => '\t',
                "backspace" => '\x7f',
                "space" => ' ',
                other => {
                    let mut chars = other.chars();
                    let Some(c) = chars.next() else {
                        return Vec::new();
                    };
                    if chars.next().is_some() {
                        return Vec::new();
                    }
                    c
                }
            };
            let enhanced = cmd
                || (ctrl && shift)
                || (matches!(code, "enter" | "tab" | "esc") && ctrl)
                || (matches!(code, "enter" | "backspace" | "esc") && shift);
            if enhanced {
                format!("\x1b[{};{}u", ch as u32, modifier)
            } else if code == "tab" && shift {
                if alt {
                    "\x1b\x1b[Z".to_owned()
                } else {
                    "\x1b[Z".to_owned()
                }
            } else {
                let mut text = if shift {
                    ch.to_ascii_uppercase().to_string()
                } else {
                    ch.to_string()
                };
                let mut encoded_modifiers = false;
                if ctrl {
                    if code == "backspace" {
                        text = "\x08".to_owned();
                    } else {
                        let upper = ch.to_ascii_uppercase();
                        if ('@'..='_').contains(&upper) {
                            let b = (upper as u8) & 31;
                            text = String::from(b as char);
                        } else if upper == ' ' || upper == '2' {
                            text = "\x00".to_owned();
                        } else if ('3'..='7').contains(&upper) {
                            let b = (upper as u8) - b'3' + 27;
                            text = String::from(b as char);
                        } else if upper == '8' || upper == '?' {
                            text = "\x7f".to_owned();
                        } else {
                            text = format!("\x1b[{};{}u", ch as u32, modifier);
                            encoded_modifiers = true;
                        }
                    }
                }
                if alt && !encoded_modifiers {
                    text.insert(0, '\x1b');
                }
                text
            }
        }
    };

    let mut escaped = Vec::with_capacity(out.len());
    for byte in out.into_bytes() {
        escaped.push(byte);
        if byte == 0x02 {
            escaped.push(0x02);
        }
    }
    escaped
}

/// Platform direct application shortcuts (Cmd+ on macOS, Ctrl+Shift+/Alt on Linux/Windows).
#[must_use]
pub fn direct_keys_for_platform(platform: &str) -> BTreeMap<&'static str, &'static str> {
    let mut keys = BTreeMap::new();
    if platform == "macos" || platform == "darwin" {
        for (action, accel) in [
            ("new_tab", "Cmd+T"),
            ("close_pane", "Cmd+W"),
            ("split_vertical", "Cmd+D"),
            ("split_horizontal", "Cmd+Shift+D"),
            ("previous_tab", "Cmd+Shift+["),
            ("next_tab", "Cmd+Shift+]"),
            ("cycle_pane_previous", "Cmd+["),
            ("cycle_pane_next", "Cmd+]"),
            ("focus_pane_left", "Cmd+Alt+Left"),
            ("focus_pane_right", "Cmd+Alt+Right"),
            ("focus_pane_up", "Cmd+Alt+Up"),
            ("focus_pane_down", "Cmd+Alt+Down"),
            ("zoom_in", "Cmd+="),
            ("zoom_out", "Cmd+-"),
            ("zoom_reset", "Cmd+0"),
            ("toggle_sidebar", "Cmd+B"),
            ("attention", "Cmd+J"),
            ("find", "Cmd+F"),
            ("find_next", "Cmd+G"),
            ("find_previous", "Cmd+Shift+G"),
            ("clear_pane", "Cmd+K"),
            ("zen", "Ctrl+Cmd+Z"),
            ("settings", "Cmd+,"),
            ("goto", "Cmd+P"),
        ] {
            keys.insert(action, accel);
        }
        return keys;
    }

    for (action, accel) in [
        ("new_tab", "Ctrl+Shift+T"),
        ("close_pane", "Ctrl+Shift+W"),
        ("split_vertical", "Ctrl+Shift+D"),
        ("split_horizontal", "Ctrl+Alt+D"),
        ("previous_tab", "Ctrl+PageUp"),
        ("next_tab", "Ctrl+PageDown"),
        ("cycle_pane_previous", "Ctrl+Shift+["),
        ("cycle_pane_next", "Ctrl+Shift+]"),
        ("focus_pane_left", "Ctrl+Alt+Left"),
        ("focus_pane_right", "Ctrl+Alt+Right"),
        ("focus_pane_up", "Ctrl+Alt+Up"),
        ("focus_pane_down", "Ctrl+Alt+Down"),
        ("zoom_in", "Ctrl+Shift+="),
        ("zoom_out", "Ctrl+Shift+-"),
        ("zoom_reset", "Ctrl+Shift+0"),
        ("toggle_sidebar", "Ctrl+Shift+B"),
        ("attention", "Ctrl+Shift+J"),
        ("find", "Ctrl+Shift+F"),
        ("find_next", "Ctrl+Shift+G"),
        ("find_previous", "Ctrl+Alt+G"),
        ("clear_pane", "Ctrl+Shift+K"),
        ("zen", "Ctrl+Shift+Z"),
        ("settings", "Ctrl+Shift+,"),
        ("goto", "Ctrl+Shift+P"),
    ] {
        keys.insert(action, accel);
    }
    if platform == "windows" {
        keys.insert("split_horizontal", "Ctrl+Shift+E");
        keys.insert("cycle_pane_previous", "Ctrl+Shift+PageUp");
        keys.insert("cycle_pane_next", "Ctrl+Shift+PageDown");
        keys.insert("focus_pane_left", "Ctrl+Shift+Left");
        keys.insert("focus_pane_right", "Ctrl+Shift+Right");
        keys.insert("focus_pane_up", "Ctrl+Shift+Up");
        keys.insert("focus_pane_down", "Ctrl+Shift+Down");
        keys.insert("find_previous", "Ctrl+Shift+H");
    }
    keys
}

/// Native accelerator string for switching to tab `1..=9`.
#[must_use]
pub fn tab_number_accelerator(platform: &str, n: usize) -> Option<String> {
    if !(1..=9).contains(&n) {
        return None;
    }
    let prefix = match platform {
        "macos" | "darwin" => "Cmd+",
        "windows" => "Ctrl+Shift+",
        _ => "Ctrl+Alt+",
    };
    Some(format!("{prefix}{n}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_chord_and_double_escape() {
        let mut machine = PrefixMachine::default();
        let first = machine.handle("ctrl+b", false);
        assert!(first.consumed);
        assert!(first.action.is_empty());
        assert!(machine.awaiting);

        let second = machine.handle("z", false);
        assert!(second.consumed);
        assert_eq!(second.action, "zoom");
        assert!(!machine.awaiting);

        assert!(machine.handle("ctrl+b", false).consumed);
        let passthrough = machine.handle("ctrl+b", false);
        assert!(passthrough.consumed);
        assert_eq!(passthrough.send, vec![2, 2]);
        assert!(!machine.awaiting);
    }

    #[test]
    fn composing_cancels_prefix_and_resize_mode() {
        let mut machine = PrefixMachine::default();
        machine.handle("ctrl+b", false);
        machine.handle("r", false);
        assert!(machine.resize);

        let arrow = machine.handle("left", false);
        assert_eq!(arrow.action, "resize_left");
        assert!(machine.resize);

        let composed = machine.handle("a", true);
        assert!(!composed.consumed);
        assert!(!machine.awaiting);
        assert!(!machine.resize);
    }

    #[test]
    fn switch_tab_indices_are_zero_based() {
        let mut machine = PrefixMachine::default();
        machine.handle("ctrl+b", false);
        let third = machine.handle("3", false);
        assert!(third.consumed);
        assert_eq!(third.action, "switch_tab");
        assert_eq!(third.index, 2);
    }

    #[test]
    fn direct_keys_avoid_altgr_on_windows() {
        let win = direct_keys_for_platform("windows");
        assert_eq!(win.get("split_horizontal"), Some(&"Ctrl+Shift+E"));
        for (_, accel) in win {
            assert!(
                !accel.contains("Ctrl+Alt+"),
                "{accel} uses Ctrl+Alt on Windows"
            );
        }
        let mac = direct_keys_for_platform("macos");
        assert_eq!(mac.get("new_tab"), Some(&"Cmd+T"));
        assert_eq!(tab_number_accelerator("macos", 9).as_deref(), Some("Cmd+9"));
        assert_eq!(tab_number_accelerator("macos", 10), None);
    }

    #[test]
    fn official_herdr_prefix_bindings_resolve() {
        let mut machine = PrefixMachine::default();
        for (chord, expected) in [
            ("v", "split_vertical"),
            ("-", "split_horizontal"),
            ("minus", "split_horizontal"),
            ("b", "toggle_sidebar"),
            ("shift+h", "swap_pane_left"),
            ("shift+j", "swap_pane_down"),
            ("shift+k", "swap_pane_up"),
            ("shift+l", "swap_pane_right"),
            ("shift+left", "swap_pane_left"),
            ("shift+down", "swap_pane_down"),
            ("shift+up", "swap_pane_up"),
            ("shift+right", "swap_pane_right"),
        ] {
            assert!(machine.handle("ctrl+b", false).consumed);
            let res = machine.handle(chord, false);
            assert!(res.consumed, "{chord} should be consumed");
            assert_eq!(res.action, expected, "{chord} resolved unexpectedly");
        }
    }
}
