//! Questions to the terminal.
//!
//! The engine here has no input, output or clock: it gives the bytes to write and
//! takes the bytes that were read. [`Detector::ask_terminal`](crate::Detector::ask_terminal)
//! is the loop around it.

mod scanner;

use scanner::{FEATURE_ID, IMAGE_ID, Reply, Scanner, TRUE_COLOR_NAMES};

use crate::{
    fact::{
        Answer,
        Certainty::{Certain, Hint, Likely},
        Claims, Fact, Source,
    },
    identity::{self, Identity, Name},
    layers, quirks,
    report::{
        CellSize, Colors, Layer, Multiplexer, MultiplexerKind, Report, Support, TerminalKind,
    },
};

/// Something the terminal can be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Question {
    /// Its name and version (XTVERSION).
    Name,
    /// Images with the Kitty protocol.
    KittyGraphics,
    /// Placing Kitty images with Unicode characters. Few terminals know this
    /// question yet.
    KittyPlaceholders,
    /// The Kitty keyboard protocol.
    KittyKeyboard,
    /// The size of a cell in pixels.
    CellSize,
    /// Updates drawn in one step (mode 2026).
    SynchronizedOutput,
    /// 24-bit color (XTGETTCAP).
    TrueColor,
    /// The size of the window in pixels. Windows can answer DA1 before the terminal has
    /// answered the rest, and then this is the last reply.
    WindowSize,
    /// Its features (DA1). Asked last: every terminal answers it, so nothing comes
    /// after its reply. It also announces Sixel.
    Attributes,
}

impl Question {
    const ALL: [Self; 9] = [
        Self::Name,
        Self::KittyGraphics,
        Self::KittyPlaceholders,
        Self::KittyKeyboard,
        Self::CellSize,
        Self::SynchronizedOutput,
        Self::TrueColor,
        Self::WindowSize,
        Self::Attributes,
    ];

    fn bytes(self) -> String {
        match self {
            Self::Name => "\x1b[>0q".into(),
            // One pixel that is checked and not kept.
            Self::KittyGraphics => {
                format!("\x1b_Gi={IMAGE_ID},s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\")
            }
            Self::KittyPlaceholders => {
                format!("\x1b_Ga=q,i={FEATURE_ID},e=T,U=1\x1b\\")
            }
            Self::KittyKeyboard => "\x1b[?u".into(),
            Self::CellSize => "\x1b[16t".into(),
            Self::SynchronizedOutput => "\x1b[?2026$p".into(),
            // Two questions, because some terminals refuse both if one is unknown.
            Self::TrueColor => TRUE_COLOR_NAMES
                .map(|name| format!("\x1bP+q{name}\x1b\\"))
                .concat(),
            Self::WindowSize => "\x1b[14t".into(),
            Self::Attributes => "\x1b[c".into(),
        }
    }
}

/// How the terminal reacted to a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Reaction {
    /// It answered, and yes, it can.
    Confirmed,
    /// It answered, and no, it can't.
    Refused,
    /// It answered later questions, but not this one, or didn't understand it.
    Silent,
    /// The time was over. A reply can still arrive.
    Outstanding,
    /// Something in between, such as ConPTY on Windows, kept the question or answered it
    /// itself. The terminal may never have seen it.
    Intercepted,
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
    /// Where a read ended in what was typed, as offsets. Esc and then `:` are two reads if
    /// detty was already reading, and Alt with `:` is one. What was typed before that comes
    /// in one read, except on Windows, which keeps the keys apart.
    /// With [`Probe`], the offsets also count the bytes that [`feed`](Probe::feed) gave back.
    pub read_ends: Vec<usize>,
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
    scanner: Scanner,
    round: Round,
}

impl Probe {
    /// Chooses the questions for the terminal in this report. A terminal that would
    /// show them as text isn't asked.
    #[must_use]
    pub fn new(report: &Report) -> Self {
        match reason_to_skip(report) {
            Some(why) => Self::skipping(why),
            None => Self::with(Round {
                asked: Question::ALL.to_vec(),
                ..Round::default()
            }),
        }
    }

    /// A probe that asks nothing, with the reason.
    pub(crate) fn skipping(why: &'static str) -> Self {
        Self::with(Round {
            skipped: Some(why),
            ..Round::default()
        })
    }

    fn with(round: Round) -> Self {
        Self {
            scanner: Scanner::default(),
            round,
        }
    }

