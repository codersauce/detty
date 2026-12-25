//! What macOS and Linux share, and Windows does differently.

use std::{
    io::{ErrorKind, Read},
    os::fd::AsRawFd,
    process::ChildStdout,
    time::Instant,
};

use super::{CommandError, WindowSize, native::MAX_OUTPUT_BYTES};

pub(super) fn user_id() -> Option<u32> {
    // SAFETY: this call has no arguments and can't fail.
    Some(unsafe { libc::getuid() })
}

pub(super) fn host_name() -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: the pointer and length describe `buffer`, which outlives the call.
    let result = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    (result == 0).then(|| text_until_nul(&buffer))
}

pub(super) fn window_size() -> Option<WindowSize> {
    [libc::STDOUT_FILENO, libc::STDERR_FILENO, libc::STDIN_FILENO]
        .into_iter()
        .find_map(window_size_of)
}

/// Asks the kernel, not the terminal: nothing is written.
fn window_size_of(descriptor: libc::c_int) -> Option<WindowSize> {
    let mut size = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ fills in one `winsize`, which `size` is.
    let result = unsafe { libc::ioctl(descriptor, libc::TIOCGWINSZ, &raw mut size) };
    (result == 0).then_some(WindowSize {
        columns: size.ws_col,
        rows: size.ws_row,
        pixel_width: size.ws_xpixel,
        pixel_height: size.ws_ypixel,
    })
}

/// Everything a program prints, if its output ends before the deadline.
pub(super) fn read_all(mut pipe: ChildStdout, deadline: Instant) -> Result<Vec<u8>, CommandError> {
    let mut output = Vec::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        wait_until_readable(pipe.as_raw_fd(), deadline)?;
        match pipe.read(&mut part) {
            Ok(0) => return Ok(output),
            Ok(length) => output.extend_from_slice(&part[..length]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err(CommandError::Failed),
        }
        if output.len() > MAX_OUTPUT_BYTES {
            return Err(CommandError::Failed);
        }
    }
}

fn wait_until_readable(descriptor: libc::c_int, deadline: Instant) -> Result<(), CommandError> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(CommandError::TimedOut);
        }
        let mut poll = libc::pollfd {
            fd: descriptor,
            events: libc::POLLIN,
            revents: 0,
        };
        // Rounded up, so that a short rest doesn't become a busy loop.
        let milliseconds = libc::c_int::try_from(remaining.as_millis() + 1).unwrap_or(1000);
        // SAFETY: `poll` is one valid entry, and the count says so.
        match unsafe { libc::poll(&raw mut poll, 1, milliseconds) } {
            0 => {}
            1.. => return Ok(()),
            _ if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted => {}
            _ => return Err(CommandError::Failed),
        }
    }
}

pub(super) fn text_until_nul(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}
