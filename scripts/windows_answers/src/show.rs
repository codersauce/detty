//! A terminal without a window: what a program writes arrives here through ConPTY.

use std::{
    ffi::c_void,
    fs::File,
    io::{Read, Write},
    os::windows::io::FromRawHandle,
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON},
        Pipes::CreatePipe,
        Threading::{
            CreateProcessW, EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
            STARTUPINFOEXW, STARTUPINFOW, TerminateProcess, UpdateProcThreadAttribute,
            WaitForSingleObject,
        },
    },
};

use crate::visible;

const LIMIT_MS: u32 = 60_000;

/// Answers with values that neither ConPTY nor a real terminal would give.
const ANSWERS: &[(&str, &str)] = &[
    ("\x1b[>0q", "\x1bP>|Marked 9.9\x1b\\"),
    ("\x1b[>q", "\x1bP>|Marked 9.9\x1b\\"),
    (
        "\x1b_Gi=4207,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\",
        "\x1b_Gi=4207;OK\x1b\\",
    ),
    (
        "\x1b_Ga=q,i=4208,e=T,U=1\x1b\\",
        "\x1b_Gi=4208,e=T,U=1;OK\x1b\\",
    ),
    ("\x1b[?u", "\x1b[?9u"),
    ("\x1b[16t", "\x1b[6;39;19t"),
    ("\x1b[?2026$p", "\x1b[?2026;2$y"),
    ("\x1bP+q524742\x1b\\", "\x1bP1+r524742=39\x1b\\"),
    ("\x1bP+q5463\x1b\\", "\x1bP1+r5463\x1b\\"),
    ("\x1b[c", "\x1b[?64;4;52;99c"),
    ("\x1b[0c", "\x1b[?64;4;52;99c"),
    ("\x1b[>c", "\x1b[>99;99;9c"),
    ("\x1b[=c", "\x1bP!|99999999\x1b\\"),
    ("\x1b[14t", "\x1b[4;999;999t"),
    ("\x1b[6n", "\x1b[9;9R"),
    ("\x1b]11;?\x1b\\", "\x1b]11;rgb:9999/9999/9999\x1b\\"),
    ("<type>", "word\x1b[A\u{e9}"),
];

fn pipe() -> (HANDLE, HANDLE) {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: both handles are written on success.
    let result = unsafe { CreatePipe(&raw mut read, &raw mut write, null(), 0) };
    assert_ne!(result, 0, "a pipe");
    (read, write)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn run(log: &str, command: &[&str], marked: bool) {
    let (console_input, keyboard) = pipe();
    let (screen, console_output) = pipe();
    let mut console: HPCON = 0;
    // SAFETY: the handles are open; the console makes its own copies.
    let result = unsafe {
        let size = COORD { X: 87, Y: 29 };
        let result = CreatePseudoConsole(size, console_input, console_output, 0, &raw mut console);
        CloseHandle(console_input);
        CloseHandle(console_output);
        result
    };
    assert_eq!(result, 0, "a pseudoconsole");
    // SAFETY: nobody else owns these two.
    let (mut screen, mut keyboard) = unsafe {
        (
            File::from_raw_handle(screen),
            File::from_raw_handle(keyboard),
        )
    };

    let start = Instant::now();
    let seen = Arc::new(Mutex::new(String::new()));
    let writer = Arc::clone(&seen);
    let reader = thread::spawn(move || {
        let mut part = [0; 4096];
        let mut rest: Vec<u8> = Vec::new();
        while let Ok(length @ 1..) = screen.read(&mut part) {
            let line = format!(
                "{:>6} ms \"{}\"\n",
                start.elapsed().as_millis(),
                visible(&part[..length])
            );
            writer.lock().expect("the log").push_str(&line);
            if !marked {
                continue;
            }
            rest.extend_from_slice(&part[..length]);
            // The earliest question first, until none is complete.
            while let Some((at, length, answer)) = ANSWERS
                .iter()
                .filter_map(|(question, answer)| {
                    let found = rest
                        .windows(question.len())
                        .position(|part| part == question.as_bytes());
                    found.map(|at| (at, question.len(), *answer))
                })
                .min_by_key(|(at, ..)| *at)
            {
                rest.drain(..at + length);
                if keyboard.write_all(answer.as_bytes()).is_err() {
                    return;
                }
            }
        }
        drop(keyboard);
    });

    let code = start_and_wait(console, &command.join(" "));
    // What is still on its way to the screen.
    thread::sleep(Duration::from_millis(500));
    // SAFETY: closed once. This also ends the output, and so the reader.
    unsafe { ClosePseudoConsole(console) };
    let ended = reader.join().is_ok();
    let seen = seen.lock().expect("the log");
    std::fs::write(log, format!("{seen}{code}, reader ended {ended}\n")).expect("a log");
}

fn start_and_wait(console: HPCON, command: &str) -> &'static str {
    let mut size = 0;
    let mut command = wide(command);
    let mut process = PROCESS_INFORMATION::default();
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
                cb: size_of::<STARTUPINFOEXW>() as u32,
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
        if created == 0 {
            return "the command didn't start";
        }
        let waited = WaitForSingleObject(process.hProcess, LIMIT_MS);
        if waited != 0 {
            TerminateProcess(process.hProcess, 1);
        }
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
        if waited == 0 {
            "the command ended"
        } else {
            "the command hung and was stopped"
        }
    }
}
