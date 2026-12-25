//! Asks a terminal on Windows through a real ConPTY. The test is the terminal.
#![cfg(windows)]
#![allow(unsafe_code)]

use std::{
    ffi::c_void,
    fs::File,
    io::{Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};

use detty::{Detector, Question, Reaction, json, json::Privacy};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        Console::{
            COORD, ClosePseudoConsole, CreatePseudoConsole, GetConsoleMode, HPCON, INPUT_RECORD,
            INPUT_RECORD_0, KEY_EVENT, KEY_EVENT_RECORD, KEY_EVENT_RECORD_0, WriteConsoleInputW,
        },
        Pipes::CreatePipe,
        Threading::{
            CreateProcessW, EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
            STARTUPINFOEXW, STARTUPINFOW, TerminateProcess, UpdateProcThreadAttribute,
            WaitForSingleObject,
        },
    },
};

/// The last question that ConPTY passes on.
const LAST_QUESTION: &[u8] = b"\x1b[14t";
const LIMIT: Duration = Duration::from_secs(2);
const REPORT: &str = "DETTY_TEST_REPORT";
/// The name of the case in which keys were pressed before the question.
const EARLY: &str = "early-keys";

#[test]
fn the_terminal_behind_conpty_is_heard_and_keys_are_kept() {
    let answer =
        "\x1bP>|WezTerm 2024\x1b\\early\x1b[?0u\x1b[6;21;11t\u{e9}\u{1f600}\x1b[A\x1b[4;630;1210t";
    let (told, time) = ask("answers", answer);
    assert!(
        told.contains("typed \"early\u{e9}\u{1f600}\\u{1b}[A\""),
        "{told}"
    );
    assert!(
        told.contains("name Confirmed, keyboard Confirmed"),
        "{told}"
    );
    assert!(told.contains("outstanding []"), "{told}");
    assert!(told.contains("modes put back true"), "{told}");
    assert!(told.contains("WezTerm"), "{told}");
    assert!(told.contains("\"width\":11"), "{told}");
    assert!(time < LIMIT, "{time:?}");
}

#[test]
fn a_silent_terminal_behind_conpty_costs_the_limit_and_no_key() {
    let (told, time) = ask("silent", "typed");
    assert!(told.contains("typed \"typed\""), "{told}");
    assert!(told.contains("name Outstanding"), "{told}");
    assert!(told.contains("modes put back true"), "{told}");
    assert!(time >= LIMIT, "{time:?}");
}

/// These are in the queue as the console reports keys, without any sequence.
#[test]
fn keys_from_before_the_question_come_back_as_a_terminal_sends_them() {
    let (told, _) = ask(EARLY, "\x1b[?0ulate\x1b[4;630;1210t");
    let typed = r#"typed "\u{1b}[A\u{1b}[3;5~\u{1b}x\u{1b}[Z\u{7f}\u{1b}:é😀late""#;
    assert!(told.contains(typed), "{told}");
    // After the arrow, Ctrl+Delete, Alt+X, Shift+Tab, Backspace, and between Esc and `:`.
    assert!(told.contains("read ends [3, 9, 11, 14, 15, 16, "), "{told}");
    assert!(told.contains("keyboard Confirmed"), "{told}");
    assert!(told.contains("outstanding []"), "{told}");
}

/// What a program inside of ConPTY found, and how long asking took.
fn ask(name: &str, answer: &'static str) -> (String, Duration) {
    let report = std::env::temp_dir().join(format!("detty-{name}-{}.txt", std::process::id()));
    let test = std::env::current_exe().expect("this test");
    let command = format!(
        "\"{}\" --exact inside_of_conpty --ignored --nocapture",
        test.display()
    );
    // A shell sets the variable, because the tests run at the same time in one process.
    let command = format!(
        "cmd /D /S /C \"set {REPORT}={}&& {command}\"",
        report.display()
    );
    show(&command, answer);
    let told = std::fs::read_to_string(&report).expect("a report");
    std::fs::remove_file(&report).expect("the report can go");
    let (time, told) = told.split_once('\n').expect("the time first");
    (
        told.into(),
        Duration::from_millis(time.parse().expect("a time")),
    )
}

#[test]
#[ignore = "only runs inside of ConPTY, started by another test"]
fn inside_of_conpty() {
    let path = std::env::var_os(REPORT).expect("where to report");
    let modes = || {
        let mode = |handle| {
            let mut mode = 0;
            // SAFETY: a wrong handle gives an error, and `mode` outlives the call.
            unsafe { GetConsoleMode(handle, &raw mut mode) };
            mode
        };
        let (input, output) = (std::io::stdin(), std::io::stdout());
        (mode(input.as_raw_handle()), mode(output.as_raw_handle()))
    };
    if path.to_string_lossy().contains(EARLY) {
        press_keys();
    }
    let before = modes();
    let detector = Detector::new().ask_multiplexers(None);
    let mut report = detector.detect();
    let start = Instant::now();
    let asked = detector.ask_terminal(&mut report, LIMIT);
    let time = start.elapsed();
    let told = format!(
        "{}\ntyped {:?}\nread ends {:?}\nname {:?}, keyboard {:?}\noutstanding {:?}\nfailure {:?}\nmodes put back {}\n{}",
        time.as_millis(),
        String::from_utf8_lossy(&asked.typed),
        asked.read_ends,
        asked.reaction(Question::Name),
        asked.reaction(Question::KittyKeyboard),
        asked.outstanding,
        asked.failure,
        before == modes() && before != (0, 0),
        json::report(&report, Privacy::Hide),
    );
    assert_ne!(asked.reaction(Question::Name), Reaction::NotAsked);
    std::fs::write(path, told).expect("a report");
}

