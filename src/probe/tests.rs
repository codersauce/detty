use super::*;
use crate::{Answer, Detector, system::FakeSystem};

const DONE: &[u8] = b"\x1b[?62;4c";

fn report() -> Report {
    let system = FakeSystem::linux()
        .parents(&["bash", "sshd"])
        .variable("TERM", "xterm-256color");
    Detector::with_system(system).detect()
}

/// Feeds the parts, then ends the round. The typed bytes are all in the result.
fn ask(parts: &[&[u8]]) -> (Report, Asked) {
    let mut report = report();
    let mut probe = Probe::new(&report);
    let mut typed = Vec::new();
    for part in parts {
        typed.extend(probe.feed(part));
    }
    let mut asked = probe.finish(&mut report);
    typed.append(&mut asked.typed);
    asked.typed = typed;
    (report, asked)
}

#[test]
fn confirmed_refused_silent_and_late_are_four_answers() {
    let graphics = |parts: &[&[u8]]| {
        let (report, asked) = ask(parts);
        let fact = report.capabilities.kitty_graphics;
        (
            asked.reaction(Question::KittyGraphics),
            fact.value().copied(),
            fact.certainty(),
        )
    };
    let (yes, no) = (Some(Support::Yes), Some(Support::No));
    assert_eq!(
        graphics(&[b"\x1b_Gi=4207;OK\x1b\\", DONE]),
        (Reaction::Confirmed, yes, Some(Certain))
    );
    assert_eq!(
        graphics(&[b"\x1b_Gi=4207;EINVAL:x\x1b\\", DONE]),
        (Reaction::Refused, no, Some(Certain))
    );
    assert_eq!(graphics(&[DONE]), (Reaction::Silent, no, Some(Likely)));
    assert_eq!(graphics(&[]), (Reaction::Outstanding, None, None));
}

#[test]
fn nothing_is_outstanding_after_the_last_reply() {
    let (_, asked) = ask(&[b"typed", DONE]);
    assert_eq!(asked.outstanding, []);
    assert_eq!(asked.typed, b"typed");

    // The time was over in the middle of a reply.
    let (report, asked) = ask(&[b"\x1b[?0u\x1b[6;2"]);
    assert!(!asked.outstanding.contains(&Question::KittyKeyboard));
    assert!(asked.outstanding.contains(&Question::CellSize));
    assert!(asked.outstanding.contains(&Question::Attributes));
    assert_eq!(asked.typed, b"\x1b[6;2");
    let sixel = &report.capabilities.sixel;
    assert!(matches!(sixel.answer(), Answer::NotInTime { .. }));
}

#[test]
fn the_first_of_two_replies_counts_and_both_are_removed() {
    let (report, asked) = ask(&[b"\x1b[6;20;10t\x1b[6;99;99t", DONE]);
    let cell = report.capabilities.cell.value();
    assert_eq!(cell.map(|cell| (cell.width, cell.height)), Some((10, 20)));
    assert_eq!(asked.typed, b"");
}

#[test]
fn modes_have_more_states_than_on_and_off() {
    for (state, expected) in [
        ("0", Support::No),
        ("1", Support::Yes),
        ("2", Support::Yes),
        ("4", Support::No),
    ] {
        let reply = format!("\x1b[?2026;{state}$y");
        let (report, _) = ask(&[reply.as_bytes(), DONE]);
        assert_eq!(
            report.capabilities.synchronized_output.value(),
            Some(&expected)
        );
    }
}

#[test]
fn silence_about_synchronized_output_is_no_answer() {
    // Newer versions of Konsole can do it, and don't answer.
    let (report, asked) = ask(&[DONE]);
    assert_eq!(report.capabilities.synchronized_output.value(), None);
    assert_eq!(
        asked.reaction(Question::SynchronizedOutput),
        Reaction::Silent
    );
}

#[test]
fn a_cell_without_a_size_is_no_answer() {
    let (report, asked) = ask(&[b"\x1b[6;0;0t", DONE]);
    assert_eq!(report.capabilities.cell.value(), None);
    assert_eq!(asked.reaction(Question::CellSize), Reaction::Refused);
}

