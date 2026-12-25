//! Asks one question after the other, and reports what comes back.

use std::{
    fmt::Write as _,
    fs::OpenOptions,
    io::{self, IsTerminal},
    os::windows::io::{AsRawHandle, RawHandle},
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    Storage::FileSystem::{GetFileType, WriteFile},
    System::{
        Console::{
            CONSOLE_FONT_INFOEX, CONSOLE_SCREEN_BUFFER_INFO, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT,
            ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
            ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetConsoleScreenBufferInfo,
            GetCurrentConsoleFontEx, INPUT_RECORD, KEY_EVENT, ReadConsoleInputW, SetConsoleMode,
        },
        Threading::WaitForSingleObject,
    },
};

use crate::{DRAWINGS, QUESTIONS, visible};

const PATIENCE: Duration = Duration::from_millis(700);

/// Variables that name a terminal or a connection. Only whether the last two are set,
/// because they have addresses.
const VARIABLES: &[&str] = &[
    "TERM",
    "COLORTERM",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "MSYSTEM",
    "MSYS",
    "SHELL",
    "TERMINAL_EMULATOR",
];
const ONLY_IF_SET: &[&str] = &[
    "WT_SESSION",
    "WT_PROFILE_ID",
    "SSH_CONNECTION",
    "SSH_CLIENT",
    "SSH_TTY",
];

fn mode(handle: RawHandle) -> Option<u32> {
    let mut mode = 0;
    // SAFETY: a wrong handle gives an error, and `mode` outlives the call.
    (unsafe { GetConsoleMode(handle, &raw mut mode) } != 0).then_some(mode)
}

fn describe(name: &str, handle: RawHandle, is_terminal: bool) -> String {
    // SAFETY: a wrong handle gives the type 0.
    let kind = match unsafe { GetFileType(handle) } {
        1 => "a file",
        2 => "a character device",
        3 => "a pipe",
        _ => "of an unknown type",
    };
    let mut size = CONSOLE_SCREEN_BUFFER_INFO::default();
    let mut font = CONSOLE_FONT_INFOEX {
        cbSize: size_of::<CONSOLE_FONT_INFOEX>() as u32,
        ..Default::default()
    };
    // SAFETY: a wrong handle gives an error, and both structures outlive the calls.
    let (has_size, has_font) = unsafe {
        (
            GetConsoleScreenBufferInfo(handle, &raw mut size) != 0,
            GetCurrentConsoleFontEx(handle, 0, &raw mut font) != 0,
        )
    };
    let window = size.srWindow;
    format!(
        "{name}: {kind}, console mode {:x?}, Rust's is_terminal {is_terminal}, window {:?}, font {:?}\n",
        mode(handle),
        has_size.then(|| (
            window.Right - window.Left + 1,
            window.Bottom - window.Top + 1
        )),
        has_font.then_some((font.dwFontSize.X, font.dwFontSize.Y)),
    )
}

/// Everything that arrives as key events until nothing has come for a while.
fn read(input: RawHandle, patience: Duration) -> (Vec<u8>, Option<Duration>, usize) {
    let start = Instant::now();
    let (mut units, mut first, mut others) = (Vec::new(), None, 0);
    let mut deadline = start + patience;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        // SAFETY: `input` is an open console.
        let waited = unsafe { WaitForSingleObject(input, left.as_millis() as u32) };
        if waited != WAIT_OBJECT_0 || left.is_zero() {
            break;
        }
        let mut records = [INPUT_RECORD::default(); 128];
        let mut count = 0;
        // SAFETY: the pointer and length describe `records`.
        if unsafe { ReadConsoleInputW(input, records.as_mut_ptr(), 128, &raw mut count) } == 0 {
            break;
        }
        for record in &records[..count as usize] {
            if u32::from(record.EventType) != KEY_EVENT {
                others += 1;
                continue;
            }
            // SAFETY: the type says that this is a key event, and both fields are numbers.
            let (key, unit) = unsafe {
                (
                    record.Event.KeyEvent,
                    record.Event.KeyEvent.uChar.UnicodeChar,
                )
            };
            if key.bKeyDown != 0 && unit != 0 {
                first.get_or_insert_with(|| start.elapsed());
                units.push(unit);
                deadline = Instant::now() + Duration::from_millis(150);
            }
        }
    }
    (String::from_utf16_lossy(&units).into_bytes(), first, others)
}

