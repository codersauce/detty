//! Separates replies of the terminal from everything else.
//!
//! Only exact shapes count as a reply. The rest is what the user typed or pasted,
//! and comes out unchanged and in order.

use crate::environment::plain_text;

/// Longer sequences aren't replies. Replies can be written by an attacker, so
/// nothing is collected without a limit.
const MAX_NUMBERS: usize = 128;
const MAX_TEXT: usize = 256;

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

/// The number of our image query, so that replies to other programs don't count.
pub(super) const IMAGE_ID: &str = "4207";
/// The number of the question about image features.
pub(super) const FEATURE_ID: &str = "4208";

/// `RGB` and `Tc` in hexadecimal, the names of the capability for 24-bit color.
pub(super) const TRUE_COLOR_NAMES: [&str; 2] = ["524742", "5463"];

/// A reply that was understood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Reply {
    /// The name and version in the terminal's own words (XTVERSION).
    Name(Option<String>),
    /// Whether the Kitty image query was accepted.
    KittyGraphics(bool),
    /// Whether Unicode placeholders are supported, or nothing if the terminal
    /// doesn't know the question.
    KittyPlaceholders(Option<bool>),
    /// The Kitty keyboard protocol is there.
    KittyKeyboard,
    /// Height and width of a cell in pixels.
    CellSize { width: u16, height: u16 },
    /// The window has a size in pixels. Only that it came matters.
    WindowSize,
    /// The state of mode 2026, as in DECRPM.
    SynchronizedOutput(u16),
    /// Whether the terminal has a capability for 24-bit color (XTGETTCAP).
    TrueColor(bool),
    /// The features in the primary device attributes (DA1).
    Attributes(Vec<u16>),
}

enum Shape {
    Reply(Reply, usize),
    /// Could still become a reply.
    Incomplete,
    /// Not a reply. This many bytes belong together.
    Other(usize),
}

#[derive(Debug, Default)]
pub(super) struct Scanner {
    pending: Vec<u8>,
    /// Where reads ended in `pending`.
    pending_ends: Vec<usize>,
    /// How many bytes were given back so far, and where reads ended between them.
    returned: usize,
    returned_ends: Vec<usize>,
    in_paste: bool,
}

impl Scanner {
    /// Takes bytes, adds replies to `replies`, and returns the rest.
    pub(super) fn feed(&mut self, bytes: &[u8], replies: &mut Vec<Reply>) -> Vec<u8> {
        self.pending.extend_from_slice(bytes);
        self.pending_ends.push(self.pending.len());
        let mut rest = Vec::new();
        let mut position = 0;
        while position < self.pending.len() {
            let ahead = &self.pending[position..];
            let length = match shape(ahead, self.in_paste) {
                Shape::Incomplete => break,
                Shape::Reply(reply, length) => {
                    replies.push(reply);
                    self.note_ends(position, length, 0);
                    position += length;
                    continue;
                }
                Shape::Other(length) => length,
            };
            match &ahead[..length] {
                PASTE_START => self.in_paste = true,
                PASTE_END => self.in_paste = false,
                _ => {}
            }
            rest.extend_from_slice(&ahead[..length]);
            self.note_ends(position, length, length);
            position += length;
        }
        self.pending.drain(..position);
        self.pending_ends.retain(|end| *end > position);
        for end in &mut self.pending_ends {
            *end -= position;
        }
        rest
    }

    /// Notes the reads that ended in this part of `pending`, of which `returned` bytes are
    /// given back: all of it, or nothing if it is a reply.
    fn note_ends(&mut self, start: usize, length: usize, returned: usize) {
        for end in &self.pending_ends {
            if (start + 1..=start + length).contains(end) {
                let end = self.returned + (end - start).min(returned);
                self.returned_ends.push(end);
            }
        }
        self.returned += returned;
    }

    /// The bytes that were held back because they could have become a reply.
    pub(super) fn finish(&mut self) -> Vec<u8> {
        self.note_ends(0, self.pending.len(), self.pending.len());
        self.pending_ends.clear();
        std::mem::take(&mut self.pending)
    }