#[test]
fn the_name_goes_to_the_layer_that_answered() {
    let (report, _) = ask(&[b"\x1bP>|ghostty 1.3.0\x1b\\", DONE]);
    let screens = report.screens.value().expect("one screen");
    let Some(Layer::Terminal(terminal)) = screens[0].path.last() else {
        panic!("the path must end at a terminal");
    };
    assert_eq!(terminal.kind.value(), Some(&TerminalKind::Ghostty));
    assert_eq!(terminal.version.value().map(String::as_str), Some("1.3.0"));
}

#[test]
fn vte_does_not_replace_the_name_of_a_terminal_built_with_it() {
    let ask = |system: FakeSystem| {
        let mut report = Detector::with_system(system.variable("TERM", "xterm-256color")).detect();
        let mut probe = Probe::new(&report);
        probe.feed(b"\x1bP>|VTE(8401)\x1b\\");
        probe.feed(DONE);
        probe.finish(&mut report);
        let screens = report.screens.value().expect("one screen");
        let Some(Layer::Terminal(terminal)) = screens[0].path.last() else {
            panic!("the path must end at a terminal");
        };
        (
            terminal.kind.value().copied(),
            terminal.kind.certainty(),
            terminal.version.value().cloned(),
        )
    };
    let gnome = FakeSystem::linux().parents(&["bash", "gnome-terminal-server"]);
    assert_eq!(
        ask(gnome),
        (Some(TerminalKind::GnomeTerminal), Some(Certain), None)
    );
    let vte = (Some(TerminalKind::Vte), Some(Certain), Some("8401".into()));
    assert_eq!(ask(FakeSystem::linux().parents(&["bash", "sshd"])), vte);
    // An unknown terminal that is built with it, and an old variable that is wrong.
    let other = FakeSystem::linux().parents(&["bash", "some-new-terminal"]);
    assert_eq!(ask(other.variable("KONSOLE_VERSION", "250402")), vte);
}

#[test]
fn terminals_that_would_show_the_questions_are_not_asked() {
    let of = |system| Probe::new(&Detector::with_system(system).detect()).questions();
    let linux = || FakeSystem::linux().parents(&["bash"]);
    assert!(of(linux()).is_empty());
    assert!(of(linux().variable("TERM", "dumb")).is_empty());
    assert!(of(linux().variable("TERM", "linux")).is_empty());
    let apple = FakeSystem::mac().parents(&["zsh", "login", "Terminal"]);
    assert!(of(apple.variable("TERM", "xterm-256color")).is_empty());

    let questions = of(linux().variable("TERM", "xterm-256color"));
    assert!(questions.ends_with(b"\x1b[c"), "DA1 must be last");
}

/// The shapes that real terminals send, as described by the captures of qwertty.
#[test]
fn every_known_last_reply_ends_the_round() {
    for last in [
        &b"\x1b[?6c"[..],
        b"\x1b[?62;c",
        b"\x1b[?1;2;4c",
        b"\x1b[?65;4;6;18;22c",
        b"\x1b[?64;1;2;6;9;15;17;18;21;22;28c",
    ] {
        let (_, asked) = ask(&[last]);
        assert_eq!((asked.typed, asked.outstanding), (vec![], vec![]));
    }
}

#[test]
fn a_multiplexer_answers_for_a_terminal_it_may_not_know() {
    let system = FakeSystem::linux()
        .parents(&["sh", "tmux: server"])
        .variable("TERM", "tmux-256color");
    let mut report = Detector::with_system(system).detect_quickly();
    let mut probe = Probe::new(&report);
    probe.feed(b"\x1bP>|tmux 3.7\x1b\\\x1b[6;32;16t\x1b[?1;2;4c");
    probe.finish(&mut report);
    let can = &report.capabilities;
    assert_eq!(can.cell.value(), None);
    assert_eq!(can.sixel.certainty(), Some(Hint));
    let version = report.inside[0].version.value();
    assert_eq!(version.map(String::as_str), Some("3.7"));
}

