//! Everything detection reads from the outside goes through [`System`], so a
//! test can describe a machine instead of depending on the one it runs on.

mod fake;
#[allow(unsafe_code)]
mod native;

pub use fake::FakeSystem;
pub use native::RealSystem;

/// The operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Platform {
    /// Linux, also inside WSL.
    Linux,
    /// macOS.
    MacOs,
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
    /// The file name of the executable, without folders, if it can be read.
    pub executable: Option<String>,
}

/// The size of the terminal window, as the kernel knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowSize {
    /// Width in cells.
    pub columns: u16,
    /// Height in cells.
    pub rows: u16,
    /// Width in pixels; 0 if nobody told the kernel.
    pub pixel_width: u16,
    /// Height in pixels; 0 if nobody told the kernel.
    pub pixel_height: u16,
}

/// Read access to the machine. Nothing here writes to the terminal.
pub trait System {
    /// The operating system.
    fn platform(&self) -> Platform;
    /// An environment variable of this process.
    fn variable(&self, name: &str) -> Option<String>;
    /// The ID of this process.
    fn process_id(&self) -> u32;
    /// An entry of the process table, if it exists and may be read.
    fn process(&self, id: u32) -> Option<Process>;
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
