//! The real machine. The only module with `unsafe` code.

use std::{fs, io::Read};

use super::{Platform, Process, System, WindowSize};

/// Files that detection reads are tiny; anything longer is cut off here.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// The machine this program runs on.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealSystem;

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

fn text_until_nul(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn file_name(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(target_os = "linux")]
mod processes {
    use super::{Process, RealSystem, System, file_name};

    pub(super) fn read(id: u32) -> Option<Process> {
        let stat = RealSystem.read_file(&format!("/proc/{id}/stat"))?;
        let (name, parent) = parse_stat(&stat)?;
        // Only readable for the user's own processes.
        let executable = RealSystem
            .read_link(&format!("/proc/{id}/exe"))
            .and_then(|path| file_name(path.trim_end_matches(" (deleted)")));
        Some(Process {
            id,
            parent,
            name,
            executable,
        })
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
    use super::{Process, file_name, text_until_nul};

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

    fn executable(pid: libc::c_int) -> Option<String> {
        let mut buffer = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let size = u32::try_from(buffer.len()).ok()?;
        // SAFETY: the pointer and size describe `buffer`, which outlives the call.
        let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), size) };
        let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
        file_name(&String::from_utf8_lossy(buffer.get(..length)?))
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod processes {
    pub(super) fn read(_id: u32) -> Option<super::Process> {
        None
    }
}

#[cfg(test)]
mod tests {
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
    fn a_missing_process_is_not_an_error() {
        assert_eq!(RealSystem.process(u32::MAX), None);
    }
}
