//! What a terminal elsewhere would send for a key that the Windows console reports.
//!
//! Once the console is told to send sequences (`ENABLE_VIRTUAL_TERMINAL_INPUT`), it does
//! this itself. Keys that were pressed before that are still in its queue as they were.

/// The modifiers that are down, as in `dwControlKeyState`.
const RIGHT_ALT: u32 = 0x1;
const LEFT_ALT: u32 = 0x2;
const RIGHT_CTRL: u32 = 0x4;
const LEFT_CTRL: u32 = 0x8;
const SHIFT: u32 = 0x10;
/// The key isn't on the number pad.
const ENHANCED: u32 = 0x100;

const BACKSPACE: u16 = 0x08;
const TAB: u16 = 0x09;
const SPACE: u16 = 0x20;
const PAGE_UP: u16 = 0x21;
const DELETE: u16 = 0x2e;

/// A key as the console reports it, pressed and not released.
#[derive(Clone, Copy)]
pub(super) struct Key {
    /// The virtual key code. It isn't 0, which marks text that is translated already.
    pub(super) code: u16,
    /// The character, in UTF-16, or 0 if the key has none.
    pub(super) unit: u16,
    /// The modifiers.
    pub(super) state: u32,
}

impl Key {
    /// What a terminal would send, in UTF-16. Empty for a key that sends nothing, such as
    /// Shift.
    pub(super) fn sequence(self) -> Vec<u16> {
        let is_down = |keys: u32| self.state & keys != 0;
        let (shift, alt) = (is_down(SHIFT), is_down(LEFT_ALT | RIGHT_ALT));
        let ctrl = is_down(LEFT_CTRL | RIGHT_CTRL);
        // Alt with the number pad writes a character by its number. It comes when Alt goes
        // up, and these keys are only its digits.
        if alt && !is_down(ENHANCED) && (PAGE_UP..=DELETE).contains(&self.code) {
            return Vec::new();
        }
        let modifiers = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
        if let Some(sequence) = without_character(self.code, modifiers) {
            return sequence.encode_utf16().collect();
        }
        let unit = match self.code {
            TAB if shift => return "\x1b[Z".encode_utf16().collect(),
            // Backspace is DEL in a terminal, and with Ctrl it is the other one.
            BACKSPACE => Some(if ctrl { 0x08 } else { 0x7f }),
            SPACE if ctrl => Some(0),
            _ if self.unit != 0 => Some(self.unit),
            // The console gives no character for Ctrl and Alt with a letter.
            letter @ 0x41..=0x5a if ctrl && alt => Some(letter - 0x40),
            _ => None,
        };
        let Some(unit) = unit else {
            return Vec::new();
        };
        // AltGr is Ctrl and Alt for the console, and the character already has it.
        let is_alt_gr = ctrl && alt && unit >= 0x20 && unit != 0x7f;
        if alt && !is_alt_gr {
            vec![0x1b, unit]
        } else {
            vec![unit]
        }
    }
}

/// The keys that only have a sequence. `modifiers` is 1 without any, as in xterm.
fn without_character(code: u16, modifiers: u8) -> Option<String> {
    // A letter, or a number and `~`. F1 to F4 have a short form of their own.
    let (number, last) = match code {
        0x21 => (5, '~'), // Page up
        0x22 => (6, '~'), // Page down
        0x23 => (1, 'F'), // End
        0x24 => (1, 'H'), // Home
        0x25 => (1, 'D'), // Left
        0x26 => (1, 'A'), // Up
        0x27 => (1, 'C'), // Right
        0x28 => (1, 'B'), // Down
        0x2d => (2, '~'), // Insert
        0x2e => (3, '~'), // Delete
        0x70 => (1, 'P'), // F1
        0x71 => (1, 'Q'),
        0x72 => (1, 'R'),
        0x73 => (1, 'S'),
        0x74 => (15, '~'), // F5
        0x75 => (17, '~'),
        0x76 => (18, '~'),
        0x77 => (19, '~'),
        0x78 => (20, '~'),
        0x79 => (21, '~'),
        0x7a => (23, '~'),
        0x7b => (24, '~'), // F12
        _ => return None,
    };
    Some(match (last, modifiers) {
        ('P'..='S', 1) => format!("\x1bO{last}"),
        ('~', 1) => format!("\x1b[{number}~"),
        (_, 1) => format!("\x1b[{last}"),
        _ => format!("\x1b[{number};{modifiers}{last}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(code: u16, unit: char, state: u32) -> String {
        let unit = u16::try_from(u32::from(unit)).expect("one unit");
        String::from_utf16(&Key { code, unit, state }.sequence()).expect("characters")
    }

    #[test]
    fn keys_without_a_character_send_their_sequence() {
        for (code, state, expected) in [
            (0x26, ENHANCED, "\x1b[A"),
            (0x25, ENHANCED | SHIFT, "\x1b[1;2D"),
            (0x27, ENHANCED | LEFT_CTRL, "\x1b[1;5C"),
            (0x24, ENHANCED, "\x1b[H"),
            (0x23, ENHANCED | LEFT_ALT, "\x1b[1;3F"),
            (0x2e, ENHANCED, "\x1b[3~"),
            (0x22, ENHANCED | SHIFT | RIGHT_CTRL, "\x1b[6;6~"),
            (0x70, 0, "\x1bOP"),
            (0x73, LEFT_ALT, "\x1b[1;3S"),
            (0x74, 0, "\x1b[15~"),
            (0x7b, SHIFT, "\x1b[24;2~"),
        ] {
            assert_eq!(sent(code, '\0', state), expected, "{code:#x} {state:#x}");
        }
    }

    #[test]
    fn keys_with_a_character_send_it_and_escape_for_alt() {
        for (code, unit, state, expected) in [
            (0x58, 'x', 0, "x"),
            (0x58, 'X', SHIFT, "X"),
            (0x58, 'x', LEFT_ALT, "\x1bx"),
            (0x58, '\x18', LEFT_CTRL, "\x18"),
            (0x58, '\0', LEFT_CTRL | LEFT_ALT, "\x1b\x18"),
            (0x1b, '\x1b', 0, "\x1b"),
            (0x0d, '\r', 0, "\r"),
            (0x09, '\t', 0, "\t"),
            (0x09, '\t', SHIFT, "\x1b[Z"),
            (0x08, '\x08', 0, "\x7f"),
            (0x08, '\x7f', LEFT_CTRL, "\x08"),
            (0x08, '\x08', LEFT_ALT, "\x1b\x7f"),
            (0x20, ' ', LEFT_CTRL, "\0"),
            (0xbb, 'é', 0, "é"),
            // AltGr with Q on a German keyboard.
            (0x51, '@', RIGHT_ALT | LEFT_CTRL, "@"),
        ] {
            assert_eq!(sent(code, unit, state), expected, "{code:#x} {state:#x}");
        }
    }

    #[test]
    fn modifiers_and_digits_of_a_character_code_send_nothing() {
        for (code, state) in [
            (0x10, SHIFT),
            (0x11, LEFT_CTRL),
            (0x12, LEFT_ALT),
            // Alt with 1 on the number pad, without and with Num Lock.
            (0x23, LEFT_ALT),
            (0x61, LEFT_ALT),
        ] {
            assert_eq!(sent(code, '\0', state), "", "{code:#x}");
        }
    }
}
