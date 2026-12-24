//! Questions to the terminal.
//!
//! The engine here has no input, output or clock: it gives the bytes to write and
//! takes the bytes that were read. [`Detector::ask_terminal`](crate::Detector::ask_terminal)
//! is the loop around it.

mod scanner;

use scanner::{IMAGE_ID, Reply, Scanner, TRUE_COLOR_NAMES};

use crate::{
    fact::{
        Certainty::{Certain, Hint, Likely},
        Claims, Fact, Source,
    },
    identity::{self, Name},
    report::{CellSize, Colors, Layer, MultiplexerKind, Report, Screen, Support, TerminalKind},
};

/// Something the terminal can be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Question {
    /// Its name and version (XTVERSION).
    Name,
    /// Images with the Kitty protocol.
    KittyGraphics,
    /// The Kitty keyboard protocol.
    KittyKeyboard,
    /// The size of a cell in pixels.
    CellSize,
    /// Updates drawn in one step (mode 2026).
    SynchronizedOutput,
    /// 24-bit color (XTGETTCAP).
    TrueColor,
    /// Its features (DA1). Asked last: every terminal answers it, so nothing comes
    /// after its reply. It also announces Sixel.
    Attributes,
}

impl Question {
    const ALL: [Self; 7] = [
        Self::Name,
        Self::KittyGraphics,
        Self::KittyKeyboard,
        Self::CellSize,
        Self::SynchronizedOutput,
        Self::TrueColor,
        Self::Attributes,
    ];

    fn bytes(self) -> String {
        match self {
            Self::Name => "\x1b[>0q".into(),
            // One pixel that is checked and not kept.
            Self::KittyGraphics => {
                format!("\x1b_Gi={IMAGE_ID},s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\")
            }
            Self::KittyKeyboard => "\x1b[?u".into(),
            Self::CellSize => "\x1b[16t".into(),
            Self::SynchronizedOutput => "\x1b[?2026$p".into(),
            // Two questions, because some terminals refuse both if one is unknown.
            Self::TrueColor => TRUE_COLOR_NAMES
                .map(|name| format!("\x1bP+q{name}\x1b\\"))
                .concat(),
            Self::Attributes => "\x1b[c".into(),
        }
    }
}

/// How the terminal reacted to a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reaction {
    /// It answered, and yes, it can.
    Confirmed,
    /// It answered, and no, it can't.
    Refused,
    /// It answered later questions, but not this one.
    Silent,
    /// The time was over. A reply can still arrive.
    Outstanding,
    /// It wasn't asked.
    NotAsked,
}

/// What came out of asking.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Asked {
    /// Everything that was read and isn't a reply: what the user typed, unchanged
    /// and in order, even if it ends in the middle of a sequence.
    pub typed: Vec<u8>,
    /// Questions whose reply can still arrive, and would then look like typed text.
    /// Empty if the terminal answered to the end.
    pub outstanding: Vec<Question>,
    /// Why reading or writing stopped early, if it did. What was typed until then
    /// is in `typed`.
    pub failure: Option<std::io::ErrorKind>,
    reactions: Vec<(Question, Reaction)>,
}

impl Asked {
    /// How the terminal reacted to this question.
    #[must_use]
    pub fn reaction(&self, question: Question) -> Reaction {
        self.reactions
            .iter()
            .find(|(asked, _)| *asked == question)
            .map_or(Reaction::NotAsked, |(_, reaction)| *reaction)
    }
}

/// One round of questions, for programs that read their input themselves.
///
/// ```
/// # let mut report = detty::Detector::new().detect_quickly();
/// let mut probe = detty::Probe::new(&report);
/// let questions = probe.questions(); // Write these to the terminal.
/// # let input = b"q\x1b[?62;4c";
/// let mut typed = probe.feed(input); // Give it what was read, until it is complete.
/// if probe.is_complete() {
///     typed.extend(probe.finish(&mut report).typed);
/// }
/// ```
#[derive(Debug)]
pub struct Probe {
    asked: Vec<Question>,
    skipped: Option<&'static str>,
    scanner: Scanner,
    replies: Vec<Reply>,
}

impl Probe {
    /// Chooses the questions for the terminal in this report. A terminal that would
    /// show them as text isn't asked.
    #[must_use]
    pub fn new(report: &Report) -> Self {
        let skipped = reason_to_skip(report);
        Self {
            asked: match skipped {
                Some(_) => Vec::new(),
                None => Question::ALL.to_vec(),
            },
            skipped,
            scanner: Scanner::default(),
            replies: Vec::new(),
        }
    }

