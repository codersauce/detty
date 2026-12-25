//! Names that terminals and multiplexers give when they are asked (XTVERSION).

use crate::{
    environment::plain_text,
    fact::Certainty::{self, Certain, Hint},
    report::{MultiplexerKind as Mux, TerminalKind as Term},
};

/// Who answered, and its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) name: Name,
    pub(crate) version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Name {
    Terminal(Term),
    Multiplexer(Mux),
}

impl Identity {
    /// How sure this is, and what was seen, if it didn't simply say its name.
    pub(crate) fn seen(&self) -> (Certainty, Option<&'static str>) {
        if self.name == Name::Multiplexer(Mux::HerdrCore) {
            let seen =
                "it says that it is Ghostty, with a version that only herdr-core is known for";
            return (Hint, Some(seen));
        }
        (Certain, None)
    }
}

/// Reads `ghostty 1.3.0`, `kitty(0.35.1)` and similar.
pub(crate) fn parse(text: &str) -> Option<Identity> {
    let text = plain_text(text)?;
    let end = text.find([' ', '(']).unwrap_or(text.len());
    let (name, version) = text.split_at(end);
    let name = match name.to_ascii_lowercase().as_str() {
        "alacritty" => Name::Terminal(Term::Alacritty),
        "contour" => Name::Terminal(Term::Contour),
        "foot" => Name::Terminal(Term::Foot),
        "ghostty" => Name::Terminal(Term::Ghostty),
        "iterm2" => Name::Terminal(Term::ITerm2),
        "kitty" => Name::Terminal(Term::Kitty),
        "konsole" => Name::Terminal(Term::Konsole),
        "mintty" => Name::Terminal(Term::Mintty),
        "mlterm" => Name::Terminal(Term::Mlterm),
        "rio" => Name::Terminal(Term::Rio),
        "rxvt-unicode" => Name::Terminal(Term::Urxvt),
        "vte" => Name::Terminal(Term::Vte),
        "wezterm" => Name::Terminal(Term::WezTerm),
        "xterm" => Name::Terminal(Term::Xterm),
        "herdr" => Name::Multiplexer(Mux::Herdr),
        "rex" => Name::Multiplexer(Mux::Rex),
        "tmux" => Name::Multiplexer(Mux::Tmux),
        "zellij" => Name::Multiplexer(Mux::Zellij),
        _ => return None,
    };
    let version = version.trim_matches([' ', '(', ')']);
    // herdr-core takes the name of Ghostty, and the version from the source of Ghostty's
    // engine. Ghostty itself has a commit after that: `1.3.2-dev+0000000`.
    if name == Name::Terminal(Term::Ghostty) && version.ends_with("-dev") {
        return Some(Identity {
            name: Name::Multiplexer(Mux::HerdrCore),
            version: None,
        });
    }
    Some(Identity {
        name,
        version: (!version.is_empty()).then(|| version.to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_to_write_a_version_are_read() {
        let read = |text| parse(text).map(|found| (found.name, found.version));
        assert_eq!(
            read("kitty(0.35.1)"),
            Some((Name::Terminal(Term::Kitty), Some("0.35.1".into())))
        );
        assert_eq!(
            read("tmux 3.7c"),
            Some((Name::Multiplexer(Mux::Tmux), Some("3.7c".into())))
        );
        assert_eq!(
            read("VTE(7600)"),
            Some((Name::Terminal(Term::Vte), Some("7600".into())))
        );
        assert_eq!(read("foot"), Some((Name::Terminal(Term::Foot), None)));
    }

    #[test]
    fn herdr_core_is_told_from_ghostty_by_its_version() {
        let name = |text| parse(text).map(|found| found.name);
        let ghostty = Some(Name::Terminal(Term::Ghostty));
        for text in [
            "ghostty",
            "ghostty 1.3.1",
            "ghostty 1.3.2-main+e3ebb1d1b",
            "ghostty 1.3.2-dev+0000000",
            "ghostty 1.4.1-dev+e3ebb1d-nix",
        ] {
            assert_eq!(name(text), ghostty, "{text}");
        }
        let found = parse("ghostty 1.3.2-dev").expect("a name");
        assert_eq!(found.name, Name::Multiplexer(Mux::HerdrCore));
        assert_eq!(found.version, None, "it is the version of the engine");
        assert_eq!(found.seen().0, Hint);
    }

    #[test]
    fn unknown_and_unsafe_names_are_dropped() {
        assert_eq!(parse("something 1.0"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("kitty(\x1b]0;x\x07)"), None);
    }
}
