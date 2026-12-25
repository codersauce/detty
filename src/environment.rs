//! What environment variables suggest.
//!
//! They are inherited, forwarded and kept for days, so nothing here is certain.

use std::net::{IpAddr, SocketAddr};

use crate::{
    fact::{
        Certainty::{self, Hint, Likely},
        Claims, Source,
    },
    report::{Colors, MultiplexerKind as Mux, TerminalKind as Term},
    system::{System, TcpConnection},
    viewpoint::Viewpoint,
};

/// Longest version we repeat. Variables can come from another machine.
const MAX_VERSION_LENGTH: usize = 64;

pub(crate) const TERM_PROGRAM_VERSION: &str = "TERM_PROGRAM_VERSION";

/// Set by every terminal that is built with VTE, whatever its own name is.
pub(crate) const VTE_VERSION: &str = "VTE_VERSION";

/// A variable that suggests a multiplexer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Marker {
    pub(crate) kind: Mux,
    pub(crate) certainty: Certainty,
    pub(crate) observation: String,
}

/// Every sign of a multiplexer, also those left over from an outer one.
pub(crate) fn multiplexers(viewpoint: &Viewpoint<'_, impl System>) -> Vec<Marker> {
    let mut markers = Vec::new();
    let mut add = |kind, certainty, observation: String| {
        markers.push(Marker {
            kind,
            certainty,
            observation,
        });
    };
    for (name, kind) in [
        ("TMUX", Mux::Tmux),
        ("STY", Mux::Screen),
        ("ZELLIJ", Mux::Zellij),
        ("HERDR_ENV", Mux::Herdr),
        ("HC_TERMINAL_ID", Mux::HerdrCore),
        ("REX_BLOCK", Mux::Rex),
        ("ABDUCO_SESSION", Mux::Abduco),
    ] {
        if viewpoint.variable(name).is_some() {
            add(kind, Hint, format!("{name} is set"));
        }
    }
    // Set for each new pane, so it names the nearest layer that sets it.
    if let Some(program) = viewpoint.variable("TERM_PROGRAM")
        && let Some(kind) = multiplexer_named(&program)
    {
        add(kind, Likely, format!("TERM_PROGRAM names {kind}"));
    }
    markers
}

fn multiplexer_named(program: &str) -> Option<Mux> {
    match program.to_ascii_lowercase().as_str() {
        "tmux" => Some(Mux::Tmux),
        "herdr" => Some(Mux::Herdr),
        "rex" => Some(Mux::Rex),
        "zellij" => Some(Mux::Zellij),
        _ => None,
    }
}

/// The multiplexers that `TERM` allows. It crosses ssh, so after a login it can
/// describe a multiplexer at the other end.
pub(crate) fn multiplexers_from_term(viewpoint: &Viewpoint<'_, impl System>) -> Vec<Marker> {
    let Some(term) = viewpoint.variable("TERM") else {
        return Vec::new();
    };
    let marker = |kind, certainty, observation: &str| Marker {
        kind,
        certainty,
        observation: observation.into(),
    };
    if term == "xterm-rex" {
        return vec![marker(Mux::Rex, Likely, "TERM is made for Rex")];
    }
    match first_part(&term) {
        "tmux" => vec![marker(Mux::Tmux, Likely, "TERM is made for tmux")],
        // tmux used this name for years.
        "screen" => {
            let observation = "TERM is made for GNU Screen, and tmux uses it too";
            vec![
                marker(Mux::Screen, Hint, observation),
                marker(Mux::Tmux, Hint, observation),
            ]
        }
        _ => Vec::new(),
    }
}

