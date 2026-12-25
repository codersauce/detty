//! What is known about terminals that can't be asked, or whose answer misleads.
//!
//! Every entry rests on the terminal's own source or documentation, or on a program
//! that works around it. They are listed in `docs/DESIGN.md`. A terminal that isn't
//! here is unknown, not unsupported.

use crate::{
    fact::{
        Certainty::{Certain, Likely},
        Claims, Fact, Source,
    },
    identity::Name,
    probe::Question,
    report::{
        CellSize, Colors, Layer, Multiplexer, MultiplexerKind, Passthrough, Report, Screen,
        Support, TerminalKind,
    },
};

/// The first version of kitty with Unicode placeholders.
const KITTY_WITH_PLACEHOLDERS: (u32, u32) = (0, 28);

/// Whether this terminal is built with VTE, and says only that when it is asked.
pub(crate) const fn is_built_with_vte(kind: TerminalKind) -> bool {
    matches!(
        kind,
        TerminalKind::GnomeTerminal | TerminalKind::Xfce4Terminal
    )
}

/// Whether Kitty images can be placed with Unicode characters.
pub(crate) fn placeholders(name: Name, version: Option<&str>) -> Option<Support> {
    match name {
        Name::Terminal(TerminalKind::Kitty) => {
            let is_older = version
                .and_then(major_and_minor)
                .is_some_and(|version| version < KITTY_WITH_PLACEHOLDERS);
            Some(if is_older { Support::No } else { Support::Yes })
        }
        Name::Terminal(TerminalKind::Ghostty) => Some(Support::Yes),
        // They accept Kitty images, but not this way to place them.
        Name::Terminal(
            TerminalKind::Contour
            | TerminalKind::ITerm2
            | TerminalKind::Konsole
            | TerminalKind::WezTerm,
        )
        | Name::Multiplexer(MultiplexerKind::Zellij) => Some(Support::No),
        _ => None,
    }
}

/// Whether the terminal draws images with the iTerm2 protocol.
fn iterm2_images(name: Name) -> Option<Support> {
    matches!(
        name,
        Name::Terminal(TerminalKind::ITerm2 | TerminalKind::Mintty | TerminalKind::WezTerm)
    )
    .then_some(Support::Yes)
}

/// Whether the terminal shows links. Terminals ignore them if they can't, so a wrong
/// "no" would cost more than an "unknown", and the others are unknown. So is VTE, where
/// each terminal has to turn them on.
fn hyperlinks(name: Name) -> Option<Support> {
    matches!(
        name,
        Name::Terminal(
            TerminalKind::Alacritty
                | TerminalKind::Foot
                | TerminalKind::Ghostty
                | TerminalKind::GnomeTerminal
                | TerminalKind::Hyper
                | TerminalKind::ITerm2
                | TerminalKind::Kitty
                | TerminalKind::Mintty
                | TerminalKind::Orca
                | TerminalKind::Rio
                | TerminalKind::VsCode
                | TerminalKind::WezTerm
                | TerminalKind::WindowsTerminal
                | TerminalKind::Xfce4Terminal
        )
    )
    .then_some(Support::Yes)
}

/// Adds what is known about the nearest terminal and can't be asked.
pub(crate) fn add_to(report: &mut Report) {
    let name = report.nearest_name().map(|(name, _)| name);
    let can = &mut report.capabilities;
    if can.cell.value().is_some_and(|size| is_made_up(*size, name)) {
        can.cell = made_up();
        can.window
            .change(|size| (size.pixel_width, size.pixel_height) = (0, 0));
    }
    add(&mut can.iterm2_images, name.and_then(iterm2_images));
    // A multiplexer tells about links itself.
    if !matches!(name, Some(Name::Multiplexer(_))) {
        add(&mut can.hyperlinks, name.and_then(hyperlinks));
    }
    // They don't say so in any variable, and don't know the question.
    if matches!(
        name,
        Some(Name::Terminal(
            TerminalKind::WindowsConsole | TerminalKind::WindowsTerminal
        ))
    ) && can.colors.value() != Some(&Colors::TrueColor)
    {
        can.colors.weigh(Fact::known(
            Colors::TrueColor,
            Likely,
            Source::KnownTerminals,
            "this kind of terminal is known for it",
        ));
    }
}

fn add(fact: &mut Fact<Support>, support: Option<Support>) {
    if fact.value().is_some() {
        return;
    }
    *fact = match support {
        Some(support) => known(support, "this kind of terminal is known for it"),
        None => Claims::new().decide("it can't be asked, and nothing is known about it"),
    };
}

/// What tmux passes on, unless another multiplexer around it has a say too.
pub(crate) fn passed_on(fact: Fact<Support>, screens: &Fact<Vec<Screen>>) -> Fact<Support> {
    let is_multiplexer = |layer: &Layer| matches!(layer, Layer::Multiplexer(_));
    let mut screens = screens.value().into_iter().flatten();
    if fact.value() == Some(&Support::Yes)
        && screens.any(|screen| screen.path.iter().any(is_multiplexer))
    {
        return Claims::new().decide("another multiplexer is in between");
    }
    fact
}

