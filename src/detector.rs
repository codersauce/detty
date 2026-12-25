//! Puts the layers together.

use std::time::Duration;

use crate::{
    environment,
    fact::{
        Certainty::{Certain, Hint, Likely},
        Claims, Fact, Source,
    },
    host,
    multiplexers::{Asker, Open, Passes},
    probe::{Asked, Probe},
    quirks,
    report::{Capabilities, CellSize, Found, Overall, Report},
    screens::{self, Explorer, Surroundings},
    system::{Platform, RealSystem, System, Tty, WindowSize},
    viewpoint::Viewpoint,
};

/// The variable with which a user overrides the answer about locality.
const LOCALITY_VARIABLE: &str = "DETTY_LOCALITY";

const NOT_ASKED: &str = "the terminal wasn't asked";

/// The time that tmux and Rex get, each, for all questions together. Usually they
/// need less than a tenth of it, but a busy machine can take most of it.
const DEFAULT_ASKING_LIMIT: Duration = Duration::from_secs(1);

/// Finds out where this program runs and what shows it.
///
/// Only [`ask_terminal`](Self::ask_terminal) writes to the terminal, and nothing
/// changes a setting for longer than that.
#[derive(Debug, Clone)]
pub struct Detector<S = RealSystem> {
    system: S,
    locality: Option<Overall>,
    asking_limit: Option<Duration>,
}

impl Default for Detector {
    fn default() -> Self {
        Self::with_system(RealSystem)
    }
}

impl Detector {
    /// A detector for the machine this program runs on.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl Detector {
    /// Asks the terminal and adds its answers to the report. This is the only call
    /// that writes to the terminal.
    ///
    /// It returns as soon as the last reply is there, or when `limit` is over. Call
    /// it before anything else reads the input, and handle [`Asked::typed`] as if
    /// it had been typed afterwards. If [`Asked::outstanding`] isn't empty, a reply
    /// can still arrive and look like typed text.
    ///
    /// Without a terminal, in the background, or with a terminal that would show
    /// the questions as text, nothing is written and nothing is asked.
    /// If reading or writing fails, [`Asked::failure`] says so.
    ///
    /// Over ssh, a reply needs as long as the connection does, so 100 ms can be too short.
    /// Half a second costs nothing with a terminal that answers.
    pub fn ask_terminal(&self, report: &mut Report, limit: Duration) -> Asked {
        let mut probe = Probe::new(report);
        if probe.questions().is_empty() {
            return probe.finish(report);
        }
        let tty = match Tty::open() {
            Ok(tty) => tty,
            Err(why) => return Probe::skipping(why).finish(report),
        };
        let mut typed = Vec::new();
        let result = tty.converse(&mut probe, limit, &mut typed);
        let mut asked = probe.finish(report);
        typed.append(&mut asked.typed);
        asked.typed = typed;
        asked.failure = result.err().map(|error| error.kind());
        asked
    }
}

impl<S: System> Detector<S> {
    /// A detector for a machine described by `system`, for tests.
    #[must_use]
    pub const fn with_system(system: S) -> Self {
        Self {
            system,
            locality: None,
            asking_limit: Some(DEFAULT_ASKING_LIMIT),
        }
    }

    /// Decides where the screens are, for programs that have such a setting.
    ///
    /// Without it, users can set `DETTY_LOCALITY` to `local`, `remote` or `mixed`.
    /// Only [`Report::locality`] changes; the screens keep what was found.
    #[must_use]
    pub fn assume_locality(mut self, locality: Overall) -> Self {
        self.locality = Some(locality);
        self
    }

    /// Sets how long tmux and Rex may take, each, for all questions together.
    /// `None` turns asking off, so that no other program is started.
    ///
    /// The default is one second for each. What takes longer is
    /// [`Answer::NotInTime`](crate::Answer::NotInTime), and worth asking again.
    #[must_use]
    pub const fn ask_multiplexers(mut self, limit: Option<Duration>) -> Self {
        self.asking_limit = limit;
        self
    }

    /// Like [`detect`](Self::detect), but asks nobody. This takes about a
    /// millisecond, or some more after an ssh login from the same machine, so a
    /// program can start with it and get the rest later:
    ///
    /// ```
    /// let detector = detty::Detector::new();
    /// let first = detector.detect_quickly();
    /// let rest = std::thread::spawn(move || detector.detect());
    /// // Draw something with `first`, and use the full report when it is there.
    /// # let _ = (first, rest.join());
    /// ```
    #[must_use]
    pub fn detect_quickly(&self) -> Report {
        self.detect_within(None)
    }

    /// Looks at the environment, the process tree and the operating system, and
    /// asks tmux or Rex who is attached.
    #[must_use]
    pub fn detect(&self) -> Report {
        self.detect_within(self.asking_limit)
    }