    /// Nothing is between this program and the terminal, whatever the replies look like.
    #[cfg(any(windows, test))]
    pub(crate) const fn console_is_terminal(&mut self) {
        self.round.console_is_terminal = true;
    }

    /// The bytes to write, once. Empty if this terminal shouldn't be asked.
    #[must_use]
    pub fn questions(&self) -> Vec<u8> {
        let asked = self.round.asked.iter();
        asked
            .flat_map(|question| question.bytes().into_bytes())
            .collect()
    }

    /// Takes bytes that were read. Returns those that aren't replies, unchanged and
    /// in order. A sequence that could still become a reply is held back.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.scanner.feed(bytes, &mut self.round.replies)
    }

    /// Whether the last reply is there, so that no other can follow.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.round.is_complete()
    }

    /// Ends the round and adds the answers to the report. The returned `typed`
    /// has only the bytes that [`feed`](Self::feed) held back.
    pub fn finish(mut self, report: &mut Report) -> Asked {
        let mut asked = self.round.add_to(report);
        asked.typed = self.scanner.finish();
        asked.read_ends = self.scanner.read_ends();
        report.keep(self.round);
        asked
    }
}

/// What was asked and what came back, as plain data. A report keeps it, because it can
/// belong to a newer report, too.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Round {
    asked: Vec<Question>,
    skipped: Option<&'static str>,
    replies: Vec<Reply>,
    /// The console is a window itself, so nothing else can answer.
    console_is_terminal: bool,
}

impl Round {
    /// Whether the terminal has answered to the end.
    pub(crate) fn is_answered(&self) -> bool {
        !self.asked.is_empty() && self.is_complete()
    }

    /// Forgets the size of a cell. In a multiplexer it is that of whoever is attached.
    pub(crate) fn without_cell(mut self) -> Self {
        self.asked
            .retain(|question| *question != Question::CellSize);
        self.replies
            .retain(|reply| !matches!(reply, Reply::CellSize { .. }));
        self
    }

    fn is_complete(&self) -> bool {
        self.asked.is_empty()
            || match self.attributes() {
                Some(_) if self.is_intercepted() => self.replies.contains(&Reply::WindowSize),
                attributes => attributes.is_some(),
            }
    }

    fn attributes(&self) -> Option<&[u16]> {
        self.replies.iter().find_map(|reply| match reply {
            Reply::Attributes(list) => Some(list.as_slice()),
            _ => None,
        })
    }

    /// Whether the console of Windows has answered in place of the terminal (ConPTY).
    fn is_intercepted(&self) -> bool {
        !self.console_is_terminal && self.attributes().is_some_and(quirks::is_console_in_between)
    }

    /// Whether the old Windows console is the terminal. It doesn't tell its name.
    fn is_console_window(&self) -> bool {
        self.attributes()
            .is_some_and(|list| self.console_is_terminal || quirks::is_console_window(list))
    }

    /// The replies of the terminal, without those that the console gave before its own
    /// list of features.
    fn terminal_replies(&self) -> impl Iterator<Item = &Reply> {
        let is_list = |reply: &Reply| matches!(reply, Reply::Attributes(_));
        let end = if self.is_intercepted() {
            self.replies.iter().position(is_list)
        } else {
            None
        };
        let is_from_console = move |(at, reply): (usize, &Reply)| {
            end.is_some_and(|end| {
                at == end || at < end && matches!(reply, Reply::SynchronizedOutput(_))
            })
        };
        self.replies
            .iter()
            .enumerate()
            .filter(move |reply| !is_from_console(*reply))
            .map(|(_, reply)| reply)
    }

    /// Adds the answers to a report, and tells how the terminal reacted.
    pub(crate) fn add_to(&self, report: &mut Report) -> Asked {
        let complete = self.is_complete();
        let reactions: Vec<_> = self
            .asked
            .iter()
            .map(|question| (*question, self.reaction(*question, complete)))
            .collect();
        let asked = Asked {
            typed: Vec::new(),
            read_ends: Vec::new(),
            outstanding: reactions
                .iter()
                .filter(|(_, reaction)| *reaction == Reaction::Outstanding)
                .map(|(question, _)| *question)
                .collect(),
            failure: None,
            reactions,
        };
        self.weigh_in(report, &asked);
        asked
    }