#[test]
fn a_multiplexer_beyond_ssh_answers_too() {
    let system = FakeSystem::linux()
        .parents(&["bash", "sshd"])
        .variable("TERM", "tmux-256color");
    let mut report = Detector::with_system(system).detect_quickly();
    let mut probe = Probe::new(&report);
    probe.feed(b"\x1b[?1;2;4c");
    probe.finish(&mut report);
    assert_eq!(report.capabilities.sixel.certainty(), Some(Hint));
}

#[test]
fn one_of_the_two_names_for_true_color_is_enough() {
    let color = |replies: &[u8]| {
        let (report, _) = ask(&[replies, DONE]);
        let colors = &report.capabilities.colors;
        (colors.value().copied(), colors.certainty())
    };
    let confirmed = (Some(Colors::TrueColor), Some(Certain));
    assert_eq!(color(b"\x1bP0+r524742\x1b\\\x1bP1+r5463\x1b\\"), confirmed);
    // Not a "no": what the variables say stays.
    let from_term = (Some(Colors::Palette256), Some(Hint));
    assert_eq!(color(b"\x1bP0+r524742\x1b\\"), from_term);
}

#[test]
fn placeholders_come_from_the_reply_or_else_from_the_known_terminals() {
    const IMAGES: &[u8] = b"\x1b_Gi=4207;OK\x1b\\";
    let placeholders = |replies: &[&[u8]]| {
        let (report, _) = ask(replies);
        let fact = report.capabilities.kitty_placeholders;
        (fact.value().copied(), fact.certainty())
    };
    let wezterm = b"\x1bP>|WezTerm 20240203\x1b\\";
    let (yes, no) = (Some(Support::Yes), Some(Support::No));
    // The answer of the terminal itself counts more than the table.
    let told = b"\x1b_Gi=4208,e=T,U=1;OK\x1b\\";
    assert_eq!(
        placeholders(&[wezterm, IMAGES, told, DONE]),
        (yes, Some(Certain))
    );
    assert_eq!(placeholders(&[wezterm, IMAGES, DONE]), (no, Some(Likely)));
    let kitty = b"\x1bP>|kitty(0.45.0)\x1b\\";
    assert_eq!(placeholders(&[kitty, IMAGES, DONE]), (yes, Some(Likely)));
    assert_eq!(placeholders(&[IMAGES, DONE]), (None, None));
    // Without Kitty images, there is nothing to place.
    assert_eq!(placeholders(&[DONE]), (no, Some(Likely)));
}

#[test]
fn iterm2_can_tell_points_and_draws_its_own_images() {
    let (report, _) = ask(&[b"\x1bP>|iTerm2 3.6.0\x1b\\\x1b[6;17;8t", DONE]);
    let can = &report.capabilities;
    assert_eq!(can.cell.certainty(), Some(Hint));
    assert_eq!(can.iterm2_images.value(), Some(&Support::Yes));
}

#[test]
fn a_terminal_can_list_the_clipboard_among_its_features() {
    let clipboard = |last: &[u8]| {
        let (report, _) = ask(&[last]);
        let fact = report.capabilities.clipboard;
        (fact.value().copied(), fact.certainty())
    };
    let yes = (Some(Support::Yes), Some(Certain));
    assert_eq!(clipboard(b"\x1b[?62;22;52c"), yes);
    // Its absence says nothing: many terminals can and don't tell.
    assert_eq!(clipboard(DONE), (None, None));
}

#[test]
fn links_are_known_as_soon_as_the_terminal_has_a_name() {
    let (report, _) = ask(&[b"\x1bP>|foot(1.25.0)\x1b\\", DONE]);
    let links = &report.capabilities.hyperlinks;
    assert_eq!(links.value(), Some(&Support::Yes));
    let (report, _) = ask(&[DONE]);
    assert_eq!(report.capabilities.hyperlinks.value(), None);
}