/// Claims about which terminal this is.
pub(crate) fn claim_terminal(viewpoint: &Viewpoint<'_, impl System>, claims: &mut Claims<Term>) {
    // Every terminal sets TERM, so a special value names the nearest one.
    if let Some(term) = viewpoint.variable("TERM")
        && let Some(kind) = terminal_from_term(&term)
    {
        claims.claim(
            kind,
            Likely,
            Source::Environment,
            format!("TERM is made for {kind}"),
        );
    }
    if let Some(kind) = viewpoint
        .variable("TERM_PROGRAM")
        .and_then(|name| terminal_named(&name))
    {
        claims.claim(
            kind,
            Hint,
            Source::Environment,
            format!("TERM_PROGRAM names {kind}"),
        );
    }
    if viewpoint
        .variable("LC_TERMINAL")
        .is_some_and(|name| name.eq_ignore_ascii_case("iterm2"))
    {
        claims.claim(
            Term::ITerm2,
            Hint,
            Source::Environment,
            "LC_TERMINAL names iTerm2",
        );
    }
    if viewpoint
        .variable("TERMINAL_EMULATOR")
        .is_some_and(|name| name.starts_with("JetBrains"))
    {
        claims.claim(
            Term::JetBrains,
            Hint,
            Source::Environment,
            "TERMINAL_EMULATOR names JetBrains",
        );
    }
    for (name, kind) in [
        ("KITTY_WINDOW_ID", Term::Kitty),
        ("GHOSTTY_RESOURCES_DIR", Term::Ghostty),
        ("WEZTERM_EXECUTABLE", Term::WezTerm),
        ("ALACRITTY_WINDOW_ID", Term::Alacritty),
        ("KONSOLE_VERSION", Term::Konsole),
        ("GNOME_TERMINAL_SCREEN", Term::GnomeTerminal),
        ("WT_SESSION", Term::WindowsTerminal),
        ("XTERM_VERSION", Term::Xterm),
    ] {
        if viewpoint.variable(name).is_some() {
            claims.claim(kind, Hint, Source::Environment, format!("{name} is set"));
        }
    }
    // It names only the engine, and programs that a VTE terminal starts inherit it, also
    // other terminals. So it counts only if nothing else names one.
    if viewpoint.variable(VTE_VERSION).is_some() {
        let observation = format!("{VTE_VERSION} is set");
        if claims.is_undecided() {
            claims.claim(Term::Vte, Hint, Source::Environment, observation);
        } else {
            claims.note(Source::Environment, observation);
        }
    }
}

fn terminal_from_term(term: &str) -> Option<Term> {
    match term {
        "xterm-kitty" => return Some(Term::Kitty),
        "xterm-ghostty" => return Some(Term::Ghostty),
        "linux" => return Some(Term::LinuxConsole),
        _ => {}
    }
    match first_part(term) {
        "alacritty" => Some(Term::Alacritty),
        "contour" => Some(Term::Contour),
        "foot" => Some(Term::Foot),
        "ghostty" => Some(Term::Ghostty),
        "konsole" => Some(Term::Konsole),
        "mlterm" => Some(Term::Mlterm),
        "rio" => Some(Term::Rio),
        "st" => Some(Term::St),
        "wezterm" => Some(Term::WezTerm),
        _ => None,
    }
}

/// `foot` of `foot-extra`, `screen` of `screen.xterm-256color`.
fn first_part(term: &str) -> &str {
    term.split(['-', '.']).next().unwrap_or(term)
}

fn terminal_named(program: &str) -> Option<Term> {
    match program.to_ascii_lowercase().as_str() {
        "apple_terminal" => Some(Term::AppleTerminal),
        "contour" => Some(Term::Contour),
        "ghostty" => Some(Term::Ghostty),
        "hyper" => Some(Term::Hyper),
        "iterm.app" | "iterm2" => Some(Term::ITerm2),
        "kitty" => Some(Term::Kitty),
        "mintty" => Some(Term::Mintty),
        "orca" => Some(Term::Orca),
        "rio" => Some(Term::Rio),
        "vscode" => Some(Term::VsCode),
        "warpterminal" => Some(Term::Warp),
        "wezterm" => Some(Term::WezTerm),
        "zed" => Some(Term::Zed),
        _ => None,
    }
}

/// `TERM_PROGRAM_VERSION`, if `TERM_PROGRAM` names this terminal.
pub(crate) fn terminal_version(
    viewpoint: &Viewpoint<'_, impl System>,
    kind: Term,
) -> Option<String> {
    let program = viewpoint.variable("TERM_PROGRAM")?;
    (terminal_named(&program) == Some(kind))
        .then(|| program_version(viewpoint))
        .flatten()
}

