//! The conversation with the terminal on Windows, through the console.
//!
//! The promises are those of `tty`: the modes are put back, also after an error, and
//! nothing that was typed gets lost.

use std::{
    fs::{File, OpenOptions},
    io::{self, ErrorKind, IsTerminal},
    os::windows::io::{AsRawHandle, RawHandle},
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        Console::{
            CONSOLE_FONT_INFOEX, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_OUTPUT,
            ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
            GetCurrentConsoleFontEx, INPUT_RECORD, KEY_EVENT, ReadConsoleInputW, SetConsoleMode,
            WriteConsoleA, WriteConsoleInputW,
        },
        Threading::WaitForSingleObject,
    },
    UI::Input::KeyboardAndMouse::VK_MENU,
};

use super::keys::Key;
use crate::probe::Probe;

/// The console, without echo and line editing for as long as this lives.
#[derive(Debug)]
pub(crate) struct Tty {
    input: RawHandle,
    output: RawHandle,
    /// The modes to put back, each with its console.
    before: Vec<(RawHandle, u32)>,
    /// Keep the console open, if a stream leads to a file.
    _opened: [Option<File>; 2],
}

impl Tty {
    /// Uses the standard streams, or the console for one that leads to a file. An error
    /// says why the terminal can't be asked.
    pub(crate) fn open() -> Result<Self, &'static str> {
        let (stdin, stdout) = (io::stdin(), io::stdout());
        let input = mode(stdin.as_raw_handle()).is_some();
        let output = mode(stdout.as_raw_handle()).is_some();
        // Git Bash can give pipes to a program, and a hidden console, too. That one
        // answers, but it isn't the terminal. So the console alone proves nothing.
        if !input && !output {
            return Err(if stdin.is_terminal() || stdout.is_terminal() {
                "this terminal gives programs a pipe instead of a console"
            } else {
                "this program has no terminal"
            });
        }
        let open = |usable: bool, name: &str| {
            if usable {
                return Ok(None);
            }
            let file = OpenOptions::new().read(true).write(true).open(name);
            file.map(Some).map_err(|_| "the console can't be opened")
        };
        let opened = [open(input, "CONIN$")?, open(output, "CONOUT$")?];
        let handle = |file: &Option<File>, standard| {
            file.as_ref().map_or(standard, AsRawHandle::as_raw_handle)
        };
        let mut tty = Self {
            input: handle(&opened[0], stdin.as_raw_handle()),
            output: handle(&opened[1], stdout.as_raw_handle()),
            before: Vec::new(),
            _opened: opened,
        };
        // Consoles before Windows 10 would show the questions as text.
        tty.change(tty.output, |mode| {
            mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING
        })
        .ok_or("this console doesn't understand the questions")?;
        // With line editing, replies would wait for the enter key, and echo would show
        // them. Everything else stays, also Ctrl+C.
        tty.change(tty.input, |mode| {
            mode & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT) | ENABLE_VIRTUAL_TERMINAL_INPUT
        })
        .ok_or("the settings of the terminal can't be changed")?;
        Ok(tty)
    }

    fn change(&mut self, console: RawHandle, change: impl FnOnce(u32) -> u32) -> Option<()> {
        let before = mode(console)?;
        let wanted = change(before);
        if wanted != before {
            if !set_mode(console, wanted) {
                return None;
            }
            self.before.push((console, before));
        }
        Some(())
    }

    /// Asks, and adds what was read and isn't a reply to `typed`, also if it fails
    /// later.
    pub(crate) fn converse(
        &self,
        probe: &mut Probe,
        limit: Duration,
        typed: &mut Vec<u8>,
    ) -> io::Result<()> {
        let mut events = Events::default();
        let result = self.exchange(probe, limit, typed, &mut events);
        typed.extend(probe.feed(&events.finish()));
        self.put_back(&events.others);
        result
    }

    fn exchange(
        &self,
        probe: &mut Probe,
        limit: Duration,
        typed: &mut Vec<u8>,
        events: &mut Events,
    ) -> io::Result<()> {
        let deadline = Instant::now() + limit;
        if self.is_window() {
            probe.console_is_terminal();
        }
        self.write(&probe.questions())?;
        while !probe.is_complete() && self.wait(deadline)? {
            for part in events.take(&self.read()?) {
                typed.extend(probe.feed(&part));
            }
        }
        Ok(())
    }

    /// Whether the console is a window itself. As ConPTY it has a font without a width.
    fn is_window(&self) -> bool {
        let mut font = CONSOLE_FONT_INFOEX {
            cbSize: size_of::<CONSOLE_FONT_INFOEX>() as u32,
            ..Default::default()
        };
        // SAFETY: the structure has its size, as it must, and outlives the call.
        let result = unsafe { GetCurrentConsoleFontEx(self.output, 0, &raw mut font) };
        result != 0 && font.dwFontSize.X > 0
    }

    /// The questions are ASCII, so the code page of the console doesn't matter.
    fn write(&self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
            let mut written = 0;
            // SAFETY: the pointer and length describe `bytes`.
            let result = unsafe {
                WriteConsoleA(
                    self.output,
                    bytes.as_ptr(),
                    length,
                    &raw mut written,
                    std::ptr::null(),
                )
            };
            if result == 0 {
                return Err(io::Error::last_os_error());
            }
            if written == 0 {
                return Err(ErrorKind::WriteZero.into());
            }
            bytes = &bytes[written as usize..];
        }
        Ok(())
    }

    fn wait(&self, deadline: Instant) -> io::Result<bool> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(false);
            }
            // Rounded up, so that a short rest doesn't become a busy loop, and at most
            // an hour in one round.
            let milliseconds = u32::try_from(remaining.as_millis() + 1).unwrap_or(u32::MAX);
            // SAFETY: `input` is an open console.
            match unsafe { WaitForSingleObject(self.input, milliseconds.min(3_600_000)) } {
                WAIT_OBJECT_0 => return Ok(true),
                WAIT_TIMEOUT => {}
                _ => return Err(io::Error::last_os_error()),
            }
        }
    }

    /// Events and not text: reading text would block if only the mouse has moved.
    fn read(&self) -> io::Result<Vec<INPUT_RECORD>> {
        let mut records = vec![INPUT_RECORD::default(); 256];
        let mut count = 0;
        // SAFETY: the pointer and length describe `records`.
        let result =
            unsafe { ReadConsoleInputW(self.input, records.as_mut_ptr(), 256, &raw mut count) };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        records.truncate(count as usize);
        Ok(records)
    }

    /// Gives events back that nobody has typed, such as a new window size.
    fn put_back(&self, records: &[INPUT_RECORD]) {
        let mut written = 0;
        let length = u32::try_from(records.len()).unwrap_or(0);
        if length > 0 {
            // SAFETY: the pointer and length describe `records`.
            unsafe {
                WriteConsoleInputW(self.input, records.as_ptr(), length, &raw mut written);
            }
        }
    }
}

