//! The result of a detection.

use std::{fmt, net::IpAddr};

use crate::{
    fact::{Answer, Fact},
    identity::Name,
    private::Private,
    probe::Round,
    system::{Platform, WindowSize},
};

/// Everything detty found, at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Report {
    /// Where this program runs.
    pub host: Host,
    /// The multiplexers this program is in, innermost first. All screens share them.
    pub inside: Vec<Multiplexer>,
    /// One screen for each client of the multiplexer, or exactly one without a
    /// multiplexer. If a multiplexer on another machine, behind a connection, has
    /// several clients, they count as one: this end can't see them.
    /// A known, empty list means that nobody is attached.
    pub screens: Fact<Vec<Screen>>,
    /// Whether the screens are on this machine, all together.
    pub locality: Fact<Overall>,
    /// What this program can use here.
    pub capabilities: Capabilities,
    /// Whether `TERM` is missing or `dumb`, so that nothing may be asked. On Windows it is
    /// normal that it is missing.
    pub(crate) dumb: bool,
    /// Who was looking, before the terminal added its own answers.
    pub(crate) found: Found,
    /// What the terminal answered, for a newer report.
    pub(crate) answers: Option<Round>,
}

impl Report {
    /// Who gets what this program writes, also at the other end of an ssh login, and
    /// its version.
    pub(crate) fn nearest_name(&self) -> Option<(Name, Option<String>)> {
        name_of(self.nearest()?)
    }

    /// The layer that gets what this program writes, and that
    /// [`capabilities`](Self::capabilities) are about: the innermost multiplexer, or
    /// else the terminal. Connections don't count. `None` if it is unknown.
    #[must_use]
    pub fn nearest(&self) -> Option<Nearest<'_>> {
        nearest(&self.inside, &self.screens)
    }

    /// Keeps what the terminal answered. A round that broke off doesn't replace one
    /// that was answered to the end.
    pub(crate) fn keep(&mut self, answers: Round) {
        if answers.is_answered() || self.answers.is_none() {
            self.answers = Some(answers);
        }
    }

    /// Adds what the terminal answered for an older report, if it still holds.
    pub(crate) fn take_answers_of(&mut self, older: &Self) {
        let Some(answers) = &older.answers else {
            return;
        };
        if self.found.nearest_kind() != older.found.nearest_kind() {
            return;
        }
        let answers = match older.nearest() {
            // tmux answers for itself, whoever is attached.
            Some(Nearest::Multiplexer(found))
                if found.kind.value() == Some(&MultiplexerKind::Tmux) =>
            {
                answers.clone().without_cell()
            }
            // The others can answer for the terminal that looked then.
            Some(Nearest::Multiplexer(_)) => return,
            _ => answers.clone(),
        };
        answers.add_to(self);
        self.answers = Some(answers);
    }
}

/// The layer that gets what a program writes. See [`Report::nearest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nearest<'a> {
    /// A multiplexer. It decides what reaches the terminals around it.
    Multiplexer(&'a Multiplexer),
    /// The terminal itself.
    Terminal(&'a Terminal),
}

/// All screens share the layer nearest to the program, so the first one that has it tells.
fn nearest<'a>(inside: &'a [Multiplexer], screens: &'a Fact<Vec<Screen>>) -> Option<Nearest<'a>> {
    if let Some(nearest) = inside.first() {
        return Some(Nearest::Multiplexer(nearest));
    }
    let mut screens = screens.value()?.iter();
    screens.find_map(|screen| {
        screen.path.iter().find_map(|layer| match layer {
            Layer::Multiplexer(multiplexer) => Some(Nearest::Multiplexer(multiplexer)),
            Layer::Terminal(terminal) => Some(Nearest::Terminal(terminal)),
            Layer::Connection(_) => None,
        })
    })
}

fn name_of(nearest: Nearest<'_>) -> Option<(Name, Option<String>)> {
    let (name, version) = match nearest {
        Nearest::Multiplexer(found) => (Name::Multiplexer(*found.kind.value()?), &found.version),
        Nearest::Terminal(found) => (Name::Terminal(*found.kind.value()?), &found.version),
    };
    Some((name, version.value().cloned()))
}

/// What [`Detector::detect_again`](crate::Detector::detect_again) compares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) inside: Vec<Multiplexer>,
    pub(crate) screens: Fact<Vec<Screen>>,
}

impl Found {
    fn nearest_kind(&self) -> Option<Name> {
        name_of(nearest(&self.inside, &self.screens)?).map(|(name, _)| name)
    }