    /// A probe that asks nothing, with the reason.
    pub(crate) fn skipping(why: &'static str) -> Self {
        Self {
            asked: Vec::new(),
            skipped: Some(why),
            scanner: Scanner::default(),
            replies: Vec::new(),
        }
    }

    /// The bytes to write, once. Empty if this terminal shouldn't be asked.
    #[must_use]
    pub fn questions(&self) -> Vec<u8> {
        self.asked
            .iter()
            .flat_map(|question| question.bytes().into_bytes())
            .collect()
    }

    /// Takes bytes that were read. Returns those that aren't replies, unchanged and
    /// in order. A sequence that could still become a reply is held back.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.scanner.feed(bytes, &mut self.replies)
    }

    /// Whether the last reply is there, so that no other can follow.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.asked.is_empty()
            || self
                .replies
                .iter()
                .any(|reply| matches!(reply, Reply::Attributes(_)))
    }

    /// Ends the round and adds the answers to the report. The returned `typed`
    /// has only the bytes that [`feed`](Self::feed) held back.
    pub fn finish(mut self, report: &mut Report) -> Asked {
        let complete = self.is_complete();
        let reactions: Vec<_> = self
            .asked
            .iter()
            .map(|question| (*question, self.reaction(*question, complete)))
            .collect();
        let asked = Asked {
            typed: self.scanner.finish(),
            outstanding: reactions
                .iter()
                .filter(|(_, reaction)| *reaction == Reaction::Outstanding)
                .map(|(question, _)| *question)
                .collect(),
            failure: None,
            reactions,
        };
        self.add_to(report, &asked);
        asked
    }

    /// The first reply counts, if one comes twice.
    fn reaction(&self, question: Question, complete: bool) -> Reaction {
        // Asked under two names, and one is enough.
        if question == Question::TrueColor && self.replies.contains(&Reply::TrueColor(true)) {
            return Reaction::Confirmed;
        }
        let answer = self
            .replies
            .iter()
            .find_map(|reply| match (question, reply) {
                (Question::Name, Reply::Name(_))
                | (Question::KittyKeyboard, Reply::KittyKeyboard)
                | (Question::Attributes, Reply::Attributes(_)) => Some(true),
                (Question::TrueColor, Reply::TrueColor(known)) => Some(*known),
                (Question::KittyGraphics, Reply::KittyGraphics(accepted)) => Some(*accepted),
                (Question::CellSize, Reply::CellSize { width, height }) => {
                    Some(*width > 0 && *height > 0)
                }
                // 0 is "not recognized" and 4 "permanently reset".
                (Question::SynchronizedOutput, Reply::SynchronizedOutput(state)) => {
                    Some(matches!(state, 1..=3))
                }
                _ => None,
            });
        match answer {
            Some(true) => Reaction::Confirmed,
            Some(false) => Reaction::Refused,
            None if complete => Reaction::Silent,
            None => Reaction::Outstanding,
        }
    }

    fn add_to(&self, report: &mut Report, asked: &Asked) {
        let support = |question| match self.skipped {
            Some(why) => Fact::not_asked(why),
            None => support(asked.reaction(question)),
        };
        let multiplexer = answering_multiplexer(report);
        let can = &mut report.capabilities;
        can.kitty_graphics.weigh(support(Question::KittyGraphics));
        can.kitty_keyboard.weigh(support(Question::KittyKeyboard));
        can.synchronized_output
            .weigh(support(Question::SynchronizedOutput));
        can.sixel.weigh(match self.skipped {
            Some(why) => Fact::not_asked(why),
            None => self.sixel(multiplexer),
        });
        // A terminal can draw 24-bit color without this capability, so only "yes"
        // says something.
        if asked.reaction(Question::TrueColor) == Reaction::Confirmed {
            can.colors
                .weigh(told(Colors::TrueColor, "it was asked, and confirmed it"));
        }
        for reply in &self.replies {
            if let Reply::CellSize { width, height } = *reply
                && width > 0
                && height > 0
            {
                let size = CellSize { width, height };
                can.cell.weigh(cell(size, multiplexer));
                break;
            }
        }
        let name = self.replies.iter().find_map(|reply| match reply {
            Reply::Name(Some(name)) => identity::parse(name),
            _ => None,
        });
        if let Some(identity) = name {
            add_name(report, identity.name, identity.version);
        }
    }

    fn sixel(&self, multiplexer: Option<MultiplexerKind>) -> Fact<Support> {
        let attributes = self.replies.iter().find_map(|reply| match reply {
            Reply::Attributes(attributes) => Some(attributes),
            _ => None,
        });
        match attributes {
            None => support(Reaction::Outstanding),
            // tmux says so whenever it was built with Sixel.
            Some(list) if list.contains(&4) && multiplexer.is_some() => Fact::known(
                Support::Yes,
                Hint,
                Source::Terminal,
                "the multiplexer accepts Sixel, but the terminal may not draw it",
            ),
            Some(list) if list.contains(&4) => {
                told(Support::Yes, "its features (DA1) include Sixel")
            }
            Some(_) => Fact::known(
                Support::No,
                Likely,
                Source::Terminal,
                "its features (DA1) don't include Sixel",
            ),
        }
    }
}