impl Drop for Tty {
    fn drop(&mut self) {
        for (console, before) in self.before.drain(..).rev() {
            set_mode(console, before);
        }
    }
}

/// The mode, if this is a console.
fn mode(handle: RawHandle) -> Option<u32> {
    let mut mode = 0;
    // SAFETY: a wrong handle gives an error, and `mode` outlives the call.
    (unsafe { GetConsoleMode(handle, &raw mut mode) } != 0).then_some(mode)
}

fn set_mode(console: RawHandle, mode: u32) -> bool {
    // SAFETY: a wrong handle gives an error.
    unsafe { SetConsoleMode(console, mode) != 0 }
}

/// Turns key events into the bytes that a terminal elsewhere would send.
#[derive(Default)]
struct Events {
    /// Text that isn't complete: replies, and keys that the console has translated.
    text: Vec<u16>,
    /// What isn't a key.
    others: Vec<INPUT_RECORD>,
}

impl Events {
    /// The bytes in parts. Each key from before the console sent sequences is one, so that
    /// Esc and then a key doesn't look like Alt with that key.
    fn take(&mut self, records: &[INPUT_RECORD]) -> Vec<Vec<u8>> {
        let mut parts = Vec::new();
        for record in records {
            if u32::from(record.EventType) != KEY_EVENT {
                self.others.push(*record);
                continue;
            }
            // SAFETY: the type says that this is a key, and any number is a valid unit.
            let (event, unit) = unsafe {
                let event = record.Event.KeyEvent;
                (event, event.uChar.UnicodeChar)
            };
            let is_down = event.bKeyDown != 0;
            // A character that was typed as a number with Alt comes when Alt goes up.
            let is_by_number = !is_down && event.wVirtualKeyCode == VK_MENU;
            let is_half = (0xd800..0xe000).contains(&unit);
            let count = usize::from(event.wRepeatCount.max(1));
            if is_by_number || is_down && (event.wVirtualKeyCode == 0 || is_half) {
                if unit != 0 {
                    self.text.extend(std::iter::repeat_n(unit, count));
                }
            } else if is_down {
                let key = Key {
                    code: event.wVirtualKeyCode,
                    unit,
                    state: event.dwControlKeyState,
                };
                let sequence = key.sequence();
                if !sequence.is_empty() {
                    parts.push(self.complete_text());
                    let sequence = String::from_utf16_lossy(&sequence).into_bytes();
                    parts.extend(std::iter::repeat_n(sequence, count));
                }
            }
        }
        parts.push(self.complete_text());
        parts
    }

    /// The text, but not the first half of a character that needs two.
    fn complete_text(&mut self) -> Vec<u8> {
        let half = self.text.pop_if(|last| (0xd800..0xdc00).contains(last));
        let text = String::from_utf16_lossy(&self.text).into_bytes();
        self.text.clear();
        self.text.extend(half);
        text
    }

    /// Half a character that never got its other half.
    fn finish(&mut self) -> Vec<u8> {
        String::from_utf16_lossy(&std::mem::take(&mut self.text)).into_bytes()
    }
}