/// Puts keys into the queue of the console, as if somebody had typed while the program
/// started.
fn press_keys() {
    const CTRL: u32 = 0x8;
    const ALT: u32 = 0x2;
    const SHIFT: u32 = 0x10;
    const ENHANCED: u32 = 0x100;
    let mut keys = vec![
        (0x26, 0, ENHANCED),
        (0x2e, 0, ENHANCED | CTRL),
        (0x58, u16::from(b'x'), ALT),
        (0x10, 0, SHIFT),
        (0x09, 0x09, SHIFT),
        (0x08, 0x08, 0),
        (0x1b, 0x1b, 0),
        (0xbe, u16::from(b':'), SHIFT),
    ];
    // Text without a key, as an input method sends it.
    keys.extend("é😀".encode_utf16().map(|unit| (0xe7, unit, 0)));
    let records: Vec<INPUT_RECORD> = keys
        .iter()
        .flat_map(|(code, unit, state)| [(1, *code, *unit, *state), (0, *code, *unit, *state)])
        .map(|(is_down, code, unit, state)| INPUT_RECORD {
            EventType: KEY_EVENT as u16,
            Event: INPUT_RECORD_0 {
                KeyEvent: KEY_EVENT_RECORD {
                    bKeyDown: is_down,
                    wRepeatCount: 1,
                    wVirtualKeyCode: code,
                    wVirtualScanCode: 0,
                    uChar: KEY_EVENT_RECORD_0 { UnicodeChar: unit },
                    dwControlKeyState: state,
                },
            },
        })
        .collect();
    let mut written = 0;
    let length = u32::try_from(records.len()).expect("a few keys");
    // SAFETY: the pointer and length describe `records`, and the input is a console.
    let result = unsafe {
        WriteConsoleInputW(
            std::io::stdin().as_raw_handle(),
            records.as_ptr(),
            length,
            &raw mut written,
        )
    };
    assert!(
        result != 0 && written == length,
        "the keys are in the queue"
    );
}

fn pipe() -> (HANDLE, HANDLE) {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: both handles are written on success.
    let result = unsafe { CreatePipe(&raw mut read, &raw mut write, null(), 0) };
    assert_ne!(result, 0, "a pipe");
    (read, write)
}

/// Runs the command behind ConPTY, and writes `answer` after the last question.
fn show(command: &str, answer: &'static str) {
    let ((console_input, keyboard), (screen, console_output)) = (pipe(), pipe());
    let mut console: HPCON = 0;
    // SAFETY: the handles are open, and the console makes its own copies.
    let (mut screen, mut keyboard) = unsafe {
        let size = COORD { X: 110, Y: 30 };
        let result = CreatePseudoConsole(size, console_input, console_output, 0, &raw mut console);
        assert_eq!(result, 0, "a pseudoconsole");
        CloseHandle(console_input);
        CloseHandle(console_output);
        (
            File::from_raw_handle(screen),
            File::from_raw_handle(keyboard),
        )
    };
    let terminal = thread::spawn(move || {
        let (mut seen, mut part, mut answered) = (Vec::new(), [0; 4096], false);
        while let Ok(length @ 1..) = screen.read(&mut part) {
            seen.extend_from_slice(&part[..length]);
            let is_asked = |seen: &[u8]| {
                seen.windows(LAST_QUESTION.len())
                    .any(|part| part == LAST_QUESTION)
            };
            if !answered && is_asked(&seen) {
                keyboard.write_all(answer.as_bytes()).expect("an answer");
                answered = true;
            }
        }
    });
    run(console, command);
    // SAFETY: closed once. This ends the output, and so the terminal.
    unsafe { ClosePseudoConsole(console) };
    terminal.join().expect("the terminal");
}

fn run(console: HPCON, command: &str) {
    let mut command: Vec<u16> = command.encode_utf16().chain([0]).collect();
    let mut process = PROCESS_INFORMATION::default();
    let mut size = 0;
    // SAFETY: the list has the size that the first call gives, and it, the command and
    // both structures outlive the calls.
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut size);
        let mut list = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list: *mut c_void = list.as_mut_ptr().cast();
        assert_ne!(
            InitializeProcThreadAttributeList(list, 1, 0, &raw mut size),
            0
        );
        let updated = UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console as *const c_void,
            size_of::<HPCON>(),
            null_mut(),
            null(),
        );
        assert_ne!(updated, 0, "the attribute");
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: u32::try_from(size_of::<STARTUPINFOEXW>()).expect("a small structure"),
                // Without this, the program gets the streams of this one if they are files.
                dwFlags: STARTF_USESTDHANDLES,
                ..Default::default()
            },
            lpAttributeList: list,
        };
        let created = CreateProcessW(
            null(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT,
            null(),
            null(),
            &raw const startup.StartupInfo,
            &raw mut process,
        );
        assert_ne!(created, 0, "the command starts");
        let waited = WaitForSingleObject(process.hProcess, 30_000);
        if waited != 0 {
            TerminateProcess(process.hProcess, 1);
        }
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
        assert_eq!(waited, 0, "the command ends");
    }
}