/// The version of VTE, as the number that it also gives when it is asked: 7600 is 0.76.0.
pub(crate) fn vte_version(viewpoint: &Viewpoint<'_, impl System>) -> Option<String> {
    plain_text(&viewpoint.variable(VTE_VERSION)?)
}

/// `TERM_PROGRAM_VERSION`, if `TERM_PROGRAM` names this multiplexer.
pub(crate) fn multiplexer_version(
    viewpoint: &Viewpoint<'_, impl System>,
    kind: Mux,
) -> Option<String> {
    let program = viewpoint.variable("TERM_PROGRAM")?;
    (multiplexer_named(&program) == Some(kind))
        .then(|| program_version(viewpoint))
        .flatten()
}

fn program_version(viewpoint: &Viewpoint<'_, impl System>) -> Option<String> {
    viewpoint
        .variable(TERM_PROGRAM_VERSION)
        .and_then(|version| plain_text(&version))
}

/// Text from outside, only if it is short and safe to print.
pub(crate) fn plain_text(text: &str) -> Option<String> {
    let text = text.trim();
    let safe = !text.is_empty()
        && text.len() <= MAX_VERSION_LENGTH
        && text.bytes().all(|byte| (b' '..=b'~').contains(&byte));
    safe.then(|| text.to_owned())
}

/// What the variables of an ssh login say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SshLogin {
    /// The variable that was found.
    pub(crate) variable: &'static str,
    /// The address of the other end, if it can be read.
    pub(crate) peer: Option<IpAddr>,
    /// Both ends have the same address, so this can be a login to the same
    /// machine, or the end of a tunnel.
    pub(crate) same_address: bool,
    /// The connection as the other end sees it.
    pub(crate) connection: Option<TcpConnection>,
}

/// Reads the variables that ssh servers set.
pub(crate) fn ssh_login(viewpoint: &Viewpoint<'_, impl System>) -> Option<SshLogin> {
    let variable = ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]
        .into_iter()
        .find(|name| viewpoint.variable(name).is_some())?;
    let (mut peer, mut own) = (None, None);
    let mut connection = None;
    if variable != "SSH_TTY" {
        // SSH_CONNECTION: peer, its port, own address, own port.
        let text = viewpoint.variable(variable).unwrap_or_default();
        let parts: Vec<&str> = text.split_whitespace().collect();
        peer = parts.first().and_then(|part| address(part));
        own = parts.get(2).and_then(|part| address(part));
        let end = |address: Option<IpAddr>, port: usize| {
            let port = parts.get(port)?.parse().ok()?;
            Some(SocketAddr::new(address?, port))
        };
        connection = end(peer, 1)
            .zip(end(own, 3))
            .map(|(local, remote)| TcpConnection { local, remote });
    }
    let same_address = peer.is_some_and(|peer| peer.is_loopback() || own == Some(peer));
    Some(SshLogin {
        variable,
        peer,
        same_address,
        connection,
    })
}

/// Reads an address, without the interface name of `fe80::1%en0`.
fn address(text: &str) -> Option<IpAddr> {
    let address = text.split('%').next()?;
    Some(address.parse::<IpAddr>().ok()?.to_canonical())
}

/// Whether this is a GitHub Codespace.
pub(crate) fn is_codespace(viewpoint: &Viewpoint<'_, impl System>) -> bool {
    viewpoint.variable("CODESPACES").as_deref() == Some("true")
}

/// ssh forwards X11 windows through a display on this machine, from number 10.
pub(crate) fn has_forwarded_display(viewpoint: &Viewpoint<'_, impl System>) -> bool {
    viewpoint.variable("DISPLAY").is_some_and(|display| {
        display
            .rsplit_once(':')
            .is_some_and(|(host, _)| !host.is_empty() && !host.starts_with('/') && host != "unix")
    })
}

/// Whether this program can open windows on this machine. Every program that a terminal
/// window starts can, but a login over ssh usually can't.
pub(crate) fn has_display_here(viewpoint: &Viewpoint<'_, impl System>) -> bool {
    viewpoint.variable("WAYLAND_DISPLAY").is_some()
        || viewpoint.variable("DISPLAY").is_some() && !has_forwarded_display(viewpoint)
}