    /// The first reply counts, if one comes twice.
    fn reaction(&self, question: Question, complete: bool) -> Reaction {
        // Asked under two names, and one is enough.
        if question == Question::TrueColor && self.replies.contains(&Reply::TrueColor(true)) {
            return Reaction::Confirmed;
        }
        if question == Question::KittyPlaceholders
            && self.replies.contains(&Reply::KittyPlaceholders(None))
        {
            return Reaction::Silent;
        }
        let answer = self
            .terminal_replies()
            .find_map(|reply| match (question, reply) {
                (Question::Name, Reply::Name(_))
                | (Question::KittyKeyboard, Reply::KittyKeyboard)
                | (Question::WindowSize, Reply::WindowSize)
                | (Question::Attributes, Reply::Attributes(_)) => Some(true),
                (Question::TrueColor, Reply::TrueColor(known)) => Some(*known),
                (Question::KittyPlaceholders, Reply::KittyPlaceholders(known)) => *known,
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
            None if self.is_intercepted() && !quirks::passes_console(question) => {
                Reaction::Intercepted
            }
            None if complete => Reaction::Silent,
            None => Reaction::Outstanding,
        }
    }

    fn weigh_in(&self, report: &mut Report, asked: &Asked) {
        let support = |question| match self.skipped {
            Some(why) => Fact::not_asked(why),
            None => support(asked.reaction(question)),
        };
        let name = self.replies.iter().find_map(|reply| match reply {
            Reply::Name(Some(name)) => identity::parse(name),
            _ => None,
        });
        if let Some(identity) = name {
            add_name(report, identity);
        } else if self.is_console_window() {
            name_console(report);
        }
        quirks::add_to(report);
        let nearest = report.nearest_name();
        let name = nearest.as_ref().map(|(name, _)| *name);
        let multiplexer = match name {
            Some(Name::Multiplexer(kind)) => Some(kind),
            _ => None,
        };
        let can = &mut report.capabilities;
        can.kitty_graphics.weigh(support(Question::KittyGraphics));
        can.kitty_keyboard.weigh(support(Question::KittyKeyboard));
        can.kitty_placeholders.weigh(match self.skipped {
            Some(why) => Fact::not_asked(why),
            None => placeholders(asked, nearest.as_ref()),
        });
        can.synchronized_output
            .weigh(match asked.reaction(Question::SynchronizedOutput) {
                // Newer versions of Konsole can do it, but don't know the question.
                Reaction::Silent if self.skipped.is_none() => Claims::new()
                    .decide("it didn't answer, and some terminals can do it but don't tell"),
                Reaction::Intercepted => Claims::new()
                    .decide("the Windows console in between doesn't pass the question on"),
                _ => support(Question::SynchronizedOutput),
            });
        let clipboard = match self.skipped {
            Some(why) => Fact::not_asked(why),
            None => self.clipboard(multiplexer),
        };
        // tmux may already have given a better reason for not knowing.
        if clipboard.value().is_some() || matches!(can.clipboard.answer(), Answer::NotAsked { .. })
        {
            can.clipboard.weigh(clipboard);
        }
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
                can.cell.weigh(cell(size, name));
                break;
            }
        }
    }

    /// Few terminals list this, so its absence says nothing.
    fn clipboard(&self, multiplexer: Option<MultiplexerKind>) -> Fact<Support> {
        let lists_it =
            |reply: &Reply| matches!(reply, Reply::Attributes(list) if list.contains(&52));
        if self.is_intercepted() {
            Claims::new().decide("the Windows console in between told its own features (DA1)")
        } else if !self.is_complete() {
            support(Reaction::Outstanding)
        } else if !self.replies.iter().any(lists_it) {
            Claims::new().decide("its features (DA1) don't tell")
        } else {
            // A multiplexer accepts it, but the terminal may not.
            let certainty = if multiplexer.is_some() { Hint } else { Certain };
            Fact::known(
                Support::Yes,
                certainty,
                Source::Terminal,
                "its features (DA1) include setting the clipboard",
            )
        }
    }

    fn sixel(&self, multiplexer: Option<MultiplexerKind>) -> Fact<Support> {
        match self.attributes() {
            Some(_) if self.is_intercepted() => support(Reaction::Intercepted),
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

/// Few terminals know the question, so the table of known ones has to help.
fn placeholders(asked: &Asked, nearest: Option<&(Name, Option<String>)>) -> Fact<Support> {
    let reaction = asked.reaction(Question::KittyPlaceholders);
    if matches!(reaction, Reaction::Confirmed | Reaction::Refused) {
        return support(reaction);
    }
    match asked.reaction(Question::KittyGraphics) {
        Reaction::Confirmed => {}
        // Without Kitty images there is nothing to place.
        other => return support(other),
    }
    match nearest.and_then(|(name, version)| quirks::placeholders(*name, version.as_deref())) {
        Some(support) => Fact::known(
            support,
            Likely,
            Source::KnownTerminals,
            "it draws Kitty images, and this is known about its kind",
        ),
        None if reaction == Reaction::Outstanding => support(reaction),
        None => Claims::new().decide("it draws Kitty images, but doesn't tell about this"),
    }
}

fn told<T>(value: T, observation: &str) -> Fact<T> {
    Fact::known(value, Certain, Source::Terminal, observation)
}

fn cell(size: CellSize, name: Option<Name>) -> Fact<CellSize> {
    if quirks::is_made_up(size, name) {
        return quirks::made_up();
    }
    let (certainty, observation) = match name {
        Some(Name::Multiplexer(_)) => (Likely, "the multiplexer told the size of a cell"),
        _ if quirks::tells_points(name) => {
            (Hint, "it told the size of a cell, but can mean points")
        }
        _ => (Certain, "it told the size of a cell"),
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
        Reaction::Intercepted => Fact::known(
            Support::No,
            Likely,
            Source::KnownTerminals,
            "the Windows console in between (ConPTY) doesn't pass this on",
        ),
        Reaction::NotAsked => Fact::not_asked("the terminal wasn't asked"),
    }
}

/// The name belongs to the nearest layer: the multiplexer, or else the terminal.
fn add_name(report: &mut Report, identity: Identity) {
    let said = "it was asked, and said so";
    let (certainty, seen) = identity.seen();
    let Identity { name, version } = identity;
    let version = version.map(|version| told(version, said));
    let add_to = |multiplexer: &mut Multiplexer, kind| {
        let seen = seen.unwrap_or(said);
        multiplexer
            .kind
            .weigh(Fact::known(kind, certainty, Source::Terminal, seen));
        if let Some(version) = version.clone() {
            multiplexer.version.weigh(version);
        }
    };
    if let Some(nearest) = report.inside.first_mut() {
        if let Name::Multiplexer(kind) = name {
            add_to(nearest, kind);
        }
        return;
    }
    report.screens.change(|screens| {
        let [screen] = screens.as_mut_slice() else {
            return;
        };
        match name {
            Name::Terminal(kind) => {
                if let Some(Layer::Terminal(terminal)) = screen.path.last_mut() {
                    let is_exact = |known: &TerminalKind| quirks::is_built_with_vte(*known);
                    if kind == TerminalKind::Vte && terminal.kind.value().is_some_and(is_exact) {
                        // The version is that of VTE, too.
                        terminal
                            .kind
                            .note(Source::Terminal, "it says that it is VTE");
                        return;
                    }
                    terminal.kind.weigh(told(kind, said));
                    if let Some(version) = version.clone() {
                        terminal.version.weigh(version);
                    }
                }
            }
            // It is at the other end of an ssh login, or outside of this container.
            Name::Multiplexer(kind) => {
                let is_connection = |layer: &Layer| matches!(layer, Layer::Connection(_));
                let nearest = screen.path.iter().position(|layer| !is_connection(layer));
                let nearest = nearest.unwrap_or(screen.path.len());
                if let Some(Layer::Multiplexer(found)) = screen.path.get_mut(nearest) {
                    add_to(found, kind);
                } else {
                    let mut found = layers::unnamed_multiplexer();
                    add_to(&mut found, kind);
                    screen.path.insert(nearest, Layer::Multiplexer(found));
                }
            }
        }
    });
}

/// Gives the terminal the name of the old Windows console, unless it has another one.
fn name_console(report: &mut Report) {
    if !report.inside.is_empty() {
        return;
    }
    report.screens.change(|screens| {
        if let [screen] = screens.as_mut_slice()
            && let Some(Layer::Terminal(terminal)) = screen.path.last_mut()
            && terminal.kind.value().is_none()
        {
            terminal.kind.weigh(Fact::known(
                TerminalKind::WindowsConsole,
                Likely,
                Source::Terminal,
                "only the old console of Windows answers like this",
            ));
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