/// Whether this is the size that tmux uses when no terminal has told it one
/// (`DEFAULT_XPIXEL` and `DEFAULT_YPIXEL` in its source).
pub(crate) fn is_made_up(size: CellSize, name: Option<Name>) -> bool {
    let is_tmux = matches!(name, Some(Name::Multiplexer(MultiplexerKind::Tmux)));
    is_tmux && (size.width, size.height) == (16, 32)
}

/// The answer in that case.
pub(crate) fn made_up() -> Fact<CellSize> {
    Claims::new().decide("tmux says 16x32 pixels, which it uses when no terminal has told it")
}

/// Whether this list of features (DA1) is that of the Windows console as it sits between
/// programs and terminals (ConPTY). It answers for the terminal, and before it.
///
/// As a window of its own, it adds a 1 (132 columns). Windows Terminal since 1.22 lets the
/// terminal answer, which adds a 4 (Sixel). Windows 10 says `1;0` in both cases.
pub(crate) fn is_console_in_between(attributes: &[u16]) -> bool {
    attributes.starts_with(&[61, 6, 7]) || attributes == [1, 0]
}

/// Whether this list of features is that of the Windows console as a window of its own.
pub(crate) fn is_console_window(attributes: &[u16]) -> bool {
    attributes.starts_with(&[61, 1, 6])
}

/// Whether that console lets the terminal answer. It drops the others, together with the
/// images that they are about. Newer versions answer about synchronized output themselves.
pub(crate) const fn passes_console(question: Question) -> bool {
    matches!(
        question,
        Question::Name | Question::KittyKeyboard | Question::CellSize | Question::WindowSize
    )
}

/// Whether the terminal can tell the size of a cell in points, which are larger than
/// pixels on most screens.
pub(crate) fn tells_points(name: Option<Name>) -> bool {
    name == Some(Name::Terminal(TerminalKind::ITerm2))
}

fn major_and_minor(version: &str) -> Option<(u32, u32)> {
    let mut numbers = version.split('.').map(str::parse);
    Some((numbers.next()?.ok()?, numbers.next()?.ok()?))
}

/// Whether Kitty images with placeholders reach every screen when they are wrapped
/// for tmux.
pub(crate) fn kitty_through_tmux(
    inside: Option<&Multiplexer>,
    screens: &Fact<Vec<Screen>>,
) -> Fact<Support> {
    let Some(tmux) = inside.filter(|nearest| nearest.kind.value() == Some(&MultiplexerKind::Tmux))
    else {
        return Fact::not_asked("this is only for programs in tmux");
    };
    tmux.passthrough.and_then(|passthrough, certainty| {
        if *passthrough == Passthrough::Off {
            return Fact::known(
                Support::No,
                certainty,
                Source::Multiplexer,
                "allow-passthrough is off in this pane",
            );
        }
        screens.and_then(|screens, _| {
            if screens.is_empty() {
                return Claims::new().decide("nobody is attached");
            }
            let answers: Vec<_> = screens.iter().map(of_screen).collect();
            if answers.contains(&Some(Support::No)) {
                known(Support::No, "tmux passes it on, but not every terminal can")
            } else if answers.contains(&None) {
                Claims::new().decide("it isn't known whether every terminal can")
            } else {
                known(Support::Yes, "tmux passes it on, and every terminal can")
            }
        })
    })
}

/// The terminal of a screen, if nothing but a connection is in between.
fn of_screen(screen: &Screen) -> Option<Support> {
    let mut path = screen.path.iter();
    match path.find(|layer| !matches!(layer, Layer::Connection(_)))? {
        Layer::Terminal(terminal) => placeholders(
            Name::Terminal(*terminal.kind.value()?),
            terminal.version.value().map(String::as_str),
        ),
        _ => None,
    }
}

fn known(support: Support, observation: &str) -> Fact<Support> {
    Fact::known(support, Likely, Source::KnownTerminals, observation)
}

/// What tmux says about sequences for the terminal around it. `option` is the value
/// of `allow-passthrough`, which is empty before tmux 3.3: those pass on everything.
pub(crate) fn passthrough(option: &str) -> Option<Fact<Passthrough>> {
    let (value, observation) = match option {
        "off" => (Passthrough::Off, "allow-passthrough is off"),
        "on" => (Passthrough::VisiblePanes, "allow-passthrough is on"),
        "all" => (Passthrough::AllPanes, "allow-passthrough is all"),
        "" => (
            Passthrough::AllPanes,
            "this version has no allow-passthrough, and passes everything on",
        ),
        _ => return None,
    };
    let certainty = if option.is_empty() { Likely } else { Certain };
    Some(Fact::known(
        value,
        certainty,
        Source::Multiplexer,
        observation,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_versions_of_kitty_have_no_placeholders() {
        let kitty = |version| placeholders(Name::Terminal(TerminalKind::Kitty), version);
        assert_eq!(kitty(Some("0.27.1")), Some(Support::No));
        assert_eq!(kitty(Some("0.28.0")), Some(Support::Yes));
        assert_eq!(kitty(Some("1.0.0")), Some(Support::Yes));
        assert_eq!(kitty(None), Some(Support::Yes));
    }

    #[test]
    fn a_terminal_outside_of_the_table_is_unknown() {
        let foot = Name::Terminal(TerminalKind::Foot);
        assert_eq!(placeholders(foot, None), None);
        assert_eq!(iterm2_images(foot), None);
    }
}