fn write(output: RawHandle, text: &str) -> bool {
    let mut written = 0;
    // SAFETY: the pointer and length describe `text`.
    unsafe {
        WriteFile(
            output,
            text.as_ptr(),
            text.len() as u32,
            &raw mut written,
            std::ptr::null_mut(),
        ) != 0
    }
}

pub fn run(path: &str) {
    let mut report = String::new();
    for name in VARIABLES {
        if let Ok(value) = std::env::var(name) {
            _ = writeln!(report, "{name}={}", visible(value.as_bytes()));
        }
    }
    for name in ONLY_IF_SET {
        if std::env::var_os(name).is_some() {
            _ = writeln!(report, "{name} is set");
        }
    }
    let (stdin, stdout, stderr) = (io::stdin(), io::stdout(), io::stderr());
    report += &describe("stdin", stdin.as_raw_handle(), stdin.is_terminal());
    report += &describe("stdout", stdout.as_raw_handle(), stdout.is_terminal());
    report += &describe("stderr", stderr.as_raw_handle(), stderr.is_terminal());
    let open = |name| OpenOptions::new().read(true).write(true).open(name);
    match (open("CONIN$"), open("CONOUT$")) {
        (Ok(input), Ok(output)) => {
            report += &describe("CONIN$", input.as_raw_handle(), input.is_terminal());
            report += &describe("CONOUT$", output.as_raw_handle(), output.is_terminal());
            ask(input.as_raw_handle(), output.as_raw_handle(), &mut report);
        }
        (input, output) => {
            _ = writeln!(report, "no console: {:?} {:?}", input.err(), output.err());
        }
    }
    std::fs::write(path, report + "end\n").expect("a report");
}

fn ask(input: RawHandle, output: RawHandle, report: &mut String) {
    let (Some(input_mode), Some(output_mode)) = (mode(input), mode(output)) else {
        *report += "CONIN$ and CONOUT$ aren't consoles\n";
        return;
    };
    let raw = input_mode & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT) | ENABLE_VIRTUAL_TERMINAL_INPUT;
    let with_sequences = output_mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
    // SAFETY: both are open consoles.
    let changed = unsafe {
        (
            SetConsoleMode(input, raw) != 0,
            SetConsoleMode(output, with_sequences) != 0,
        )
    };
    _ = writeln!(report, "sequences allowed (input, output): {changed:?}");

    let (early, _, others) = read(input, Duration::from_millis(300));
    _ = writeln!(
        report,
        "before any question: \"{}\", {others} other events",
        visible(&early)
    );
    for (number, (name, question)) in QUESTIONS.iter().enumerate() {
        write(output, &format!("<{number}>"));
        write(output, question);
        let (reply, after, others) = read(input, PATIENCE);
        _ = writeln!(
            report,
            "{number:>2} {name:<20} \"{}\" after {:?}, {others} other events",
            visible(&reply),
            after.map(|time| time.as_millis()),
        );
    }
    // All at once, as detty does, with the attributes last.
    let all: String = QUESTIONS[..9]
        .iter()
        .map(|(_, question)| *question)
        .collect();
    write(output, "<all>");
    write(output, &all);
    let (reply, after, _) = read(input, PATIENCE);
    _ = writeln!(
        report,
        "all at once: \"{}\" after {:?}",
        visible(&reply),
        after.map(|time| time.as_millis())
    );
    // The terminal types a word, an arrow and a letter outside of ASCII when it sees this.
    write(output, "<type>");
    let (typed, _, _) = read(input, Duration::from_millis(1500));
    _ = writeln!(report, "typed: \"{}\"", visible(&typed));
    for (name, drawing) in DRAWINGS {
        write(output, &format!("<{name}>"));
        write(output, drawing);
        // Long enough for ConPTY to draw what it has.
        let (reply, ..) = read(input, Duration::from_millis(200));
        if !reply.is_empty() {
            _ = writeln!(report, "{name}: \"{}\"", visible(&reply));
        }
    }
    // SAFETY: both are open consoles.
    unsafe {
        SetConsoleMode(input, input_mode);
        SetConsoleMode(output, output_mode);
    }
    let restored = (
        mode(input) == Some(input_mode),
        mode(output) == Some(output_mode),
    );
    _ = writeln!(report, "modes restored: {restored:?}");
}