/// The multiplexer that gets the questions, also at the other end of an ssh login.
fn answering_multiplexer(report: &Report) -> Option<MultiplexerKind> {
    let beyond_ssh = |screen: &'_ Screen| {
        let mut path = screen.path.iter();
        match path.find(|layer| !matches!(layer, Layer::Connection(_)))? {
            Layer::Multiplexer(multiplexer) => multiplexer.kind.value().copied(),
            _ => None,
        }
    };
    match report.inside.first() {
        Some(nearest) => nearest.kind.value().copied(),
        None => report.screens.value()?.iter().find_map(beyond_ssh),
    }
}

fn told<T>(value: T, observation: &str) -> Fact<T> {
    Fact::known(value, Certain, Source::Terminal, observation)
}

fn cell(size: CellSize, multiplexer: Option<MultiplexerKind>) -> Fact<CellSize> {
    let is_made_up = (size.width, size.height) == (16, 32);
    let (certainty, observation) = match multiplexer {
        None => (Certain, "it told the size of a cell"),
        Some(MultiplexerKind::Tmux) if is_made_up => (
            Hint,
            "tmux told 16x32, which it also says when it doesn't know",
        ),
        Some(_) => (Likely, "the multiplexer told the size of a cell"),
    };
    Fact::known(size, certainty, Source::Terminal, observation)
}

fn support(reaction: Reaction) -> Fact<Support> {
    match reaction {
        Reaction::Confirmed => told(Support::Yes, "it was asked, and confirmed it"),
        Reaction::Refused => told(Support::No, "it was asked, and refused"),
        // These protocols define silence as "no", but some terminals are silent
        // about things they can do.
        Reaction::Silent => Fact::known(
            Support::No,
            Likely,
            Source::Terminal,
            "it was asked, and answered only the other questions",
        ),
        Reaction::Outstanding => Claims::new().not_in_time("the terminal didn't answer in time"),
        Reaction::NotAsked => Fact::not_asked("the terminal wasn't asked"),
    }
}

/// The name belongs to the nearest layer: the multiplexer, or else the terminal.
fn add_name(report: &mut Report, name: Name, version: Option<String>) {
    let said = "it was asked, and said so";
    if let Some(nearest) = report.inside.first_mut() {
        if let Name::Multiplexer(kind) = name {
            nearest.kind.weigh(told(kind, said));
            if let Some(version) = version {
                nearest.version.weigh(told(version, said));
            }
        }
        return;
    }
    let Name::Terminal(kind) = name else {
        return;
    };
    report.screens.change(|screens| {
        if let [screen] = screens.as_mut_slice()
            && let Some(Layer::Terminal(terminal)) = screen.path.last_mut()
        {
            terminal.kind.weigh(told(kind, said));
            if let Some(version) = version {
                terminal.version.weigh(told(version, said));
            }
        }
    });
}

/// Some terminals would show the questions as text.
fn reason_to_skip(report: &Report) -> Option<&'static str> {
    if report.dumb {
        return Some("TERM is missing or dumb, so the questions could appear as text");
    }
    let screens = report.screens.value()?;
    let shown_by = |kind| {
        report.inside.is_empty()
            && screens.iter().any(|screen| {
                matches!(screen.path.last(),
                    Some(Layer::Terminal(terminal)) if terminal.kind.value() == Some(&kind))
            })
    };
    if shown_by(TerminalKind::AppleTerminal) {
        return Some("Apple Terminal can show some of the questions as text");
    }
    shown_by(TerminalKind::LinuxConsole)
        .then_some("the Linux console can show some of the questions as text")
}

#[cfg(test)]
mod tests;
