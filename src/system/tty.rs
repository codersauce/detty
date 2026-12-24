//! The conversation with the terminal: one write, then reading until the last
//! reply or the deadline.

use std::{
    fs::{File, OpenOptions},
    io::{self, ErrorKind},
    os::fd::{AsRawFd, RawFd},
    thread,
    time::{Duration, Instant},
};

use crate::probe::Probe;

const RETRY: Duration = Duration::from_millis(1);

/// The terminal, without echo and line editing for as long as this lives.
#[derive(Debug)]
pub(crate) struct Tty {
    input: RawFd,
    output: RawFd,
    /// The settings to put back, if they were changed.
    before: Option<libc::termios>,
    /// Keeps `/dev/tty` open, if it was needed.
    _controlling: Option<File>,
}

impl Tty {
    /// Uses the standard streams, or the controlling terminal if they lead to
    /// files. An error says why the terminal can't be asked.
    pub(crate) fn open() -> Result<Self, &'static str> {
        let is_terminal = |descriptor| {
            // SAFETY: `isatty` accepts any number.
            unsafe { libc::isatty(descriptor) == 1 }
        };
        let (input, output) = (
            is_terminal(libc::STDIN_FILENO),
            is_terminal(libc::STDOUT_FILENO),
        );
        let controlling = if input && output {
            None
        } else {
            let file = OpenOptions::new().read(true).write(true).open("/dev/tty");
            Some(file.map_err(|_| "this program has no terminal")?)
        };
        let other = controlling.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        let choose = |usable, standard| if usable { standard } else { other };
        Self::with(
            choose(input, libc::STDIN_FILENO),
            choose(output, libc::STDOUT_FILENO),
            controlling,
        )
    }

    fn with(input: RawFd, output: RawFd, controlling: Option<File>) -> Result<Self, &'static str> {
        // A program in the background would be stopped by changing the settings.
        // SAFETY: both calls only take a descriptor or nothing.
        let (foreground, own) = unsafe { (libc::tcgetpgrp(input), libc::getpgrp()) };
        if foreground > 0 && foreground != own {
            return Err("this program runs in the background");
        }
        // SAFETY: a `termios` of zeros is valid, and `tcgetattr` fills it in.
        let settings = unsafe {
            let mut settings: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(input, &raw mut settings) != 0 {
                return Err("the settings of the terminal can't be read");
            }
            settings
        };
        let mut tty = Self {
            input,
            output,
            before: None,
            _controlling: controlling,
        };
        // With line editing, replies would wait for the enter key, and echo would
        // show them. Everything else stays, also Ctrl+C.
        let line_editing = libc::ICANON | libc::ECHO;
        if settings.c_lflag & line_editing != 0 {
            let mut changed = settings;
            changed.c_lflag &= !line_editing;
            changed.c_cc[libc::VMIN] = 1;
            changed.c_cc[libc::VTIME] = 0;
            if !tty.apply(&changed) {
                return Err("the settings of the terminal can't be changed");
            }
            tty.before = Some(settings);
        }
        Ok(tty)
    }

    /// Never `TCSAFLUSH`, which discards what the user has typed.
    fn apply(&mut self, settings: &libc::termios) -> bool {
        // SAFETY: `settings` is a complete `termios`.
        unsafe { libc::tcsetattr(self.input, libc::TCSADRAIN, settings) == 0 }
    }

    /// Asks, and adds what was read and isn't a reply to `typed`, also if it fails
    /// later.
    pub(crate) fn converse(
        &self,
        probe: &mut Probe,
        limit: Duration,
        typed: &mut Vec<u8>,
    ) -> io::Result<()> {
        let deadline = Instant::now() + limit;
        self.write(&probe.questions(), deadline)?;
        let mut buffer = [0u8; 1024];
        while !probe.is_complete() && self.wait(deadline)? {
            // SAFETY: the pointer and length describe `buffer`.
            let length =
                unsafe { libc::read(self.input, buffer.as_mut_ptr().cast(), buffer.len()) };
            match usize::try_from(length) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(length) => typed.extend(probe.feed(&buffer[..length])),
                Err(_) => ignore_temporary(io::Error::last_os_error())?,
            }
        }
        Ok(())
    }

    fn write(&self, mut bytes: &[u8], deadline: Instant) -> io::Result<()> {
        while !bytes.is_empty() {
            // SAFETY: the pointer and length describe `bytes`.
            let length = unsafe { libc::write(self.output, bytes.as_ptr().cast(), bytes.len()) };
            match usize::try_from(length) {
                Ok(length) => bytes = &bytes[length..],
                Err(_) => {
                    ignore_temporary(io::Error::last_os_error())?;
                    if Instant::now() >= deadline {
                        return Err(ErrorKind::TimedOut.into());
                    }
                    thread::sleep(RETRY);
                }
            }
        }
        Ok(())
    }

    /// Waits for input. `select` and not `poll`, which macOS doesn't support for
    /// `/dev/tty`.
    fn wait(&self, deadline: Instant) -> io::Result<bool> {
        if usize::try_from(self.input).is_ok_and(|input| input >= libc::FD_SETSIZE) {
            return Err(ErrorKind::Unsupported.into());
        }
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(false);
            }
            let mut time = libc::timeval {
                // Both fit: at most an hour in one round, and below a million. The types
                // differ between systems, and their names are deprecated for musl.
                tv_sec: remaining.as_secs().min(3600) as _,
                // One more, so it is never zero.
                tv_usec: (remaining.subsec_micros().min(999_998) + 1) as _,
            };
            // SAFETY: the set is initialised, the descriptor is below FD_SETSIZE,
            // and all pointers are valid for the call.
            let ready = unsafe {
                let mut set: libc::fd_set = std::mem::zeroed();
                libc::FD_ZERO(&raw mut set);
                libc::FD_SET(self.input, &raw mut set);
                let none = std::ptr::null_mut();
                libc::select(self.input + 1, &raw mut set, none, none, &raw mut time)
            };
            match ready {
                0 => {}
                1.. => return Ok(true),
                _ => ignore_temporary(io::Error::last_os_error())?,
            }
        }
    }
}