/// The bytes are from Windows Server 2025 and 2022, with mintty as the terminal.
#[test]
fn the_windows_console_in_between_does_not_answer_for_the_terminal() {
    let console: &[u8] = b"\x1b[?2026;0$y\x1b[?61;6;7;21;22;23;24;28;32;42c";
    let mintty: &[u8] = b"\x1bP>|mintty 3.8.3\x1b\\\x1b[6;14;7t";
    let last: &[u8] = b"\x1b[4;378;700t";
    let mut probe = Probe::new(&report());
    assert_eq!(probe.feed(console), b"");
    assert!(!probe.is_complete(), "the terminal hasn't answered yet");
    assert_eq!(probe.feed(mintty), b"");
    assert!(!probe.is_complete());
    assert_eq!(probe.feed(last), b"");
    assert!(probe.is_complete());

    let (report, asked) = ask(&[console, b"typed", mintty, last]);
    assert_eq!(asked.typed, b"typed");
    assert_eq!(asked.outstanding, []);
    let can = &report.capabilities;
    assert_eq!(can.sixel.value(), Some(&Support::No));
    assert_eq!(can.sixel.certainty(), Some(Likely));
    assert_eq!(can.kitty_graphics.value(), Some(&Support::No));
    assert_eq!(can.synchronized_output.value(), None);
    assert_eq!(can.clipboard.value(), None);
    assert_eq!(can.cell.value().map(|cell| cell.width), Some(7));
    for (question, reaction) in [
        (Question::Name, Reaction::Confirmed),
        (Question::KittyKeyboard, Reaction::Silent),
        (Question::KittyGraphics, Reaction::Intercepted),
        (Question::SynchronizedOutput, Reaction::Intercepted),
        (Question::Attributes, Reaction::Intercepted),
    ] {
        assert_eq!(asked.reaction(question), reaction, "{question:?}");
    }

    // An older one lets the terminal answer about synchronized output.
    let (report, _) = ask(&[b"\x1b[?1;0c", b"\x1b[?2026;2$y", last]);
    let synchronized = report.capabilities.synchronized_output;
    assert_eq!(synchronized.value(), Some(&Support::Yes));
}

#[test]
fn what_can_still_come_from_behind_the_console_is_outstanding() {
    let (_, asked) = ask(&[b"\x1b[?61;6;7;21;22;23;24;28;32;42c"]);
    let late = [
        Question::Name,
        Question::KittyKeyboard,
        Question::CellSize,
        Question::WindowSize,
    ];
    assert_eq!(asked.outstanding, late);
}

#[test]
fn a_console_window_and_windows_terminal_answer_for_themselves() {
    for list in ["61;1;6;7;21", "61;4;6;7;14;21;52"] {
        let mut probe = Probe::new(&report());
        probe.feed(format!("\x1b[?{list}c").as_bytes());
        assert!(probe.is_complete(), "{list}");
    }
    // Windows 10 says the same as a window and in between, so the font has to tell.
    let mut probe = Probe::new(&report());
    probe.console_is_terminal();
    probe.feed(b"\x1b[?1;0c");
    assert!(probe.is_complete());
}

#[test]
fn the_old_windows_console_is_known_by_its_answers() {
    let kind = |report: &Report| match report.nearest() {
        Some(crate::Nearest::Terminal(terminal)) => terminal.kind.value().copied(),
        _ => None,
    };
    let (console, _) = ask(&[b"\x1b[?61;1;6;7;21;22;23;24;28;32;42c"]);
    assert_eq!(kind(&console), Some(TerminalKind::WindowsConsole));
    // Windows 10 answers the same in between, so only the window itself tells.
    let (unclear, _) = ask(&[b"\x1b[?1;0c"]);
    assert_eq!(kind(&unclear), None);
    let mut window = report();
    let mut probe = Probe::new(&window);
    probe.console_is_terminal();
    probe.feed(b"\x1b[?1;0c");
    probe.finish(&mut window);
    assert_eq!(kind(&window), Some(TerminalKind::WindowsConsole));
    // A name that the terminal tells itself counts more.
    let (named, _) = ask(&[b"\x1bP>|foot(1.21.0)\x1b\\\x1b[?61;1;6c"]);
    assert_eq!(kind(&named), Some(TerminalKind::Foot));
}
