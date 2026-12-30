//! Windows hardware scan code helpers (layout-independent).
//! Standard scan codes are `0x00..=0x7F`; extended scan codes (arrows, etc.) use `0xE000 | code`.

pub const EXTENDED_FLAG: u16 = 0xE000;

/// Common scan codes used for defaults and presets.
#[allow(dead_code)]
pub const SC_ESC: u16 = 1;
pub const SC_BACKSPACE: u16 = 14;
#[allow(dead_code)]
pub const SC_TAB: u16 = 15;
#[allow(dead_code)]
pub const SC_Q: u16 = 16;
pub const SC_W: u16 = 17;
#[allow(dead_code)]
pub const SC_E: u16 = 18;
#[allow(dead_code)]
pub const SC_R: u16 = 19;
pub const SC_T: u16 = 20;
pub const SC_Y: u16 = 21;
pub const SC_ENTER: u16 = 28;
pub const SC_A: u16 = 30;
pub const SC_S: u16 = 31;
pub const SC_D: u16 = 32;
#[allow(dead_code)]
pub const SC_F: u16 = 33;
#[allow(dead_code)]
pub const SC_G: u16 = 34;
#[allow(dead_code)]
pub const SC_Z: u16 = 44;
#[allow(dead_code)]
pub const SC_X: u16 = 45;
#[allow(dead_code)]
pub const SC_C: u16 = 46;
#[allow(dead_code)]
pub const SC_V: u16 = 47;
#[allow(dead_code)]
pub const SC_B: u16 = 48;
#[allow(dead_code)]
pub const SC_SPACE: u16 = 57;
#[allow(dead_code)]
pub const SC_F8: u16 = 66;
#[allow(dead_code)]
pub const SC_F9: u16 = 67;
#[allow(dead_code)]
pub const SC_F10: u16 = 68;
pub const SC_UP: u16 = EXTENDED_FLAG | 0x48;
pub const SC_LEFT: u16 = EXTENDED_FLAG | 0x4B;
pub const SC_RIGHT: u16 = EXTENDED_FLAG | 0x4D;
pub const SC_DOWN: u16 = EXTENDED_FLAG | 0x50;

/// Bitmask for standard right-hand typing keys (scan codes 0..64):
/// Backspace (14), Y (21), U (22), I (23), O (24), P (25), [ (26), ] (27),
/// H (35), J (36), K (37), L (38), ; (39), ' (40),
/// N (49), M (50), , (51), . (52), / (53).
pub const RIGHT_HAND_MASK: u64 = (1 << 14)
    | (1 << 21)
    | (1 << 22)
    | (1 << 23)
    | (1 << 24)
    | (1 << 25)
    | (1 << 26)
    | (1 << 27)
    | (1 << 35)
    | (1 << 36)
    | (1 << 37)
    | (1 << 38)
    | (1 << 39)
    | (1 << 40)
    | (1 << 49)
    | (1 << 50)
    | (1 << 51)
    | (1 << 52)
    | (1 << 53);

/// Bitmask for general letter & punctuation keys used for typing-burst detection (scan codes 0..64).
pub const LETTER_PUNCT_MASK: u64 =
    // Top row: Q..=P, [, ]
    (1 << 16) | (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20) | (1 << 21) | (1 << 22) | (1 << 23) | (1 << 24) | (1 << 25) | (1 << 26) | (1 << 27)
    // Home row: A..=L, ;, '
    | (1 << 30) | (1 << 31) | (1 << 32) | (1 << 33) | (1 << 34) | (1 << 35) | (1 << 36) | (1 << 37) | (1 << 38) | (1 << 39) | (1 << 40)
    // Bottom row: Z..=M, ,, ., /
    | (1 << 44) | (1 << 45) | (1 << 46) | (1 << 47) | (1 << 48) | (1 << 49) | (1 << 50) | (1 << 51) | (1 << 52) | (1 << 53)
    // Backspace & Space
    | (1 << 14) | (1 << 57);

#[inline]
pub fn is_right_hand_key(sc: u16) -> bool {
    sc < 64 && (RIGHT_HAND_MASK & (1u64 << sc)) != 0
}

#[inline]
pub fn is_letter_or_punct(sc: u16) -> bool {
    sc < 64 && (LETTER_PUNCT_MASK & (1u64 << sc)) != 0
}

#[inline]
pub fn is_extended(sc: u16) -> bool {
    (sc & EXTENDED_FLAG) == EXTENDED_FLAG
}

#[inline]
pub fn base_code(sc: u16) -> u16 {
    sc & 0x00FF
}

/// Human-readable name for a hardware scan code.
pub fn scancode_name(sc: u16) -> String {
    let s = match sc {
        1 => "Esc",
        2 => "1",
        3 => "2",
        4 => "3",
        5 => "4",
        6 => "5",
        7 => "6",
        8 => "7",
        9 => "8",
        10 => "9",
        11 => "0",
        12 => "-",
        13 => "=",
        14 => "Backspace",
        15 => "Tab",
        16 => "Q",
        17 => "W",
        18 => "E",
        19 => "R",
        20 => "T",
        21 => "Y",
        22 => "U",
        23 => "I",
        24 => "O",
        25 => "P",
        26 => "[",
        27 => "]",
        28 => "Enter",
        29 => "LCtrl",
        30 => "A",
        31 => "S",
        32 => "D",
        33 => "F",
        34 => "G",
        35 => "H",
        36 => "J",
        37 => "K",
        38 => "L",
        39 => ";",
        40 => "'",
        41 => "`",
        42 => "LShift",
        43 => "\\",
        44 => "Z",
        45 => "X",
        46 => "C",
        47 => "V",
        48 => "B",
        49 => "N",
        50 => "M",
        51 => ",",
        52 => ".",
        53 => "/",
        54 => "RShift",
        56 => "LAlt",
        57 => "Space",
        58 => "CapsLock",
        59 => "F1",
        60 => "F2",
        61 => "F3",
        62 => "F4",
        63 => "F5",
        64 => "F6",
        65 => "F7",
        66 => "F8",
        67 => "F9",
        68 => "F10",
        87 => "F11",
        88 => "F12",
        SC_UP => "Up",
        SC_DOWN => "Down",
        SC_LEFT => "Left",
        SC_RIGHT => "Right",
        x if x == (EXTENDED_FLAG | 0x1C) => "NumEnter",
        x if x == (EXTENDED_FLAG | 0x1D) => "RCtrl",
        x if x == (EXTENDED_FLAG | 0x38) => "RAlt",
        x if x == (EXTENDED_FLAG | 0x47) => "Home",
        x if x == (EXTENDED_FLAG | 0x49) => "PgUp",
        x if x == (EXTENDED_FLAG | 0x4F) => "End",
        x if x == (EXTENDED_FLAG | 0x51) => "PgDn",
        x if x == (EXTENDED_FLAG | 0x52) => "Insert",
        x if x == (EXTENDED_FLAG | 0x53) => "Delete",
        _ => return format!("SC:{sc}"),
    };
    s.to_string()
}