impl Drop for Tty {
    fn drop(&mut self) {
        if let Some(before) = self.before.take() {
            self.apply(&before);
        }
    }
}

fn ignore_temporary(error: io::Error) -> io::Result<()> {
    match error.kind() {
        ErrorKind::Interrupted | ErrorKind::WouldBlock => Ok(()),
        _ => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        os::fd::FromRawFd,
    };

    use super::*;
    use crate::{Detector, Question, Reaction, system::FakeSystem};

    /// Both ends of a new pseudo-terminal: the terminal's and the program's.
    fn pty() -> (File, File) {
        let (mut terminal, mut program) = (0, 0);
        let none = std::ptr::null_mut();
        // SAFETY: both descriptors are written on success and owned by nobody else.
        unsafe {
            let result = libc::openpty(
                &raw mut terminal,
                &raw mut program,
                none,
                none.cast(),
                none.cast(),
            );
            assert_eq!(result, 0, "a pseudo-terminal");
            (File::from_raw_fd(terminal), File::from_raw_fd(program))
        }
    }

    fn settings(file: &File) -> libc::tcflag_t {
        // SAFETY: as in `Tty::with`.
        unsafe {
            let mut settings: libc::termios = std::mem::zeroed();
            assert_eq!(libc::tcgetattr(file.as_raw_fd(), &raw mut settings), 0);
            settings.c_lflag & (libc::ICANON | libc::ECHO)
        }
    }

    /// Lets the terminal write `reply` after it has read the last question.
    fn ask(typed_before: &[u8], reply: &'static [u8], limit: Duration) -> (crate::Asked, Duration) {
        let (mut terminal, program) = pty();
        let before = settings(&program);
        terminal.write_all(typed_before).expect("typing");
        let system = FakeSystem::linux().variable("TERM", "xterm-256color");
        let mut report = Detector::with_system(system).detect();
        let mut probe = Probe::new(&report);

        let mut other = terminal.try_clone().expect("the same terminal");
        let emulator = thread::spawn(move || {
            let mut seen = Vec::new();
            let mut byte = [0];
            while !seen.ends_with(b"\x1b[c") {
                other.read_exact(&mut byte).expect("the questions");
                seen.push(byte[0]);
            }
            other.write_all(reply).expect("a reply");
        });

        let start = Instant::now();
        let descriptor = program.as_raw_fd();
        let tty = Tty::with(descriptor, descriptor, None).expect("a terminal");
        let mut typed = Vec::new();
        tty.converse(&mut probe, limit, &mut typed)
            .expect("a conversation");
        drop(tty);
        let time = start.elapsed();
        emulator.join().expect("the emulator");
        assert_eq!(settings(&program), before, "the settings are put back");
        let mut asked = probe.finish(&mut report);
        typed.append(&mut asked.typed);
        asked.typed = typed;
        (asked, time)
    }

    #[test]
    fn a_terminal_that_answers_ends_the_wait() {
        let limit = Duration::from_secs(20);
        let (asked, time) = ask(b"", b"\x1b_Gi=4207;OK\x1b\\x\x1b[?62;4c", limit);
        assert_eq!(asked.reaction(Question::KittyGraphics), Reaction::Confirmed);
        assert_eq!(asked.outstanding, []);
        assert_eq!(asked.typed, b"x");
        assert!(time < limit);
    }

    #[test]
    fn a_silent_terminal_costs_the_limit_and_no_typed_byte() {
        let (asked, time) = ask(b"", b"ab\x1b[", Duration::from_millis(200));
        assert_eq!(asked.typed, b"ab\x1b[");
        assert_eq!(asked.outstanding.len(), 8);
        assert!(time >= Duration::from_millis(200));
    }

    #[test]
    fn a_terminal_that_goes_away_costs_no_typed_byte() {
        let (input, mut terminal) = io::pipe().expect("a pipe");
        terminal.write_all(b"ab").expect("typing");
        drop(terminal);
        let output = File::create("/dev/null").expect("an output");
        let tty = Tty {
            input: input.as_raw_fd(),
            output: output.as_raw_fd(),
            before: None,
            _controlling: None,
        };
        let system = FakeSystem::linux().variable("TERM", "xterm-256color");
        let mut probe = Probe::new(&Detector::with_system(system).detect());
        let mut typed = Vec::new();
        let result = tty.converse(&mut probe, Duration::from_secs(20), &mut typed);
        let failure = result.map_err(|error| error.kind());
        assert_eq!(failure, Err(ErrorKind::UnexpectedEof));
        assert_eq!(typed, b"ab");
    }

    #[test]
    fn what_was_typed_before_the_question_is_kept() {
        let (asked, _) = ask(b"early", b"\x1b[?62c", Duration::from_secs(20));
        assert_eq!(asked.typed, b"early");
    }
}
