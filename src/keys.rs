//! Keys as the config stores them, for both panels: the modifier
//! choices, the label shown for a key code, and the code of a printable
//! key. On Linux the codes are evdev keycodes
//! (<linux/input-event-codes.h>); the daemon reads them back.

/// One entry in the modifier dropdown. Codes are platform-specific:
/// Win32 VK on Windows, Linux evdev keycodes on Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModifierChoice {
    pub code: Option<u16>,
    pub label: &'static str,
}

impl std::fmt::Display for ModifierChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label)
    }
}

#[cfg(unix)]
pub const MODIFIER_CHOICES: &[ModifierChoice] = &[
    ModifierChoice {
        code: None,
        label: "None",
    },
    ModifierChoice {
        code: Some(42),
        label: "Shift",
    }, // KEY_LEFTSHIFT
    ModifierChoice {
        code: Some(29),
        label: "Ctrl",
    }, // KEY_LEFTCTRL
    ModifierChoice {
        code: Some(56),
        label: "Alt",
    }, // KEY_LEFTALT
    ModifierChoice {
        code: Some(125),
        label: "Super",
    }, // KEY_LEFTMETA
];

/// QWERTY-position evdev codes for printable keys. Mirrors the prior egui
/// mapping (scancode order, not alphabetical).
#[cfg(unix)]
pub fn char_to_evdev(s: &str) -> Option<u16> {
    let c = s.chars().next()?.to_ascii_lowercase();
    Some(match c {
        'q' => 16,
        'w' => 17,
        'e' => 18,
        'r' => 19,
        't' => 20,
        'y' => 21,
        'u' => 22,
        'i' => 23,
        'o' => 24,
        'p' => 25,
        'a' => 30,
        's' => 31,
        'd' => 32,
        'f' => 33,
        'g' => 34,
        'h' => 35,
        'j' => 36,
        'k' => 37,
        'l' => 38,
        'z' => 44,
        'x' => 45,
        'c' => 46,
        'v' => 47,
        'b' => 48,
        'n' => 49,
        'm' => 50,
        '1' => 2,
        '2' => 3,
        '3' => 4,
        '4' => 5,
        '5' => 6,
        '6' => 7,
        '7' => 8,
        '8' => 9,
        '9' => 10,
        '0' => 11,
        '`' => 41,
        '-' => 12,
        '=' => 13,
        '[' => 26,
        ']' => 27,
        '\\' => 43,
        ';' => 39,
        '\'' => 40,
        ',' => 51,
        '.' => 52,
        '/' => 53,
        _ => return None,
    })
}

/// Human label for a Linux evdev keycode. Codes from
/// <linux/input-event-codes.h>.
#[cfg(unix)]
pub fn code_to_label(code: u16) -> String {
    match code {
        59 => "F1".into(),
        60 => "F2".into(),
        61 => "F3".into(),
        62 => "F4".into(),
        63 => "F5".into(),
        64 => "F6".into(),
        65 => "F7".into(),
        66 => "F8".into(),
        67 => "F9".into(),
        68 => "F10".into(),
        87 => "F11".into(),
        88 => "F12".into(),
        183 => "F13".into(),
        184 => "F14".into(),
        185 => "F15".into(),
        186 => "F16".into(),
        187 => "F17".into(),
        188 => "F18".into(),
        189 => "F19".into(),
        190 => "F20".into(),
        191 => "F21".into(),
        192 => "F22".into(),
        193 => "F23".into(),
        194 => "F24".into(),
        15 => "Tab".into(),
        57 => "Space".into(),
        28 => "Enter".into(),
        14 => "Backspace".into(),
        1 => "Escape".into(),
        110 => "Insert".into(),
        111 => "Delete".into(),
        102 => "Home".into(),
        107 => "End".into(),
        104 => "PageUp".into(),
        109 => "PageDown".into(),
        103 => "Up".into(),
        108 => "Down".into(),
        105 => "Left".into(),
        106 => "Right".into(),
        42 | 54 => "Shift".into(),
        29 | 97 => "Ctrl".into(),
        56 | 100 => "Alt".into(),
        16 => "Q".into(),
        17 => "W".into(),
        18 => "E".into(),
        19 => "R".into(),
        20 => "T".into(),
        21 => "Y".into(),
        22 => "U".into(),
        23 => "I".into(),
        24 => "O".into(),
        25 => "P".into(),
        30 => "A".into(),
        31 => "S".into(),
        32 => "D".into(),
        33 => "F".into(),
        34 => "G".into(),
        35 => "H".into(),
        36 => "J".into(),
        37 => "K".into(),
        38 => "L".into(),
        44 => "Z".into(),
        45 => "X".into(),
        46 => "C".into(),
        47 => "V".into(),
        48 => "B".into(),
        49 => "N".into(),
        50 => "M".into(),
        2 => "1".into(),
        3 => "2".into(),
        4 => "3".into(),
        5 => "4".into(),
        6 => "5".into(),
        7 => "6".into(),
        8 => "7".into(),
        9 => "8".into(),
        10 => "9".into(),
        11 => "0".into(),
        41 => "`".into(),
        12 => "-".into(),
        13 => "=".into(),
        26 => "[".into(),
        27 => "]".into(),
        43 => "\\".into(),
        39 => ";".into(),
        40 => "'".into(),
        51 => ",".into(),
        52 => ".".into(),
        53 => "/".into(),
        other => format!("KEY {}", other),
    }
}
