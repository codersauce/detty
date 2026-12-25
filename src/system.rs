//! Everything detection reads from the outside goes through [`System`], so a
//! test can describe a machine instead of depending on the one it runs on.

use std::{net::SocketAddr, time::Duration};

#[cfg(windows)]
#[allow(unsafe_code)]
mod console;
mod fake;
#[cfg(any(windows, test))]
mod keys;
#[allow(unsafe_code)]
mod native;
#[cfg(unix)]
#[allow(unsafe_code)]
mod tty;
#[cfg(unix)]
#[allow(unsafe_code)]
mod unix;
#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

#[cfg(windows)]
pub(crate) use console::Tty;
pub use fake::FakeSystem;
pub use native::RealSystem;
#[cfg(unix)]
pub(crate) use tty::Tty;

/// The operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Platform {
    /// Linux, also inside WSL.
    Linux,
    /// macOS.
    MacOs,
    /// Windows itself. A program in WSL runs on Linux.
    Windows,
    /// Something detty doesn't know yet.
    Other,
}

/// One entry of the process table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    /// The process ID.
    pub id: u32,
    /// The ID of its parent; 0 if there is none that we can see.
    pub parent: u32,
    /// The name the kernel reports. It may be cut off, and a program can change it.
    pub name: String,
    /// The path of the executable, if it can be read.
    pub executable: Option<String>,
}

/// One end of an open TCP connection. IPv4 addresses are never written as IPv6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpConnection {
    /// The address and port of this end.
    pub local: SocketAddr,
    /// The address and port of the other end.
    pub remote: SocketAddr,
}

/// Why a command gave no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandError {
    /// There is no such program.
    NotFound,
    /// It didn't finish in time and was stopped.
    TimedOut,
    /// It failed, or its output was too long.
    Failed,
}

/// The size of the terminal window, as the kernel knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowSize {
    /// Width in cells.
    pub columns: u16,
    /// Height in cells.
    pub rows: u16,
    /// Width in pixels; 0 if nobody told the kernel, or if tmux made it up.
    pub pixel_width: u16,
    /// Height in pixels; 0 in the same cases.
    pub pixel_height: u16,
}

mod sealed {
    /// Keeps [`System`](super::System) open for new methods.
    pub trait Sealed {}
}

/// Read access to the machine. Nothing here writes to the terminal.
///
/// Only [`RealSystem`] and [`FakeSystem`] implement it. Other crates can't, so that
/// a new method doesn't break them.
pub trait System: sealed::Sealed {
    /// The operating system.
    fn platform(&self) -> Platform;
    /// An environment variable of this process.
    fn variable(&self, name: &str) -> Option<String>;
    /// The ID of this process.
    fn process_id(&self) -> u32;
    /// An entry of the process table, if it exists and may be read.
    fn process(&self, id: u32) -> Option<Process>;
    /// An environment variable of another process, if it may be read.
    fn process_variable(&self, id: u32, name: &str) -> Option<String>;
    /// The command line of another process, with its name first.
    fn process_arguments(&self, id: u32) -> Option<Vec<String>>;
    /// All processes of the user that runs this program.
    fn own_processes(&self) -> Vec<Process>;
    /// The open TCP connections of a process. Empty if they can't be read.
    fn tcp_connections(&self, id: u32) -> Vec<TcpConnection>;
    /// The number of the user that runs this program. Windows has none.
    fn user_id(&self) -> Option<u32>;
    /// Runs a program once for each list of arguments, all at the same time and
    /// without input. Returns what each run printed. What still runs when the time
    /// is over is stopped.
    fn run(
        &self,
        program: &str,
        argument_lists: &[&[&str]],
        limit: Duration,
    ) -> Vec<Result<String, CommandError>>;
    /// The start of a small text file, such as those in `/proc`.
    fn read_file(&self, path: &str) -> Option<String>;
    /// The target of a symbolic link.
    fn read_link(&self, path: &str) -> Option<String>;
    /// Whether something exists at this path.
    fn path_exists(&self, path: &str) -> bool;
    /// The name of this machine.
    fn host_name(&self) -> Option<String>;
    /// What the kernel says about running in a virtual machine, if it says anything.
    fn kernel_reports_virtual_machine(&self) -> Option<bool>;
    /// The window size, or nothing if no standard stream is a terminal.
    fn window_size(&self) -> Option<WindowSize>;
}