    /// Where a read ended between two bytes that were given back, in order.
    pub(super) fn read_ends(&self) -> Vec<usize> {
        let mut ends = self.returned_ends.clone();
        ends.retain(|end| (1..self.returned).contains(end));
        ends.dedup();
        ends
    }
}

fn shape(bytes: &[u8], in_paste: bool) -> Shape {
    if bytes[0] != 0x1b {
        let end = bytes.iter().position(|byte| *byte == 0x1b);
        return Shape::Other(end.unwrap_or(bytes.len()));
    }
    // Pasted text can look like a reply, so only its end is searched.
    let marker = if in_paste { PASTE_END } else { PASTE_START };
    if bytes.starts_with(marker) {
        return Shape::Other(marker.len());
    }
    if marker.starts_with(bytes) {
        return Shape::Incomplete;
    }
    if in_paste {
        return Shape::Other(1);
    }
    match bytes[1] {
        b'[' => numbers(bytes),
        b'_' => text(bytes, b"G", images),
        b'P' => match bytes.get(2) {
            Some(b'1') => text(bytes, b"1+r", |names| true_color(names, true)),
            Some(b'0') => text(bytes, b"0+r", |names| true_color(names, false)),
            _ => text(bytes, b">|", |name| Some(Reply::Name(plain_text(name)))),
        },
        _ => Shape::Other(1),
    }
}

/// `ESC [`, numbers, and a final letter.
fn numbers(bytes: &[u8]) -> Shape {
    let is_number = |byte: &u8| byte.is_ascii_digit() || matches!(byte, b';' | b'?' | b'$');
    let length = bytes[2..].iter().take_while(|byte| is_number(byte)).count();
    if length > MAX_NUMBERS {
        return Shape::Other(1);
    }
    let Some(last) = bytes.get(2 + length) else {
        return Shape::Incomplete;
    };
    let parameters = std::str::from_utf8(&bytes[2..2 + length]).unwrap_or_default();
    match reply_with_numbers(parameters, *last) {
        Some(reply) => Shape::Reply(reply, length + 3),
        None => Shape::Other(1),
    }
}

fn reply_with_numbers(parameters: &str, last: u8) -> Option<Reply> {
    let list = |text: &str| -> Option<Vec<u16>> {
        text.split(';').map(|number| number.parse().ok()).collect()
    };
    match last {
        // kitty sends an empty number at the end: `?62;`.
        b'c' => {
            let numbers = parameters.strip_prefix('?')?.split(';');
            let numbers = numbers.filter(|number| !number.is_empty());
            let numbers: Result<Vec<u16>, _> = numbers.map(str::parse).collect();
            Some(Reply::Attributes(numbers.ok()?))
        }
        b'u' => {
            list(parameters.strip_prefix('?')?)?;
            Some(Reply::KittyKeyboard)
        }
        b'y' => match list(parameters.strip_prefix('?')?.strip_suffix('$')?)?[..] {
            [2026, state] => Some(Reply::SynchronizedOutput(state)),
            _ => None,
        },
        b't' => match list(parameters)?[..] {
            [6, height, width] => Some(Reply::CellSize { width, height }),
            [4, _, _] => Some(Reply::WindowSize),
            _ => None,
        },
        _ => None,
    }
}

/// Text between a start such as `ESC P` and the end `ESC \`.
fn text(bytes: &[u8], prefix: &[u8], read: impl Fn(&str) -> Option<Reply>) -> Shape {
    let body = &bytes[2..];
    if body.len() < prefix.len() && prefix.starts_with(body) {
        return Shape::Incomplete;
    }
    let Some(body) = body.strip_prefix(prefix) else {
        return Shape::Other(1);
    };
    let length = body
        .iter()
        .take_while(|byte| (b' '..=b'~').contains(*byte))
        .count();
    if length > MAX_TEXT {
        return Shape::Other(1);
    }
    let whole = 2 + prefix.len() + length + 2;
    match body[length..] {
        [] | [0x1b] => Shape::Incomplete,
        [0x1b, b'\\', ..] => {
            let content = std::str::from_utf8(&body[..length]).unwrap_or_default();
            read(content).map_or(Shape::Other(1), |reply| Shape::Reply(reply, whole))
        }
        _ => Shape::Other(1),
    }
}