    /// Whether nobody came or left, whatever the order in the list.
    pub(crate) fn is_like(&self, other: &Self) -> bool {
        let same_screens = match (self.screens.value(), other.screens.value()) {
            (Some(ours), Some(theirs)) => {
                let count =
                    |list: &[Screen], one| list.iter().filter(|other| *other == one).count();
                ours.len() == theirs.len()
                    && ours
                        .iter()
                        .all(|one| count(ours, one) == count(theirs, one))
            }
            _ => self.screens == other.screens,
        };
        same_screens && self.inside == other.inside
    }

    /// Whether an answer is missing only because it took too long.
    pub(crate) fn is_late(&self) -> bool {
        let late = |fact: &Fact<Locality>| matches!(fact.answer(), Answer::NotInTime { .. });
        matches!(self.screens.answer(), Answer::NotInTime { .. })
            || self
                .screens
                .value()
                .is_some_and(|screens| screens.iter().any(|screen| late(&screen.locality)))
    }
}

/// Where this program runs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Host {
    /// The operating system.
    pub platform: Platform,
    /// The name of the machine, or of the container.
    pub name: Fact<Private<String>>,
    /// The container around this program.
    pub container: Fact<Container>,
    /// What kind of machine the kernel runs on.
    pub machine: Fact<Machine>,
}

/// The container around a program.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Container {
    /// Not in a container.
    None,
    /// Docker.
    Docker,
    /// Podman.
    Podman,
    /// Kubernetes, with any runtime.
    Kubernetes,
    /// A container with another name.
    Other(String),
    /// In a container, without knowing which kind.
    Unnamed,
}

impl fmt::Display for Container {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "none",
            Self::Docker => "Docker",
            Self::Podman => "Podman",
            Self::Kubernetes => "Kubernetes",
            Self::Other(name) => name,
            Self::Unnamed => "yes, of unknown kind",
        })
    }
}

/// What kind of machine the kernel runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Machine {
    /// A computer without a hypervisor under it.
    Physical,
    /// A virtual machine, with the name of the product if it is known.
    Virtual(Option<String>),
    /// Windows Subsystem for Linux: its own kernel, on the user's computer.
    Wsl,
}

impl fmt::Display for Machine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Physical => f.write_str("physical"),
            Self::Virtual(None) => f.write_str("virtual"),
            Self::Virtual(Some(product)) => write!(f, "virtual ({product})"),
            Self::Wsl => f.write_str("WSL"),
        }
    }
}

/// One terminal that shows this program.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Screen {
    /// The way from this program, or from the first multiplexer around it, to the
    /// terminal. It ends early at a multiplexer that doesn't tell who is attached.
    pub path: Vec<Layer>,
    /// Whether the terminal is on this machine.
    pub locality: Fact<Locality>,
    /// Whether a path written by this program opens the same file for the terminal.
    pub shares_files: Fact<bool>,
}

/// One step on the way to the terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Layer {
    /// A program that keeps sessions and shows them to its clients.
    Multiplexer(Multiplexer),
    /// A connection from another machine.
    Connection(Connection),
    /// The terminal itself. Nothing comes after it.
    Terminal(Terminal),
}

/// A program that keeps sessions and shows them to its clients.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Multiplexer {
    /// Which one.
    pub kind: Fact<MultiplexerKind>,
    /// Its version, in its own words.
    pub version: Fact<String>,
    /// Whether it passes sequences on to the terminal around it, if they are wrapped
    /// (`allow-passthrough` in tmux). Kitty and iTerm2 images need this in tmux.
    pub passthrough: Fact<Passthrough>,
}

/// A connection from another machine.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Connection {
    /// How it was made.
    pub transport: Fact<Transport>,
    /// The address at the other end. That may be a hop, not the last machine.
    pub peer: Fact<Private<IpAddr>>,
    /// The name of the machine at the other end.
    pub peer_name: Fact<Private<String>>,
}

/// The terminal that draws the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Terminal {
    /// Which one.
    pub kind: Fact<TerminalKind>,
    /// Its version, in its own words.
    pub version: Fact<String>,
}

/// Whether one screen is on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Locality {
    /// The terminal runs on the same machine as this program.
    Local,
    /// The terminal runs on another machine.
    Remote,
}

impl fmt::Display for Locality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Local => "local",
            Self::Remote => "remote",
        })
    }
}

/// Whether the screens are on this machine, all together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Overall {
    /// All of them are.
    Local,
    /// None of them is.
    Remote,
    /// Some are and some aren't.
    Mixed,
}

impl From<Locality> for Overall {
    fn from(locality: Locality) -> Self {
        match locality {
            Locality::Local => Self::Local,
            Locality::Remote => Self::Remote,
        }
    }
}

impl fmt::Display for Overall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Mixed => "mixed",
        })
    }
}

