//! Names that terminals and multiplexers give when they are asked (XTVERSION).

use crate::{
    environment::plain_text,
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
    fn unknown_and_unsafe_names_are_dropped() {
        assert_eq!(parse("something 1.0"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("kitty(\x1b]0;x\x07)"), None);
    }
}