    /// Looks again who is attached. Returns a new report if that has changed, and
    /// nothing if it hasn't, or if the answer didn't come in time.
    ///
    /// Call it when the program gains focus, is resized or resumes. It costs as
    /// much as [`detect`](Self::detect), so an event loop should call it from
    /// another thread. `previous` can also come from
    /// [`detect_quickly`](Self::detect_quickly).
    ///
    /// The new report keeps what the terminal answered, if the nearest layer is still
    /// the same and the answers are its own. In tmux that is all but the size of a cell.
    /// In other multiplexers an answer can come from the terminal that was attached
    /// then, so nothing is kept: ask again, with [`Probe`] if something else already
    /// reads the input.
    #[must_use]
    pub fn detect_again(&self, previous: &Report) -> Option<Report> {
        let mut report = self.detect();
        if report.found.is_late() || report.found.is_like(&previous.found) {
            return None;
        }
        report.take_answers_of(previous);
        Some(report)
    }

    fn detect_within(&self, asking_limit: Option<Duration>) -> Report {
        let host = host::detect(&self.system);
        let asker = Asker::new(&self.system, asking_limit);
        let surroundings =
            Explorer::new(&host, &asker).explore(&Viewpoint::this_program(&self.system));
        let locality = self
            .overridden_locality()
            .unwrap_or_else(|| screens::overall(&surroundings.screens));
        let capabilities = self.capabilities(&surroundings);
        let found = Found {
            inside: surroundings.inside.into_iter().collect(),
            screens: surroundings.screens,
        };
        let mut report = Report {
            host,
            inside: found.inside.clone(),
            screens: found.screens.clone(),
            found,
            answers: None,
            locality,
            capabilities,
            // Windows has no TERM. There, the console says whether it takes sequences.
            dumb: match self.system.variable("TERM") {
                Some(term) => term.is_empty() || term == "dumb",
                None => self.system.platform() != Platform::Windows,
            },
        };
        quirks::add_to(&mut report);
        report
    }

    fn overridden_locality(&self) -> Option<Fact<Overall>> {
        if let Some(locality) = self.locality {
            return Some(Fact::known(
                locality,
                Certain,
                Source::Override,
                "this program decided it",
            ));
        }
        let locality = match self.system.variable(LOCALITY_VARIABLE)?.as_str() {
            "local" => Overall::Local,
            "remote" => Overall::Remote,
            "mixed" => Overall::Mixed,
            _ => return None,
        };
        Some(Fact::known(
            locality,
            Certain,
            Source::Override,
            format!("{LOCALITY_VARIABLE} is set"),
        ))
    }

    fn capabilities(&self, surroundings: &Surroundings) -> Capabilities {
        let mut colors = Claims::new();
        environment::claim_colors(&Viewpoint::this_program(&self.system), &mut colors);
        let window = self.window();
        let screens = &surroundings.screens;
        let passes = match surroundings.passes.clone() {
            Some(passes) => Passes {
                clipboard: quirks::passed_on(passes.clipboard, screens),
                hyperlinks: quirks::passed_on(passes.hyperlinks, screens),
            },
            None => Passes::open(&Open::NotAsked(NOT_ASKED.into())),
        };
        Capabilities {
            colors: colors.decide("no variable tells the number of colors"),
            cell: cell(&window, surroundings.inside.is_some()),
            window,
            kitty_graphics: Fact::not_asked(NOT_ASKED),
            kitty_placeholders: Fact::not_asked(NOT_ASKED),
            kitty_through_tmux: quirks::kitty_through_tmux(
                surroundings.inside.as_ref(),
                &surroundings.screens,
            ),
            iterm2_images: Fact::not_asked(NOT_ASKED),
            sixel: Fact::not_asked(NOT_ASKED),
            kitty_keyboard: Fact::not_asked(NOT_ASKED),
            clipboard: passes.clipboard,
            hyperlinks: passes.hyperlinks,
            synchronized_output: Fact::not_asked(NOT_ASKED),
        }
    }

    fn window(&self) -> Fact<WindowSize> {
        match self.system.window_size() {
            Some(size) if size.columns > 0 && size.rows > 0 => Fact::known(
                size,
                Certain,
                Source::System,
                "the kernel has the window size",
            ),
            Some(_) => Claims::new().decide("nobody told the kernel the window size"),
            None => Claims::new().decide("no standard stream is a terminal"),
        }
    }
}

/// The cell size that follows from the window size.
fn cell(window: &Fact<WindowSize>, in_multiplexer: bool) -> Fact<CellSize> {
    let Some(size) = window.value() else {
        return Claims::new().decide("the window size is unknown");
    };
    let cell = CellSize {
        width: size.pixel_width / size.columns,
        height: size.pixel_height / size.rows,
    };
    if cell.width == 0 || cell.height == 0 {
        return Claims::new().decide("nobody told the kernel the window size in pixels");
    }
    let (certainty, observation) = if in_multiplexer {
        (
            Hint,
            "the window size in pixels, divided by its cells; \
             a multiplexer gave it and may have made it up",
        )
    } else {
        (Likely, "the window size in pixels, divided by its cells")
    };
    Fact::known(cell, certainty, Source::System, observation)
}
