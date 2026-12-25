use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use super::{CommandError, Platform, Process, System, TcpConnection, WindowSize};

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
    process_variables: HashMap<(u32, String), String>,
    process_arguments: HashMap<u32, Vec<String>>,
    tcp_connections: Vec<(u32, TcpConnection)>,
    commands: Vec<FakeCommand>,
    calls: Calls,
    files: HashMap<String, String>,
    links: HashMap<String, String>,
    host_name: Option<String>,
    virtual_machine: Option<bool>,
    window_size: Option<WindowSize>,
}

#[derive(Debug, Clone)]
struct FakeCommand {
    words: Vec<String>,
    result: Result<String, CommandError>,
}

/// The commands that were run, each as one line. Clones share the list.
#[derive(Debug, Clone, Default)]
pub struct Calls(Arc<Mutex<Vec<String>>>);

impl Calls {
    /// All commands so far.
    #[must_use]
    pub fn list(&self) -> Vec<String> {
        self.0.lock().map(|calls| calls.clone()).unwrap_or_default()
    }

    fn add(&self, call: String) {
        if let Ok(mut calls) = self.0.lock() {
            calls.push(call);
        }
    }
}

impl FakeSystem {
    /// The ID of the user.
    pub const USER_ID: u32 = 1000;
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

    /// A Windows machine where nothing is known yet.
    #[must_use]
    pub fn windows() -> Self {
        Self::new(Platform::Windows)
    }

    fn new(platform: Platform) -> Self {
        Self {
            platform,
            variables: HashMap::new(),
            processes: HashMap::new(),
            process_variables: HashMap::new(),
            process_arguments: HashMap::new(),
            tcp_connections: Vec::new(),
            commands: Vec::new(),
            calls: Calls::default(),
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

    /// Adds a chain of processes, nearest first, that ends at process 1. The
    /// first one gets this ID, and its parents the IDs below it.
    #[must_use]
    pub fn processes(mut self, first: u32, names: &[&str]) -> Self {
        for (level, name) in names.iter().enumerate() {
            let id = first - u32::try_from(level).unwrap_or(0);
            let is_last = level + 1 == names.len();
            self = self.process(Process {
                id,
                parent: if is_last { 1 } else { id - 1 },
                name: (*name).into(),
                executable: None,
            });
        }
        self.process(Process {
            id: 1,
            parent: 0,
            name: "init".into(),
            executable: None,
        })
    }

    /// Sets an environment variable of another process.
    #[must_use]
    pub fn process_variable(mut self, id: u32, name: &str, value: &str) -> Self {
        self.process_variables
            .insert((id, name.into()), value.into());
        self
    }

    /// Sets the command line of a process, with its name first.
    #[must_use]
    pub fn process_arguments(mut self, id: u32, arguments: &[&str]) -> Self {
        let arguments = arguments.iter().map(ToString::to_string).collect();
        self.process_arguments.insert(id, arguments);
        self
    }

    /// Adds an open TCP connection of a process.
    #[must_use]
    pub fn tcp_connection(mut self, id: u32, connection: TcpConnection) -> Self {
        self.tcp_connections.push((id, connection));
        self
    }

    /// Gives a result to the commands that contain all these words, where the
    /// first word is the program. The first match counts.
    #[must_use]
    pub fn command(mut self, words: &[&str], result: Result<&str, CommandError>) -> Self {
        self.commands.push(FakeCommand {
            words: words.iter().map(ToString::to_string).collect(),
            result: result.map(Into::into),
        });
        self
    }

    fn run_one(&self, program: &str, arguments: &[&str]) -> Result<String, CommandError> {
        self.calls.add(format!("{program} {}", arguments.join(" ")));
        self.commands
            .iter()
            .find(|command| {
                let (first, rest) = command.words.split_first().expect("a program");
                first == program && rest.iter().all(|word| arguments.contains(&word.as_str()))
            })
            .map_or(Err(CommandError::NotFound), |command| {
                command.result.clone()
            })
    }

    /// The commands that this system and its clones have run.
    #[must_use]
    pub fn calls(&self) -> Calls {
        self.calls.clone()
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

impl super::sealed::Sealed for FakeSystem {}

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

    fn process_variable(&self, id: u32, name: &str) -> Option<String> {
        self.process_variables.get(&(id, name.to_owned())).cloned()
    }

    fn process_arguments(&self, id: u32) -> Option<Vec<String>> {
        self.process_arguments.get(&id).cloned()
    }

    fn own_processes(&self) -> Vec<Process> {
        self.processes.values().cloned().collect()
    }

    fn tcp_connections(&self, id: u32) -> Vec<TcpConnection> {
        let connections = self.tcp_connections.iter();
        connections
            .filter(|(owner, _)| *owner == id)
            .map(|(_, connection)| *connection)
            .collect()
    }

    fn user_id(&self) -> Option<u32> {
        (self.platform != Platform::Windows).then_some(Self::USER_ID)
    }

    fn run(
        &self,
        program: &str,
        argument_lists: &[&[&str]],
        _limit: Duration,
    ) -> Vec<Result<String, CommandError>> {
        argument_lists
            .iter()
            .map(|arguments| self.run_one(program, arguments))
            .collect()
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
