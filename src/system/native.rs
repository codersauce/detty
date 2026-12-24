//! The real machine. The only module with `unsafe` code.

use std::{
    fs,
    io::{ErrorKind, Read},
    os::fd::AsRawFd,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use super::{CommandError, Platform, Process, System, TcpConnection, WindowSize};

/// Files that detection reads are tiny; anything longer is cut off here.
const MAX_FILE_BYTES: u64 = 64 * 1024;
/// Rex describes a block, with its whole interface, in about 100 KB.
const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
/// How often we look whether a program that closed its output has ended.
const EXIT_CHECK: Duration = Duration::from_millis(1);

/// The machine this program runs on.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealSystem;

impl super::sealed::Sealed for RealSystem {}

impl System for RealSystem {
    fn platform(&self) -> Platform {
        if cfg!(target_os = "linux") {
            Platform::Linux
        } else if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Other
        }
    }

    fn variable(&self, name: &str) -> Option<String> {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    }

    fn process_id(&self) -> u32 {
        std::process::id()
    }

    fn process(&self, id: u32) -> Option<Process> {
        processes::read(id)
    }

    fn process_variable(&self, id: u32, name: &str) -> Option<String> {
        let environment = processes::environment(id)?;
        environment.split(|byte| *byte == 0).find_map(|entry| {
            let value = entry.strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
            Some(String::from_utf8_lossy(value).into_owned())
        })
    }

    fn process_arguments(&self, id: u32) -> Option<Vec<String>> {
        processes::arguments(id)
    }

    fn own_processes(&self) -> Vec<Process> {
        processes::own(self.user_id())
            .into_iter()
            .filter_map(processes::read)
            .collect()
    }

    fn tcp_connections(&self, id: u32) -> Vec<TcpConnection> {
        processes::tcp_connections(id)
    }

    fn user_id(&self) -> u32 {
        // SAFETY: this call has no arguments and can't fail.
        unsafe { libc::getuid() }
    }

    fn run(
        &self,
        program: &str,
        argument_lists: &[&[&str]],
        limit: Duration,
    ) -> Vec<Result<String, CommandError>> {
        let deadline = Instant::now() + limit;
        // All start first. Reading one after the other is enough: a program that
        // has more to say than fits in its pipe waits for its turn.
        let children: Vec<_> = argument_lists
            .iter()
            .map(|arguments| start(program, arguments))
            .collect();
        children
            .into_iter()
            .map(|child| {
                let mut child = child?;
                let output = finish(&mut child, deadline);
                if output.is_err() {
                    // Our own child: stop it and collect it, so no zombie stays.
                    let _ = child.kill();
                    let _ = child.wait();
                }
                output
            })
            .collect()
    }

    fn read_file(&self, path: &str) -> Option<String> {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(MAX_FILE_BYTES)
            .read_to_end(&mut bytes)
            .ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn read_link(&self, path: &str) -> Option<String> {
        Some(fs::read_link(path).ok()?.to_string_lossy().into_owned())
    }

    fn path_exists(&self, path: &str) -> bool {
        fs::exists(path).unwrap_or(false)
    }

    fn host_name(&self) -> Option<String> {
        let mut buffer = [0u8; 256];
        // SAFETY: the pointer and length describe `buffer`, which outlives the call.
        let result = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
        if result != 0 {
            return None;
        }
        let name = text_until_nul(&buffer);
        (!name.is_empty()).then_some(name)
    }

    #[cfg(target_os = "macos")]
    fn kernel_reports_virtual_machine(&self) -> Option<bool> {
        let mut value: libc::c_int = 0;
        let mut size = size_of::<libc::c_int>();
        // SAFETY: the name ends with NUL, and `size` is the size of `value`.
        let result = unsafe {
            libc::sysctlbyname(
                c"kern.hv_vmm_present".as_ptr(),
                (&raw mut value).cast(),
                &raw mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (result == 0).then_some(value != 0)
    }

    /// Linux has no single place for this; the files are read in `host`.
    #[cfg(not(target_os = "macos"))]
    fn kernel_reports_virtual_machine(&self) -> Option<bool> {
        None
    }

    fn window_size(&self) -> Option<WindowSize> {
        [libc::STDOUT_FILENO, libc::STDERR_FILENO, libc::STDIN_FILENO]
            .into_iter()
            .find_map(window_size_of)
    }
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

fn start(program: &str, arguments: &[&str]) -> Result<Child, CommandError> {
    Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => CommandError::NotFound,
            _ => CommandError::Failed,
        })
}

/// Reads all output and waits for the end, both before the deadline.
fn finish(child: &mut Child, deadline: Instant) -> Result<String, CommandError> {
    let mut pipe = child.stdout.take().ok_or(CommandError::Failed)?;
    let mut output = Vec::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        wait_until_readable(pipe.as_raw_fd(), deadline)?;
        match pipe.read(&mut part) {
            Ok(0) => break,
            Ok(length) => output.extend_from_slice(&part[..length]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err(CommandError::Failed),
        }
        if output.len() > MAX_OUTPUT_BYTES {
            return Err(CommandError::Failed);
        }
    }
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                return Ok(String::from_utf8_lossy(&output).into_owned());
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(EXIT_CHECK),
            Ok(None) => return Err(CommandError::TimedOut),
            Ok(Some(_)) | Err(_) => return Err(CommandError::Failed),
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

fn text_until_nul(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

#[cfg(target_os = "linux")]
mod processes {
    use std::{
        fs,
        io::Read,
        net::{IpAddr, SocketAddr},
        os::unix::fs::MetadataExt,
    };

    use super::{Process, RealSystem, System, TcpConnection};

    const MAX_BYTES: u64 = 4 * 1024 * 1024;

    /// `NAME=value` entries with NUL after each. Only for the user's own processes.
    pub(super) fn environment(id: u32) -> Option<Vec<u8>> {
        read_all(&format!("/proc/{id}/environ"))
    }

    pub(super) fn arguments(id: u32) -> Option<Vec<String>> {
        let bytes = read_all(&format!("/proc/{id}/cmdline"))?;
        let bytes = bytes.strip_suffix(b"\0").unwrap_or(&bytes);
        let arguments = bytes.split(|byte| *byte == 0);
        Some(
            arguments
                .map(|one| String::from_utf8_lossy(one).into_owned())
                .collect(),
        )
    }

    fn read_all(path: &str) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(MAX_BYTES)
            .read_to_end(&mut bytes)
            .ok()?;
        Some(bytes)
    }

    pub(super) fn read(id: u32) -> Option<Process> {
        let stat = RealSystem.read_file(&format!("/proc/{id}/stat"))?;
        let (name, parent) = parse_stat(&stat)?;
        // Only readable for the user's own processes.
        let executable = RealSystem
            .read_link(&format!("/proc/{id}/exe"))
            .map(|path| path.trim_end_matches(" (deleted)").to_owned());
        Some(Process {
            id,
            parent,
            name,
            executable,
        })
    }

    pub(super) fn own(user: u32) -> Vec<u32> {
        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|entry| entry.metadata().is_ok_and(|data| data.uid() == user))
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .collect()
    }

    pub(super) fn tcp_connections(id: u32) -> Vec<TcpConnection> {
        let Ok(descriptors) = fs::read_dir(format!("/proc/{id}/fd")) else {
            return Vec::new();
        };
        let sockets: Vec<String> = descriptors
            .flatten()
            .filter_map(|entry| {
                fs::read_link(entry.path())
                    .ok()?
                    .into_os_string()
                    .into_string()
                    .ok()
            })
            .filter_map(|link| Some(link.strip_prefix("socket:[")?.strip_suffix(']')?.to_owned()))
            .collect();
        ["tcp", "tcp6"]
            .iter()
            .filter_map(|table| read_all(&format!("/proc/{id}/net/{table}")))
            .flat_map(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .lines()
                    .filter_map(|line| parse_connection(line, &sockets))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// `number: local remote state queues timer retransmits user timeout inode …`
    fn parse_connection(line: &str, sockets: &[String]) -> Option<TcpConnection> {
        const ESTABLISHED: &str = "01";
        let fields: Vec<&str> = line.split_whitespace().collect();
        let is_wanted = *fields.get(3)? == ESTABLISHED
            && sockets
                .iter()
                .any(|socket| fields.get(9) == Some(&socket.as_str()));
        is_wanted.then_some(())?;
        Some(TcpConnection {
            local: parse_end(fields.get(1)?)?,
            remote: parse_end(fields.get(2)?)?,
        })
    }

    /// `0100007F:0016`. The address is made of words in the machine's own order.
    fn parse_end(text: &str) -> Option<SocketAddr> {
        let (address, port) = text.split_once(':')?;
        let words: Option<Vec<[u8; 4]>> = (0..address.len())
            .step_by(8)
            .map(|start| u32::from_str_radix(address.get(start..start + 8)?, 16).ok())
            .map(|word| word.map(u32::to_ne_bytes))
            .collect();
        let address = match words?.concat()[..] {
            [a, b, c, d] => IpAddr::from([a, b, c, d]),
            ref bytes => IpAddr::from(<[u8; 16]>::try_from(bytes).ok()?).to_canonical(),
        };
        Some(SocketAddr::new(
            address,
            u16::from_str_radix(port, 16).ok()?,
        ))
    }

    /// `ID (name) state parent …`. The name may itself contain parentheses.
    fn parse_stat(stat: &str) -> Option<(String, u32)> {
        let start = stat.find('(')?;
        let end = stat.rfind(')')?;
        let name = stat.get(start + 1..end)?.to_owned();
        let parent = stat
            .get(end + 1..)?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()?;
        Some((name, parent))
    }

    #[cfg(test)]
    mod tests {
        use super::parse_stat;

        #[test]
        fn a_name_with_spaces_and_parentheses_is_read_whole() {
            assert_eq!(
                parse_stat("42 (tmux: server) S 1 42 42 0 -1"),
                Some(("tmux: server".into(), 1))
            );
            assert_eq!(
                parse_stat("7 (odd) name)) R 6 7"),
                Some(("odd) name)".into(), 6))
            );
            assert_eq!(parse_stat("garbage"), None);
        }
    }
}

#[cfg(target_os = "macos")]
mod processes {
    use std::net::{IpAddr, SocketAddr};

    use super::{Process, TcpConnection, text_until_nul};

    /// `NAME=value` entries with NUL after each. Only for the user's own
    /// processes, and not for system programs such as `/bin/zsh`.
    pub(super) fn environment(id: u32) -> Option<Vec<u8>> {
        let buffer = read_arguments(id)?;
        split(&buffer).map(|(_, environment)| environment.to_vec())
    }

    pub(super) fn arguments(id: u32) -> Option<Vec<String>> {
        let buffer = read_arguments(id)?;
        split(&buffer).map(|(arguments, _)| arguments)
    }

    fn read_arguments(id: u32) -> Option<Vec<u8>> {
        let mut request = [
            libc::CTL_KERN,
            libc::KERN_PROCARGS2,
            libc::c_int::try_from(id).ok()?,
        ];
        let mut size = 0;
        let mut read = |buffer: *mut libc::c_void, size: &mut usize| {
            // SAFETY: `request` has three entries, and `size` is the size of
            // `buffer`, or `buffer` is null to ask for the size.
            let result = unsafe {
                libc::sysctl(
                    request.as_mut_ptr(),
                    3,
                    buffer,
                    size,
                    std::ptr::null_mut(),
                    0,
                )
            };
            (result == 0).then_some(())
        };
        read(std::ptr::null_mut(), &mut size)?;
        let mut buffer = vec![0u8; size];
        read(buffer.as_mut_ptr().cast(), &mut size)?;
        buffer.truncate(size);
        Some(buffer)
    }

    /// The buffer has the number of arguments, the path of the executable,
    /// some NULs, the arguments, and then the environment.
    fn split(buffer: &[u8]) -> Option<(Vec<String>, &[u8])> {
        let (count, rest) = buffer.split_first_chunk::<4>()?;
        let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
        let path_end = rest.iter().position(|byte| *byte == 0)?;
        let rest = &rest[path_end..];
        let mut rest = &rest[rest.iter().position(|byte| *byte != 0)?..];
        let mut arguments = Vec::new();
        for _ in 0..count {
            let end = rest.iter().position(|byte| *byte == 0)?;
            arguments.push(String::from_utf8_lossy(&rest[..end]).into_owned());
            rest = &rest[end + 1..];
        }
        Some((arguments, rest))
    }

    /// The short form can be read for every process. The long one can't: a login
    /// shell's parent is `login`, which runs as root.
    const PROC_PIDT_SHORTBSDINFO: libc::c_int = 13;

    /// `struct proc_bsdshortinfo` from `<sys/proc_info.h>`.
    #[repr(C)]
    #[derive(Default)]
    struct ShortInfo {
        id: u32,
        parent: u32,
        group: u32,
        status: u32,
        name: [u8; 16],
        flags: u32,
        user: u32,
        group_id: u32,
        real_user: u32,
        real_group_id: u32,
        saved_user: u32,
        saved_group_id: u32,
        reserved: u32,
    }

    pub(super) fn read(id: u32) -> Option<Process> {
        let pid = libc::c_int::try_from(id).ok()?;
        let mut info = ShortInfo::default();
        let size = libc::c_int::try_from(size_of::<ShortInfo>()).ok()?;
        // SAFETY: `info` has the layout and size this request fills in.
        let written = unsafe {
            libc::proc_pidinfo(pid, PROC_PIDT_SHORTBSDINFO, 0, (&raw mut info).cast(), size)
        };
        if written != size {
            return None;
        }
        Some(Process {
            id,
            parent: info.parent,
            name: text_until_nul(&info.name),
            executable: executable(pid),
        })
    }

    pub(super) fn own(user: u32) -> Vec<u32> {
        const PROC_UID_ONLY: u32 = 4;
        // SAFETY: without a buffer, the call only returns the size it needs.
        let size = unsafe { libc::proc_listpids(PROC_UID_ONLY, user, std::ptr::null_mut(), 0) };
        // Some more, for processes that start meanwhile.
        let mut ids = vec![0u32; usize::try_from(size).unwrap_or(0) / size_of::<u32>() + 64];
        let size = libc::c_int::try_from(size_of_val(&ids[..])).unwrap_or(0);
        // SAFETY: the pointer and size describe `ids`.
        let written =
            unsafe { libc::proc_listpids(PROC_UID_ONLY, user, ids.as_mut_ptr().cast(), size) };
        ids.truncate(usize::try_from(written).unwrap_or(0) / size_of::<u32>());
        ids.retain(|id| *id != 0);
        ids
    }

    /// `struct socket_fdinfo` from `<sys/proc_info.h>`, as far as we need it.
    #[repr(C)]
    struct SocketInfo {
        file_and_socket: [u64; 32],
        kind: i32,
        reserved: u32,
        remote_port: i32,
        local_port: i32,
        generation: u64,
        flags: [u32; 2],
        /// 1 for IPv4 and 2 for IPv6.
        version: u8,
        time_to_live: u8,
        more: u32,
        remote: [u8; 16],
        local: [u8; 16],
        by_version: [u32; 4],
        state: i32,
        rest: [u32; 111],
    }

    const _: () = {
        assert!(size_of::<SocketInfo>() == 792);
        assert!(std::mem::offset_of!(SocketInfo, remote_port) == 264);
        assert!(std::mem::offset_of!(SocketInfo, remote) == 296);
        assert!(std::mem::offset_of!(SocketInfo, state) == 344);
    };

    pub(super) fn tcp_connections(id: u32) -> Vec<TcpConnection> {
        let Ok(pid) = libc::c_int::try_from(id) else {
            return Vec::new();
        };
        descriptors(pid)
            .into_iter()
            .filter_map(|descriptor| tcp_connection(pid, descriptor))
            .collect()
    }

    /// The descriptors of a process that are sockets.
    fn descriptors(pid: libc::c_int) -> Vec<libc::c_int> {
        const PROX_FDTYPE_SOCKET: u32 = 2;
        const MAX_DESCRIPTORS: usize = 4096;
        let none = libc::proc_fdinfo {
            proc_fd: 0,
            proc_fdtype: 0,
        };
        let mut list = vec![none; MAX_DESCRIPTORS];
        let size = libc::c_int::try_from(size_of_val(&list[..])).unwrap_or(0);
        // SAFETY: the pointer and size describe `list`.
        let written = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDLISTFDS,
                0,
                list.as_mut_ptr().cast(),
                size,
            )
        };
        list.truncate(usize::try_from(written).unwrap_or(0) / size_of::<libc::proc_fdinfo>());
        list.into_iter()
            .filter(|one| one.proc_fdtype == PROX_FDTYPE_SOCKET)
            .map(|one| one.proc_fd)
            .collect()
    }

    fn tcp_connection(pid: libc::c_int, descriptor: libc::c_int) -> Option<TcpConnection> {
        const PROC_PIDFDSOCKETINFO: libc::c_int = 3;
        const SOCKINFO_TCP: i32 = 2;
        const ESTABLISHED: i32 = 4;
        let size = libc::c_int::try_from(size_of::<SocketInfo>()).ok()?;
        // SAFETY: zeros are valid for all fields, and `info` has the layout and
        // size this request fills in.
        let info = unsafe {
            let mut info: SocketInfo = std::mem::zeroed();
            let written = libc::proc_pidfdinfo(
                pid,
                descriptor,
                PROC_PIDFDSOCKETINFO,
                (&raw mut info).cast(),
                size,
            );
            (written == size).then_some(info)?
        };
        if info.kind != SOCKINFO_TCP || info.state != ESTABLISHED {
            return None;
        }
        let end = |address: [u8; 16], port: i32| {
            let address = if info.version & 1 != 0 {
                let [.., a, b, c, d] = address;
                IpAddr::from([a, b, c, d])
            } else {
                IpAddr::from(address).to_canonical()
            };
            // The port is in network order in the first two bytes.
            let [high, low, ..] = port.to_ne_bytes();
            SocketAddr::new(address, u16::from_be_bytes([high, low]))
        };
        Some(TcpConnection {
            local: end(info.local, info.local_port),
            remote: end(info.remote, info.remote_port),
        })
    }

    fn executable(pid: libc::c_int) -> Option<String> {
        let mut buffer = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let size = u32::try_from(buffer.len()).ok()?;
        // SAFETY: the pointer and size describe `buffer`, which outlives the call.
        let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), size) };
        let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
        Some(String::from_utf8_lossy(buffer.get(..length)?).into_owned())
    }

    #[cfg(test)]
    mod tests {
        use super::split;

        #[test]
        fn the_environment_follows_the_arguments() {
            let mut buffer = 2i32.to_ne_bytes().to_vec();
            buffer.extend_from_slice(b"/bin/sh\0\0\0sh\0A=not this\0A=this\0B=2\0");
            let (arguments, environment) = split(&buffer).expect("both parts");
            assert_eq!(arguments, ["sh", "A=not this"]);
            assert_eq!(environment, b"A=this\0B=2\0");
            assert_eq!(split(b"\x02\0\0\0/bin/sh\0\0sh"), None);
            assert_eq!(split(b""), None);
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod processes {
    pub(super) fn read(_id: u32) -> Option<super::Process> {
        None
    }

    pub(super) fn environment(_id: u32) -> Option<Vec<u8>> {
        None
    }

    pub(super) fn arguments(_id: u32) -> Option<Vec<String>> {
        None
    }

    pub(super) fn own(_user: u32) -> Vec<u32> {
        Vec::new()
    }

    pub(super) fn tcp_connections(_id: u32) -> Vec<super::TcpConnection> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream};

    use super::*;

    #[test]
    fn this_process_and_its_parent_can_be_read() {
        let me = RealSystem
            .process(RealSystem.process_id())
            .expect("own process");
        assert!(me.executable.is_some());
        assert!(RealSystem.process(me.parent).is_some());
    }

    #[test]
    fn both_ends_of_a_connection_are_found() {
        for address in ["127.0.0.1:0", "[::1]:0"] {
            // A machine can be without IPv6.
            let Ok(listener) = TcpListener::bind(address) else {
                continue;
            };
            let server = listener.local_addr().expect("an address");
            let stream = TcpStream::connect(server).expect("a connection");
            let (accepted, client) = listener.accept().expect("the other end");
            let found = RealSystem.tcp_connections(RealSystem.process_id());
            for (local, remote) in [(client, server), (server, client)] {
                let end = TcpConnection { local, remote };
                assert!(found.contains(&end), "{end:?} in {found:?}");
            }
            drop((stream, accepted));
        }
    }

    #[test]
    fn this_process_is_among_the_users_own() {
        let me = RealSystem.process_id();
        assert!(RealSystem.own_processes().iter().any(|one| one.id == me));
    }

    #[test]
    fn a_missing_process_is_not_an_error() {
        assert_eq!(RealSystem.process(u32::MAX), None);
        assert_eq!(RealSystem.process_variable(u32::MAX, "PATH"), None);
    }

    #[test]
    fn a_variable_of_another_process_can_be_read() {
        // Not a system program: macOS hides the environment of those.
        let test = std::env::current_exe().expect("this test");
        let mut child = Command::new(test)
            .args([
                "--exact",
                "system::native::tests::wait_for_the_other_test",
                "--ignored",
            ])
            .env("DETTY_TEST", "a value")
            .stdout(Stdio::null())
            .spawn()
            .expect("a child");
        let found = (0..200).find_map(|_| {
            thread::sleep(Duration::from_millis(5));
            RealSystem.process_variable(child.id(), "DETTY_TEST")
        });
        let missing = RealSystem.process_variable(child.id(), "DETTY_TES");
        let arguments = RealSystem.process_arguments(child.id());
        child.kill().and_then(|()| child.wait()).expect("it ends");
        assert_eq!(found.as_deref(), Some("a value"));
        assert_eq!(missing, None);
        let last = arguments.and_then(|mut all| all.pop());
        assert_eq!(last.as_deref(), Some("--ignored"));
    }

    #[test]
    #[ignore = "only runs as the child of another test"]
    fn wait_for_the_other_test() {
        thread::sleep(Duration::from_secs(10));
    }

    fn run_scripts(scripts: &[&str], limit: Duration) -> Vec<Result<String, CommandError>> {
        let lists: Vec<[&str; 2]> = scripts.iter().map(|script| ["-c", *script]).collect();
        let lists: Vec<&[&str]> = lists.iter().map(<[&str; 2]>::as_slice).collect();
        RealSystem.run("sh", &lists, limit)
    }

    #[test]
    fn each_command_gives_its_output() {
        // The first one prints more than fits in a pipe.
        let scripts = [
            "yes | head -c 300000",
            "echo one; echo two",
            "echo one; exit 1",
        ];
        let results = run_scripts(&scripts, Duration::from_secs(20));
        assert_eq!(results[0].as_ref().map(String::len), Ok(300_000));
        assert_eq!(
            results[1..],
            [Ok("one\ntwo\n".into()), Err(CommandError::Failed)]
        );
        assert_eq!(
            RealSystem.run("detty-no-such-program", &[&[]], Duration::from_secs(1)),
            [Err(CommandError::NotFound)]
        );
    }

    #[test]
    fn commands_that_hang_are_stopped_together() {
        // The second one closes its output and stays.
        let start = Instant::now();
        let results = run_scripts(
            &["exec sleep 20", "exec sleep 20 >&-"],
            Duration::from_millis(100),
        );
        assert_eq!(results, [const { Err(CommandError::TimedOut) }; 2]);
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
