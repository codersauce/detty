use std::collections::HashMap;

use super::{Platform, Process, System, WindowSize};

/// A machine described by a test.
///
/// Programs that use detty can test their own decisions with it:
///
/// ```
/// use detty::{Detector, Locality, system::FakeSystem};
///
/// let system = FakeSystem::linux()
///     .parents(&["bash", "sshd-session"])
///     .variable("SSH_CONNECTION", "192.0.2.7 50000 198.51.100.1 22");
/// let report = Detector::with_system(system).detect();
/// let screens = report.screens.value().unwrap();
/// assert_eq!(screens[0].locality.value(), Some(&Locality::Remote));
/// ```
#[derive(Debug, Clone)]
pub struct FakeSystem {
    platform: Platform,
    variables: HashMap<String, String>,
    processes: HashMap<u32, Process>,
    files: HashMap<String, String>,
    links: HashMap<String, String>,
    host_name: Option<String>,
    virtual_machine: Option<bool>,
    window_size: Option<WindowSize>,
}

impl FakeSystem {
    /// The ID of the program under test.
    pub const PROCESS_ID: u32 = 1000;

    /// A Linux machine where nothing is known yet.
    #[must_use]
    pub fn linux() -> Self {
        Self::new(Platform::Linux)
    }

    /// A Mac where nothing is known yet.
    #[must_use]
    pub fn mac() -> Self {
        Self::new(Platform::MacOs)
    }

    fn new(platform: Platform) -> Self {
        Self {
            platform,
            variables: HashMap::new(),
            processes: HashMap::new(),
            files: HashMap::new(),
            links: HashMap::new(),
            host_name: None,
            virtual_machine: None,
            window_size: None,
        }
    }

    /// Sets an environment variable.
    #[must_use]
    pub fn variable(mut self, name: &str, value: &str) -> Self {
        self.variables.insert(name.into(), value.into());
        self
    }

    /// Sets the parents of the program, nearest first, up to process 1.
    #[must_use]
    pub fn parents(self, names: &[&str]) -> Self {
        let mut names = names.to_vec();
        names.push("init");
        self.ancestors(&names, 1)
    }

    /// Sets the parents, nearest first. The last one has no visible parent, as
    /// for a program that was started inside a container from outside.
    #[must_use]
    pub fn parents_without_init(self, names: &[&str]) -> Self {
        let last = Self::PROCESS_ID - u32::try_from(names.len()).unwrap_or(0);
        self.ancestors(names, last)
    }

    fn ancestors(mut self, names: &[&str], last_id: u32) -> Self {
        let id_at = |level: usize| {
            if level == names.len() {
                last_id
            } else {
                Self::PROCESS_ID - u32::try_from(level).unwrap_or(0)
            }
        };
        let programs = std::iter::once("program").chain(names.iter().copied());
        for (level, name) in programs.enumerate() {
            let parent = if level == names.len() {
                0
            } else {
                id_at(level + 1)
            };
            let process = Process {
                id: id_at(level),
                parent,
                name: name.into(),
                executable: None,
            };
            self.processes.insert(process.id, process);
        }
        self
    }

    /// Adds or replaces one process.
    #[must_use]
    pub fn process(mut self, process: Process) -> Self {
        self.processes.insert(process.id, process);
        self
    }

    /// Adds a text file.
    #[must_use]
    pub fn file(mut self, path: &str, contents: &str) -> Self {
        self.files.insert(path.into(), contents.into());
        self
    }

    /// Adds a symbolic link.
    #[must_use]
    pub fn link(mut self, path: &str, target: &str) -> Self {
        self.links.insert(path.into(), target.into());
        self
    }

    /// Sets the name of the machine.
    #[must_use]
    pub fn host_name(mut self, name: &str) -> Self {
        self.host_name = Some(name.into());
        self
    }

    /// Sets what the kernel says about running in a virtual machine.
    #[must_use]
    pub fn virtual_machine(mut self, yes: bool) -> Self {
        self.virtual_machine = Some(yes);
        self
    }

    /// Gives the program a terminal of this size.
    #[must_use]
    pub fn window_size(mut self, size: WindowSize) -> Self {
        self.window_size = Some(size);
        self
    }
}

impl System for FakeSystem {
    fn platform(&self) -> Platform {
        self.platform
    }

    fn variable(&self, name: &str) -> Option<String> {
        self.variables.get(name).cloned()
    }

    fn process_id(&self) -> u32 {
        Self::PROCESS_ID
    }

    fn process(&self, id: u32) -> Option<Process> {
        self.processes.get(&id).cloned()
    }

    fn read_file(&self, path: &str) -> Option<String> {
        self.files.get(path).cloned()
    }

    fn read_link(&self, path: &str) -> Option<String> {
        self.links.get(path).cloned()
    }

    fn path_exists(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.links.contains_key(path)
    }

    fn host_name(&self) -> Option<String> {
        self.host_name.clone()
    }

    fn kernel_reports_virtual_machine(&self) -> Option<bool> {
        self.virtual_machine
    }

    fn window_size(&self) -> Option<WindowSize> {
        self.window_size
    }
}
