//! Who answers a program on Windows: the terminal, ConPTY, or nobody?
//!
//!     windows-answers ask REPORT                       asks the terminal it runs in
//!     windows-answers show silent|marked LOG COMMAND   is the terminal behind ConPTY
//!
//! With `silent`, every answer that `ask` reports comes from ConPTY. With `marked`, the
//! answers of the terminal have values that nobody else uses.

#[cfg(windows)]
mod ask;
#[cfg(windows)]
mod show;

#[cfg(windows)]
fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["ask", report] => ask::run(report),
        ["show", "silent", log, ref command @ ..] => show::run(log, command, false),
        ["show", "marked", log, ref command @ ..] => show::run(log, command, true),
        _ => {
            eprintln!("see the first lines of src/main.rs");
            std::process::exit(2);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("this is about Windows");
}

/// The questions of detty, and some that Windows programs ask.
#[cfg(windows)]
const QUESTIONS: &[(&str, &str)] = &[
    ("name", "\x1b[>0q"),
    (
        "kitty graphics",
        "\x1b_Gi=4207,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\",
    ),
    ("kitty placeholders", "\x1b_Ga=q,i=4208,e=T,U=1\x1b\\"),
    ("kitty keyboard", "\x1b[?u"),
    ("cell size", "\x1b[16t"),
    ("synchronized output", "\x1b[?2026$p"),
    ("true color RGB", "\x1bP+q524742\x1b\\"),
    ("true color Tc", "\x1bP+q5463\x1b\\"),
    ("attributes DA1", "\x1b[c"),
    ("attributes DA2", "\x1b[>c"),
    ("attributes DA3", "\x1b[=c"),
    ("window in pixels", "\x1b[14t"),
    ("cursor position", "\x1b[6n"),
    ("background color", "\x1b]11;?\x1b\\"),
];

/// What programs draw with. Only the log of `show` tells whether it reaches the terminal.
#[cfg(windows)]
const DRAWINGS: &[(&str, &str)] = &[
    ("kitty image", "\x1b_Ga=T,f=24,s=1,v=1,i=1;AAAA\x1b\\"),
    ("sixel image", "\x1bPq#0;2;0;0;0#0~~\x1b\\"),
    (
        "iterm2 image",
        "\x1b]1337;File=inline=1;width=1;height=1:R0lGODlhAQABAAAAACwAAAAAAQABAAA=\x07",
    ),
    ("clipboard", "\x1b]52;c;eA==\x1b\\"),
    (
        "link",
        "\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\",
    ),
    ("24-bit color", "\x1b[38;2;12;34;56mcolor\x1b[m"),
    ("curly underline", "\x1b[4:3mcurly\x1b[m"),
    ("synchronized", "\x1b[?2026hsync\x1b[?2026l"),
    ("keyboard on and off", "\x1b[>1u\x1b[<u"),
];

/// Text that shows control characters.
#[cfg(windows)]
fn visible(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .map(|c| match c {
            '\x1b' => "\\e".into(),
            c if c.is_control() => format!("\\x{:02x}", u32::from(c)),
            c => c.to_string(),
        })
        .collect()
}
