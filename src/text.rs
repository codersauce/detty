//! The report for people.

use std::fmt::Write;

use detty::{
    Answer, CellSize, Fact, Layer, Multiplexer, MultiplexerKind, Report, Screen, Stance,
    WindowSize, json::Privacy, system::Platform,
};

/// Width of the column with the names of the answers.
const LABEL_WIDTH: usize = 22;

pub(crate) fn report(report: &Report, privacy: Privacy) -> String {
    let mut page = Page::default();

    page.heading("This program runs on");
    let system = match report.host.platform {
        Platform::Linux => "Linux",
        Platform::MacOs => "macOS",
        Platform::Windows => "Windows",
        _ => "an unsupported system",
    };
    page.line("system", system);
    page.fact("host name", &report.host.name, |name| privacy.show(name));
    page.fact("container", &report.host.container, ToString::to_string);
    page.fact("machine", &report.host.machine, ToString::to_string);

    page.heading("It is shown by");
    for multiplexer in &report.inside {
        page.multiplexer(multiplexer);
    }
    page.fact("screens", &report.screens, |screens| {
        screens.len().to_string()
    });
    for (index, screen) in report.screens.value().into_iter().flatten().enumerate() {
        page.heading(&format!("Screen {}", index + 1));
        page.screen(screen, privacy);
    }

    page.heading("Is the screen on this machine?");
    let only_screen = report
        .screens
        .value()
        .and_then(|screens| match &screens[..] {
            [screen] => Some(screen),
            _ => None,
        });
    page.answer("all screens", &report.locality, ToString::to_string);
    // The evidence of the only screen is above, except if a user decided.
    if only_screen.is_none_or(|one| one.locality.evidence() != report.locality.evidence()) {
        page.evidence(&report.locality);
    }

    page.heading("The terminal can do");
    let can = &report.capabilities;
    page.fact("colors", &can.colors, ToString::to_string);
    page.fact("window", &can.window, window);
    page.fact("cell size", &can.cell, cell);
    for (label, support) in [
        ("Kitty images", &can.kitty_graphics),
        ("Kitty placeholders", &can.kitty_placeholders),
        ("Kitty through tmux", &can.kitty_through_tmux),
        ("iTerm2 images", &can.iterm2_images),
        ("Sixel images", &can.sixel),
        ("Kitty keyboard", &can.kitty_keyboard),
        ("clipboard", &can.clipboard),
        ("links", &can.hyperlinks),
        ("synchronized output", &can.synchronized_output),
    ] {
        page.fact(label, support, ToString::to_string);
    }

    if privacy == Privacy::Hide {
        page.out
            .push_str("\nHost names and addresses are hidden. --show-private shows them.\n");
    }
    page.out
}

fn window(size: &WindowSize) -> String {
    let cells = format!("{}x{} cells", size.columns, size.rows);
    if size.pixel_width == 0 || size.pixel_height == 0 {
        cells
    } else {
        format!("{cells}, {}x{} pixels", size.pixel_width, size.pixel_height)
    }
}

fn cell(size: &CellSize) -> String {
    format!("{}x{} pixels", size.width, size.height)
}

#[derive(Default)]
struct Page {
    out: String,
}

impl Page {
    fn heading(&mut self, title: &str) {
        if !self.out.is_empty() {
            self.out.push('\n');
        }
        self.out.push_str(title);
        self.out.push('\n');
    }

    fn line(&mut self, label: &str, value: &str) {
        // Writing to a string can't fail.
        let _ = writeln!(self.out, "  {label:LABEL_WIDTH$}{value}");
    }

    fn fact<T>(&mut self, label: &str, fact: &Fact<T>, show: impl FnOnce(&T) -> String) {
        self.answer(label, fact, show);
        self.evidence(fact);
    }

    fn answer<T>(&mut self, label: &str, fact: &Fact<T>, show: impl FnOnce(&T) -> String) {
        let value = match fact.answer() {
            Answer::Known { value, certainty } => format!("{} ({certainty})", show(value)),
            Answer::Unknown { why } => format!("unknown: {why}"),
            Answer::NotInTime { why } => format!("not in time: {why}"),
            Answer::NotAsked { why } => format!("not asked: {why}"),
        };
        self.line(label, &value);
    }

    fn evidence<T>(&mut self, fact: &Fact<T>) {
        for evidence in fact.evidence() {
            let mark = match evidence.stance {
                Stance::For => '+',
                Stance::Against => '-',
                Stance::Neutral => '.',
            };
            let _ = writeln!(
                self.out,
                "      {mark} {}: {}",
                evidence.source, evidence.observation
            );
        }
    }

    fn multiplexer(&mut self, multiplexer: &Multiplexer) {
        self.fact("multiplexer", &multiplexer.kind, ToString::to_string);
        self.fact("version", &multiplexer.version, Clone::clone);
        if multiplexer.kind.value() == Some(&MultiplexerKind::Tmux) {
            self.fact("passthrough", &multiplexer.passthrough, ToString::to_string);
        }
    }

    fn screen(&mut self, screen: &Screen, privacy: Privacy) {
        for layer in &screen.path {
            match layer {
                Layer::Multiplexer(multiplexer) => self.multiplexer(multiplexer),
                Layer::Connection(connection) => {
                    self.fact("connection", &connection.transport, ToString::to_string);
                    self.fact("from", &connection.peer, |peer| privacy.show(peer));
                    self.fact("from machine", &connection.peer_name, |name| {
                        privacy.show(name)
                    });
                }
                Layer::Terminal(terminal) => {
                    self.fact("terminal", &terminal.kind, ToString::to_string);
                    self.fact("version", &terminal.version, Clone::clone);
                }
                _ => {}
            }
        }
        self.fact("locality", &screen.locality, ToString::to_string);
        self.fact("shares files", &screen.shares_files, |shares| {
            if *shares { "yes" } else { "no" }.to_owned()
        });
    }
}
