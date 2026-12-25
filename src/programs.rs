//! What it means to find a program among the parents of a process.

use crate::{
    fact::Certainty::{self, Certain, Likely},
    report::{MultiplexerKind as Mux, TerminalKind as Term, Transport},
    system::Process,
};

/// What a program does for the processes it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Multiplexer(Mux),
    Connection(Transport),
    Terminal(Term),
}

/// A program that was recognised by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recognised {
    pub(crate) role: Role,
    /// Lower for short names that other programs could have too.
    pub(crate) certainty: Certainty,
    /// The name from our table, so output never repeats an unknown name.
    pub(crate) name: &'static str,
    /// The process that was recognised.
    pub(crate) process: u32,
}

/// Names that must match completely.
const PROGRAMS: &[Entry] = &[
    ("tmux", Role::Multiplexer(Mux::Tmux), Certain),
    // On Linux, tmux renames its processes.
    ("tmux: server", Role::Multiplexer(Mux::Tmux), Certain),
    ("tmux: client", Role::Multiplexer(Mux::Tmux), Certain),
    ("screen", Role::Multiplexer(Mux::Screen), Certain),
    ("zellij", Role::Multiplexer(Mux::Zellij), Certain),
    ("herdr", Role::Multiplexer(Mux::Herdr), Certain),
    // Its command is `hc`, which is a link to this name.
    ("herdr-core", Role::Multiplexer(Mux::HerdrCore), Certain),
    ("rex", Role::Multiplexer(Mux::Rex), Likely),
    (
        "wezterm-mux-server",
        Role::Multiplexer(Mux::WezTermMux),
        Certain,
    ),
    ("abduco", Role::Multiplexer(Mux::Abduco), Certain),
    ("dtach", Role::Multiplexer(Mux::Dtach), Certain),
    ("sshd", Role::Connection(Transport::Ssh), Certain),
    ("sshd-session", Role::Connection(Transport::Ssh), Certain),
    ("dropbear", Role::Connection(Transport::Ssh), Certain),
    ("tailscaled", Role::Connection(Transport::Ssh), Certain),
    ("mosh-server", Role::Connection(Transport::Mosh), Certain),
    (
        "etterminal",
        Role::Connection(Transport::EternalTerminal),
        Certain,
    ),
    ("ttyd", Role::Connection(Transport::Browser), Certain),
    ("sshx", Role::Connection(Transport::Browser), Certain),
    ("alacritty", Role::Terminal(Term::Alacritty), Certain),
    ("Terminal", Role::Terminal(Term::AppleTerminal), Certain),
    ("contour", Role::Terminal(Term::Contour), Certain),
    ("foot", Role::Terminal(Term::Foot), Certain),
    ("ghostty", Role::Terminal(Term::Ghostty), Certain),
    (
        "gnome-terminal-server",
        Role::Terminal(Term::GnomeTerminal),
        Certain,
    ),
    ("Hyper", Role::Terminal(Term::Hyper), Certain),
    ("iTerm2", Role::Terminal(Term::ITerm2), Certain),
    ("kitty", Role::Terminal(Term::Kitty), Certain),
    ("konsole", Role::Terminal(Term::Konsole), Certain),
    ("mlterm", Role::Terminal(Term::Mlterm), Certain),
    // The app. Its server and command are `rex`.
    ("Rex", Role::Terminal(Term::Rex), Certain),
    ("rio", Role::Terminal(Term::Rio), Likely),
    ("st", Role::Terminal(Term::St), Likely),
    ("urxvt", Role::Terminal(Term::Urxvt), Certain),
    ("urxvtd", Role::Terminal(Term::Urxvt), Certain),
    ("code", Role::Terminal(Term::VsCode), Likely),
    ("Code Helper", Role::Terminal(Term::VsCode), Certain),
    ("wezterm-gui", Role::Terminal(Term::WezTerm), Certain),
    (
        "xfce4-terminal",
        Role::Terminal(Term::Xfce4Terminal),
        Certain,
    ),
    ("xterm", Role::Terminal(Term::Xterm), Certain),
    ("zed", Role::Terminal(Term::Zed), Likely),
];

/// Names that continue in different ways.
const PREFIXES: &[Entry] = &[
    // iTerm2 starts shells from a helper that has its version in the name.
    ("iTermServer", Role::Terminal(Term::ITerm2), Certain),
    // "Code Helper (Plugin)" and similar.
    ("Code Helper (", Role::Terminal(Term::VsCode), Certain),
];

/// The kernel cuts names off: Linux keeps 15 characters, macOS 16 or fewer.
const SHORTEST_CUT: usize = 15;

/// Recognises a program by its executable, or by the name the kernel reports.
pub(crate) fn recognise(process: &Process) -> Option<Recognised> {
    process
        .executable
        .as_deref()
        .and_then(|path| path.rsplit('/').next())
        .and_then(|name| lookup(name, false))
        .or_else(|| lookup(&process.name, true))
        .map(|(name, role, certainty)| Recognised {
            role: *role,
            certainty: *certainty,
            name,
            process: process.id,
        })
}

type Entry = (&'static str, Role, Certainty);

fn lookup(name: &str, may_be_cut: bool) -> Option<&'static Entry> {
    let name = unwrapped(name);
    let cut = may_be_cut && name.len() >= SHORTEST_CUT;
    let exact = PROGRAMS
        .iter()
        .find(|(known, ..)| *known == name || (cut && known.starts_with(name)));
    exact.or_else(|| {
        PREFIXES
            .iter()
            .find(|(prefix, ..)| name.starts_with(prefix))
    })
}

/// Nix starts programs through a wrapper and renames the original
/// from `ghostty` to `.ghostty-wrapped`.
fn unwrapped(name: &str) -> &str {
    name.strip_prefix('.')
        .and_then(|rest| rest.split_once("-wrap"))
        .map_or(name, |(original, _)| original)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(name: &str, executable: Option<&str>) -> Option<Role> {
        recognise(&Process {
            id: 2,
            parent: 1,
            name: name.into(),
            executable: executable.map(Into::into),
        })
        .map(|found| found.role)
    }

    #[test]
    fn a_name_cut_off_by_the_kernel_is_recognised() {
        assert_eq!(
            role("gnome-terminal-", None),
            Some(Role::Terminal(Term::GnomeTerminal))
        );
    }

    #[test]
    fn a_short_name_is_not_taken_for_the_start_of_another() {
        assert_eq!(role("gnome", None), None);
        assert_eq!(role("s", None), None);
        assert_eq!(role("tmuxinator", None), None);
    }

    #[test]
    fn renamed_and_wrapped_programs_are_recognised() {
        assert_eq!(
            role("tmux: server", None),
            Some(Role::Multiplexer(Mux::Tmux))
        );
        assert_eq!(
            role("dropbear", Some("/usr/sbin/dropbearmulti")),
            Some(Role::Connection(Transport::Ssh))
        );
        assert_eq!(
            role(".ghostty-wrappe", Some(".ghostty-wrapped")),
            Some(Role::Terminal(Term::Ghostty))
        );
        assert_eq!(
            role("iTermServer-3.5.", Some("iTermServer-3.5.10")),
            Some(Role::Terminal(Term::ITerm2))
        );
    }

    #[test]
    fn shells_have_no_role() {
        for shell in ["bash", "zsh", "fish", "login", "sudo", "init", "systemd"] {
            assert_eq!(role(shell, None), None, "{shell}");
        }
    }
}