/// Claims about colors. Terminals can only be asked about this in part.
pub(crate) fn claim_colors(viewpoint: &Viewpoint<'_, impl System>, claims: &mut Claims<Colors>) {
    let term = viewpoint.variable("TERM").unwrap_or_default();
    if term == "dumb" {
        claims.claim(
            Colors::Monochrome,
            Likely,
            Source::Environment,
            "TERM is dumb",
        );
        return;
    }
    let announced = viewpoint
        .variable("COLORTERM")
        .is_some_and(|value| matches!(value.as_str(), "truecolor" | "24bit"));
    if announced {
        claims.claim(
            Colors::TrueColor,
            Hint,
            Source::Environment,
            "COLORTERM announces 24-bit color",
        );
    }
    if term.ends_with("-direct") {
        claims.claim(
            Colors::TrueColor,
            Likely,
            Source::Environment,
            "TERM announces 24-bit color",
        );
    }
    if term.contains("256color") {
        let observation = "TERM announces 256 colors";
        if announced {
            // It means "at least 256", so it doesn't disagree.
            claims.note(Source::Environment, observation);
        } else {
            claims.claim(Colors::Palette256, Hint, Source::Environment, observation);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::FakeSystem;

    fn login_of(system: &FakeSystem) -> Option<SshLogin> {
        ssh_login(&Viewpoint::this_program(system))
    }

    fn login(connection: &str) -> SshLogin {
        login_of(&FakeSystem::linux().variable("SSH_CONNECTION", connection)).expect("a login")
    }

    #[test]
    fn the_peer_of_an_ssh_login_is_read() {
        let found = login("192.0.2.7 50000 198.51.100.1 22");
        assert_eq!(found.peer, "192.0.2.7".parse().ok());
        assert!(!found.same_address);
        assert_eq!(
            login("fe80::1%en0 50000 fe80::2%en0 22").peer,
            "fe80::1".parse().ok()
        );
    }

    #[test]
    fn a_login_to_the_same_address_is_noticed() {
        assert!(login("127.0.0.1 50000 127.0.0.1 22").same_address);
        assert!(login("::1 50000 ::1 22").same_address);
        assert!(login("::ffff:127.0.0.1 50000 ::ffff:127.0.0.1 22").same_address);
        assert!(login("192.0.2.7 50000 192.0.2.7 22").same_address);
    }

    #[test]
    fn an_unreadable_connection_is_still_a_login() {
        let found = login("nonsense");
        assert_eq!((found.peer, found.same_address), (None, false));
        assert_eq!(login_of(&FakeSystem::linux()), None);
        assert_eq!(
            login_of(&FakeSystem::linux().variable("SSH_CONNECTION", "")),
            None
        );
    }

    #[test]
    fn versions_that_are_not_plain_text_are_dropped() {
        let version = |text: &str| {
            let system = FakeSystem::linux()
                .variable("TERM_PROGRAM", "ghostty")
                .variable("TERM_PROGRAM_VERSION", text);
            terminal_version(&Viewpoint::this_program(&system), Term::Ghostty)
        };
        assert_eq!(version("1.3.0").as_deref(), Some("1.3.0"));
        assert_eq!(version("1.3\x1b]0;title\x07"), None);
        assert_eq!(version(&"9".repeat(100)), None);
    }

    #[test]
    fn a_version_belongs_only_to_the_program_that_set_it() {
        let system = FakeSystem::linux()
            .variable("TERM_PROGRAM", "tmux")
            .variable("TERM_PROGRAM_VERSION", "3.7");
        assert_eq!(
            terminal_version(&Viewpoint::this_program(&system), Term::Ghostty),
            None
        );
        assert_eq!(
            multiplexer_version(&Viewpoint::this_program(&system), Mux::Tmux).as_deref(),
            Some("3.7")
        );
    }

    #[test]
    fn a_local_display_is_not_forwarded() {
        let display = |value| {
            let system = FakeSystem::linux().variable("DISPLAY", value);
            has_forwarded_display(&Viewpoint::this_program(&system))
        };
        assert!(display("localhost:10.0"));
        assert!(!display(":0"));
        assert!(!display("unix:0"));
        assert!(!display("/private/tmp/launchd.example/org.xquartz:0"));
    }
}