/// Names in hexadecimal, some with `=` and a value. A refusal can be empty.
fn true_color(names: &str, known: bool) -> Option<Reply> {
    let is_hex = |byte: u8| byte.is_ascii_hexdigit() || matches!(byte, b';' | b'=');
    let is_ours = TRUE_COLOR_NAMES.iter().any(|name| names.contains(name));
    (names.bytes().all(is_hex) && (is_ours || !known)).then_some(Reply::TrueColor(known))
}

/// `i=ID;OK`, or an error in place of `OK`. The reply about features repeats those
/// that are supported: `i=ID,e=T,U=1;OK`.
fn images(content: &str) -> Option<Reply> {
    let (keys, message) = content.split_once(';')?;
    let has = |wanted: &str| keys.split(',').any(|key| key == wanted);
    if has(&format!("i={IMAGE_ID}")) {
        return Some(Reply::KittyGraphics(message == "OK"));
    }
    has(&format!("i={FEATURE_ID}"))
        .then(|| Reply::KittyPlaceholders((message == "OK" && has("e=T")).then(|| has("U=1"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTS: [&[u8]; 6] = [
        b"\x1bP>|kitty(0.45.0)\x1b\\",
        b"\x1b_Gi=4207;OK\x1b\\",
        b"\x1b[?0u",
        b"\x1b[6;20;10t",
        b"\x1b[?2026;2$y",
        b"\x1b[?62;4c",
    ];

    fn all_replies() -> Vec<Reply> {
        vec![
            Reply::Name(Some("kitty(0.45.0)".into())),
            Reply::KittyGraphics(true),
            Reply::KittyKeyboard,
            Reply::CellSize {
                width: 10,
                height: 20,
            },
            Reply::SynchronizedOutput(2),
            Reply::Attributes(vec![62, 4]),
        ]
    }

    /// Feeds the parts and returns the replies and everything else.
    fn scan(parts: &[&[u8]]) -> (Vec<Reply>, Vec<u8>) {
        let mut scanner = Scanner::default();
        let mut replies = Vec::new();
        let mut rest = Vec::new();
        for part in parts {
            rest.extend(scanner.feed(part, &mut replies));
        }
        rest.extend(scanner.finish());
        (replies, rest)
    }

    #[test]
    fn the_end_of_a_read_is_kept_between_typed_bytes() {
        const NONE: [usize; 0] = [];
        let ends = |parts: &[&[u8]]| {
            let mut scanner = Scanner::default();
            for part in parts {
                scanner.feed(part, &mut Vec::new());
            }
            scanner.finish();
            scanner.read_ends()
        };
        // Esc and then a colon, or Alt and a colon. Esc could become a reply.
        assert_eq!(ends(&[b"\x1b", b":"]), [1]);
        assert_eq!(ends(&[b"\x1b:"]), NONE);
        // Held back over several reads, and until the end.
        assert_eq!(ends(&[b"a\x1b", b"[", b"?1", b"x"]), [2, 3, 5]);
        assert_eq!(ends(&[b"ab", b"\x1b", b"["]), [2, 3]);
        // A reply doesn't count, wherever the reads end.
        assert_eq!(ends(&[b"a\x1b[?0u", b"b"]), [1]);
        assert_eq!(ends(&[b"a\x1b[?", b"0ub"]), [1]);
        assert_eq!(ends(&[b"\x1b[?0u", b"ab", b"\x1b[?0u"]), NONE);
        assert_eq!(ends(&[b"a", b"", b"b"]), [1]);
        assert_eq!(ends(&[]), NONE);
        // Without replies, every read ends where it ended.
        let typed = b"ab\x1b[A\x1b[1;2R\x1bP\x1b[97;5u";
        for first in 1..typed.len() {
            for second in first + 1..typed.len() {
                let parts = [&typed[..first], &typed[first..second], &typed[second..]];
                assert_eq!(ends(&parts), [first, second]);
            }
        }
    }

    #[test]
    fn replies_split_at_any_byte_are_read() {
        let replies = PARTS.concat();
        for split in 0..=replies.len() {
            let (first, second) = replies.split_at(split);
            assert_eq!(scan(&[first, second]), (all_replies(), vec![]), "{split}");
        }
        let single: Vec<&[u8]> = replies.chunks(1).collect();
        assert_eq!(scan(&single), (all_replies(), vec![]));
    }

    #[test]
    fn typed_bytes_between_replies_come_out_in_order() {
        // Letters, arrow, page down, F3 with shift, Alt+P, a Kitty key, and "é".
        let typed: &[&[u8]] = &[
            b"ab",
            b"\x1b[A",
            b"\x1b[6~",
            b"\x1b[1;2R",
            b"\x1bP",
            b"\x1b[97;5u",
            "é".as_bytes(),
        ];
        let mut mixed = Vec::new();
        for (key, reply) in typed.iter().zip(PARTS) {
            mixed.extend_from_slice(key);
            mixed.extend_from_slice(reply);
        }
        mixed.extend_from_slice(typed[6]);
        for split in 0..=mixed.len() {
            let (first, second) = mixed.split_at(split);
            assert_eq!(scan(&[first, second]), (all_replies(), typed.concat()));
        }
    }

    #[test]
    fn an_incomplete_end_comes_back_as_it_is() {
        for end in [
            &b"\x1b"[..],
            b"\x1b[",
            b"\x1b[?62;",
            b"\x1bP>|kit",
            b"x\xc3",
        ] {
            assert_eq!(scan(&[end]), (vec![], end.to_vec()));
        }
    }

    #[test]
    fn pasted_text_is_never_a_reply() {
        let replies = PARTS.concat();
        let paste = [PASTE_START, &replies, PASTE_END].concat();
        for split in 0..=paste.len() {
            let (first, second) = paste.split_at(split);
            assert_eq!(scan(&[first, second]), (vec![], paste.clone()));
        }
        assert_eq!(scan(&[&paste, &replies]), (all_replies(), paste));
    }

    #[test]
    fn almost_replies_pass_through() {
        let too_long = [&b"\x1bP>|"[..], &[b'x'; 300], b"\x1b\\"].concat();
        for bytes in [
            &b"\x1b_Gi=31;OK\x1b\\"[..],
            b"\x1b[?2027;2$y",
            b"\x1b[8;40;100t",
            b"\x1b[?62;99999c",
            b"\x1b[62;4c",
            b"\x1bP>|a\nb\x1b\\",
            &too_long,
        ] {
            assert_eq!(scan(&[bytes]), (vec![], bytes.to_vec()));
        }
    }

    #[test]
    fn an_empty_number_in_the_last_reply_is_accepted() {
        for (reply, numbers) in [(&b"\x1b[?62;c"[..], vec![62]), (b"\x1b[?6c", vec![6])] {
            assert_eq!(scan(&[reply]), (vec![Reply::Attributes(numbers)], vec![]));
        }
    }

    #[test]
    fn color_replies_with_and_without_a_value_are_read() {
        for (reply, known) in [
            (&b"\x1bP1+r524742=382F382F38\x1b\\"[..], true),
            (b"\x1bP1+r5463\x1b\\", true),
            (b"\x1bP0+r524742\x1b\\", false),
            (b"\x1bP0+r\x1b\\", false),
        ] {
            assert_eq!(scan(&[reply]), (vec![Reply::TrueColor(known)], vec![]));
        }
        let other = b"\x1bP1+r544E=6B\x1b\\";
        assert_eq!(scan(&[other]), (vec![], other.to_vec()));
    }

    #[test]
    fn the_reply_about_features_repeats_what_is_supported() {
        for (reply, supported) in [
            (&b"\x1b_Gi=4208,U=1,e=T;OK\x1b\\"[..], Some(true)),
            (b"\x1b_Gi=4208,e=T;OK\x1b\\", Some(false)),
            // Older terminals take it for an image without data.
            (b"\x1b_Gi=4208;OK\x1b\\", None),
            (b"\x1b_Gi=4208;ENODATA:nothing\x1b\\", None),
        ] {
            assert_eq!(
                scan(&[reply]),
                (vec![Reply::KittyPlaceholders(supported)], vec![])
            );
        }
    }

    #[test]
    fn a_refusal_is_not_silence() {
        let reply = b"\x1b_Gi=4207;ENOTSUPPORTED:no\x1b\\";
        assert_eq!(scan(&[reply]).0, [Reply::KittyGraphics(false)]);
    }
}
