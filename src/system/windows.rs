//! What Windows does differently from macOS and Linux.

use std::{
    io::{self, Read},
    os::windows::{
        io::{AsRawHandle, RawHandle},
        process::CommandExt,
    },
    process::{ChildStdout, Command},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Instant,
};

use windows_sys::Win32::System::{
    Console::{CONSOLE_SCREEN_BUFFER_INFO, GetConsoleMode, GetConsoleScreenBufferInfo},
    SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW},
    Threading::CREATE_NO_WINDOW,
};

use super::{CommandError, WindowSize, native::MAX_OUTPUT_BYTES};

/// Users have a security identifier here, and no number.
pub(super) const fn user_id() -> Option<u32> {
    None
}

pub(super) fn host_name() -> Option<String> {
    let mut buffer = [0u16; 256];
    let mut length = 256;
    // SAFETY: the pointer and length describe `buffer`, which outlives the call.
    let result = unsafe {
        GetComputerNameExW(
            ComputerNameDnsHostname,
            buffer.as_mut_ptr(),
            &raw mut length,
        )
    };
    let name = buffer.get(..usize::try_from(length).ok()?)?;
    (result != 0).then(|| String::from_utf16_lossy(name))
}

/// Only an output knows its size. If both lead to files, the console of the input does.
pub(super) fn window_size() -> Option<WindowSize> {
    window_size_of(io::stdout().as_raw_handle())
        .or_else(|| window_size_of(io::stderr().as_raw_handle()))
        .or_else(|| {
            // Not `is_terminal`: it is also true for a pipe of mintty, and then the
            // console of this program is a hidden one with another size.
            if !is_console(io::stdin().as_raw_handle()) {
                return None;
            }
            let console = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open("CONOUT$");
            window_size_of(console.ok()?.as_raw_handle())
        })
}

fn is_console(handle: RawHandle) -> bool {
    let mut mode = 0;
    // SAFETY: a wrong handle gives an error, and `mode` outlives the call.
    unsafe { GetConsoleMode(handle, &raw mut mode) != 0 }
}

/// The visible part, and not the buffer with everything that scrolled away.
fn window_size_of(handle: RawHandle) -> Option<WindowSize> {
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: a wrong handle gives an error, and `info` outlives the call.
    if unsafe { GetConsoleScreenBufferInfo(handle, &raw mut info) } == 0 {
        return None;
    }
    let window = info.srWindow;
    let cells = |first: i16, last: i16| u16::try_from(i32::from(last) - i32::from(first) + 1).ok();
    Some(WindowSize {
        columns: cells(window.Left, window.Right)?,
        rows: cells(window.Top, window.Bottom)?,
        // The console knows the size of its font, but ConPTY makes one up.
        pixel_width: 0,
        pixel_height: 0,
    })
}

/// Without this, a program that has no console itself would show one for a moment.
pub(super) fn hide_window(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Everything a program prints, if its output ends before the deadline.
///
/// Reading from a pipe can't have a time limit here, so another thread reads. It ends
/// with the program, which is stopped after the deadline.
pub(super) fn read_all(pipe: ChildStdout, deadline: Instant) -> Result<Vec<u8>, CommandError> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let limit = MAX_OUTPUT_BYTES as u64 + 1;
        let result = pipe.take(limit).read_to_end(&mut output).map(|_| output);
        // Nobody listens any more after the deadline.
        let _ = sender.send(result);
    });
    let remaining = deadline.saturating_duration_since(Instant::now());
    match receiver.recv_timeout(remaining) {
        Ok(Ok(output)) if output.len() <= MAX_OUTPUT_BYTES => Ok(output),
        Err(RecvTimeoutError::Timeout) => Err(CommandError::TimedOut),
        _ => Err(CommandError::Failed),
    }
}