/// What this program can use, as answered by the layer nearest to it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Capabilities {
    /// How many colors are accepted.
    pub colors: Fact<Colors>,
    /// The window size in cells and, if known, in pixels.
    pub window: Fact<WindowSize>,
    /// The size of one cell in pixels.
    pub cell: Fact<CellSize>,
    /// Images with the Kitty protocol.
    pub kitty_graphics: Fact<Support>,
    /// Kitty images placed with Unicode characters, which survive multiplexers.
    pub kitty_placeholders: Fact<Support>,
    /// Kitty images placed with Unicode characters, from inside tmux, when the
    /// sequences are wrapped for its passthrough. The other answers are about
    /// sequences that aren't wrapped.
    pub kitty_through_tmux: Fact<Support>,
    /// Images with the iTerm2 protocol.
    ///
    /// Behind the Windows console (ConPTY), as in Git Bash, the image can appear in the
    /// wrong place. Probably the console passes it on at once, but moves the cursor later.
    /// There, [`Reaction::Intercepted`](crate::Reaction::Intercepted) is the reaction to
    /// [`Question::KittyGraphics`](crate::Question::KittyGraphics).
    pub iterm2_images: Fact<Support>,
    /// Images with Sixel.
    pub sixel: Fact<Support>,
    /// The Kitty keyboard protocol.
    pub kitty_keyboard: Fact<Support>,
    /// Setting the clipboard (OSC 52). Many terminals can, but don't tell. A user can
    /// have forbidden it.
    pub clipboard: Fact<Support>,
    /// Links on text (OSC 8).
    pub hyperlinks: Fact<Support>,
    /// Updates drawn in one step (mode 2026).
    pub synchronized_output: Fact<Support>,
}

/// Whether something can be used. "Unknown" is not here on purpose: see [`Fact`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Support {
    /// It can.
    Yes,
    /// It can't.
    No,
}

impl fmt::Display for Support {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Yes => "supported",
            Self::No => "unsupported",
        })
    }
}

/// How many colors are accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Colors {
    /// None at all.
    Monochrome,
    /// The palette of 256.
    Palette256,
    /// 24 bits.
    TrueColor,
}

impl fmt::Display for Colors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Monochrome => "none",
            Self::Palette256 => "256",
            Self::TrueColor => "24-bit",
        })
    }
}

/// The size of one cell in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellSize {
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
}

/// Defines an enum whose variants have a name to show.
macro_rules! named {
    ($(#[$meta:meta])* $kind:ident { $($variant:ident => $name:literal,)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $kind {
            $(#[doc = $name] $variant,)*
        }

        impl fmt::Display for $kind {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self { $(Self::$variant => $name,)* })
            }
        }
    };
}

named! {
    /// Which multiplexer.
    MultiplexerKind {
        Tmux => "tmux",
        Screen => "GNU Screen",
        Zellij => "Zellij",
        Herdr => "herdr",
        HerdrCore => "herdr-core",
        Rex => "Rex",
        WezTermMux => "WezTerm multiplexer",
        Abduco => "abduco",
        Dtach => "dtach",
    }
}

named! {
    /// Which panes can send sequences through a multiplexer.
    Passthrough {
        Off => "off",
        VisiblePanes => "visible panes",
        AllPanes => "all panes",
    }
}

named! {
    /// How a connection was made.
    Transport {
        Ssh => "ssh",
        Mosh => "mosh",
        EternalTerminal => "Eternal Terminal",
        Browser => "a browser",
        Codespaces => "GitHub Codespaces",
        Tailscale => "Tailscale",
        Tcp => "TCP",
        Pairing => "a paired device",
    }
}

named! {
    /// Which terminal.
    ///
    /// [`Vte`](Self::Vte) is an engine that many terminals are built with. It is the answer
    /// only if nothing tells which of them this is.
    TerminalKind {
        Alacritty => "Alacritty",
        AppleTerminal => "Apple Terminal",
        Contour => "Contour",
        Foot => "foot",
        Ghostty => "Ghostty",
        GnomeTerminal => "GNOME Terminal",
        Hyper => "Hyper",
        ITerm2 => "iTerm2",
        JetBrains => "JetBrains terminal",
        Kitty => "kitty",
        Konsole => "Konsole",
        LinuxConsole => "Linux console",
        Mintty => "mintty",
        Mlterm => "mlterm",
        Orca => "Orca",
        Rex => "Rex app",
        Rio => "Rio",
        St => "st",
        Urxvt => "rxvt-unicode",
        VsCode => "VS Code",
        Vte => "VTE terminal",
        Warp => "Warp",
        WezTerm => "WezTerm",
        WindowsConsole => "Windows console",
        WindowsTerminal => "Windows Terminal",
        Xfce4Terminal => "Xfce Terminal",
        Xterm => "xterm",
        Zed => "Zed",
    }
}
