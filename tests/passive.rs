//! Whole situations without asking a multiplexer. All names and addresses are
//! invented; the addresses come from the ranges reserved for documentation.

use detty::{
    Answer, Certainty, Colors, Detector, Layer, Locality, MultiplexerKind, Nearest, Overall, Probe,
    Report, Screen, Stance, Support, TerminalKind, Transport, WindowSize,
    json::{self, Privacy},
    system::{FakeSystem, Platform},
};

const REMOTE_LOGIN: &str = "192.0.2.7 50000 198.51.100.1 22";

fn detect(system: FakeSystem) -> Report {
    Detector::with_system(system)
        .ask_multiplexers(None)
        .detect()
}

fn only_screen(report: &Report) -> &Screen {
    let screens = report.screens.value().expect("known screens");
    assert_eq!(screens.len(), 1);
    &screens[0]
}

fn terminal(screen: &Screen) -> Option<TerminalKind> {
    match screen.path.last() {
        Some(Layer::Terminal(terminal)) => terminal.kind.value().copied(),
        other => panic!("the path must end at a terminal, not {other:?}"),
    }
}

fn is_open(report: &Report) -> bool {
    report.locality.value().is_none()
}

#[test]
fn a_terminal_on_this_machine_is_local() {
    let report = detect(
        FakeSystem::mac()
            .parents(&["fish", "login", "ghostty"])
            .variable("TERM", "xterm-ghostty")
            .variable("TERM_PROGRAM", "ghostty")
            .variable("TERM_PROGRAM_VERSION", "1.3.0"),
    );
    let screen = only_screen(&report);
    assert!(report.inside.is_empty());
    assert_eq!(terminal(screen), Some(TerminalKind::Ghostty));
    assert_eq!(report.locality.value(), Some(&Overall::Local));
    assert_eq!(report.locality.certainty(), Some(Certainty::Certain));
    assert_eq!(screen.shares_files.value(), Some(&true));
}

#[test]
fn vte_is_the_answer_only_if_nothing_names_the_terminal() {
    let kind_and_version = |system: FakeSystem| {
        let report = detect(system.variable("VTE_VERSION", "7600"));
        let screen = only_screen(&report);
        let Some(Layer::Terminal(found)) = screen.path.last() else {
            panic!("the path must end at a terminal");
        };
        (terminal(screen), found.version.value().cloned())
    };
    let linux = |parent| FakeSystem::linux().parents(&["bash", parent]);
    assert_eq!(
        kind_and_version(linux("some-new-terminal")),
        (Some(TerminalKind::Vte), Some("7600".into()))
    );
    for (system, expected) in [
        (
            linux("gnome-terminal-server"),
            Some(TerminalKind::GnomeTerminal),
        ),
        (
            linux("some-new-terminal").variable("GNOME_TERMINAL_SCREEN", "/org/example"),
            Some(TerminalKind::GnomeTerminal),
        ),
        // Started from a VTE terminal, so the variable is inherited.
        (linux("kitty"), Some(TerminalKind::Kitty)),
        (
            linux("some-new-terminal").variable("TERM_PROGRAM", "WezTerm"),
            Some(TerminalKind::WezTerm),
        ),
    ] {
        assert_eq!(kind_and_version(system), (expected, None));
    }
}

#[test]
fn orca_is_known_by_its_variable_but_not_where_its_screen_is() {
    let report = detect(
        FakeSystem::mac()
            // Its sessions can be shown elsewhere, and a screen reader has the same name.
            .parents(&["zsh", "Orca"])
            .variable("TERM", "xterm-256color")
            .variable("TERM_PROGRAM", "Orca")
            .variable("TERM_PROGRAM_VERSION", "1.4.0"),
    );
    let screen = only_screen(&report);
    assert_eq!(terminal(screen), Some(TerminalKind::Orca));
    let Some(Layer::Terminal(orca)) = screen.path.last() else {
        panic!("the path must end at a terminal");
    };
    assert_eq!(orca.version.value().map(String::as_str), Some("1.4.0"));
    assert_eq!(report.capabilities.hyperlinks.value(), Some(&Support::Yes));
    assert!(is_open(&report));
}

#[test]
fn an_ssh_login_is_remote_and_keeps_its_address_private() {
    let system = FakeSystem::linux()
        .parents(&["bash", "sshd-session", "sshd-session"])
        .variable("SSH_CONNECTION", REMOTE_LOGIN)
        .variable("TERM", "xterm-kitty")
        .host_name("server.example");
    let report = detect(system);
    let screen = only_screen(&report);
    assert_eq!(screen.locality.value(), Some(&Locality::Remote));
    assert_eq!(screen.locality.certainty(), Some(Certainty::Certain));
    assert_eq!(screen.shares_files.value(), Some(&false));
    assert_eq!(terminal(screen), Some(TerminalKind::Kitty));
    let Layer::Connection(connection) = &screen.path[0] else {
        panic!("a connection comes first");
    };
    assert_eq!(connection.transport.value(), Some(&Transport::Ssh));

    let everything = [
        format!("{report:?}"),
        json::report(&report, Privacy::Hide).to_string(),
    ];
    for text in everything {
        assert!(!text.contains("192.0.2.7") && !text.contains("server.example"));
    }
    let shown = json::report(&report, Privacy::Show).to_string();
    assert!(shown.contains("192.0.2.7") && shown.contains("server.example"));
}

#[test]
fn sudo_hides_the_variables_but_not_the_parents() {
    let report = detect(FakeSystem::linux().parents(&["bash", "sudo", "bash", "sshd"]));
    assert_eq!(report.locality.value(), Some(&Overall::Remote));
    // The address is gone, so it could also be a login to the same machine.
    assert_eq!(report.locality.certainty(), Some(Certainty::Likely));
}

#[test]
fn ssh_to_the_same_address_is_unknown() {
    let report = detect(
        FakeSystem::linux()
            .parents(&["bash", "sshd"])
            .variable("SSH_CONNECTION", "127.0.0.1 50000 127.0.0.1 22"),
    );
    assert!(is_open(&report));
    let Answer::Unknown { why } = report.locality.answer() else {
        panic!("it must be unknown");
    };
    assert!(why.contains("this machine itself, or through a tunnel"));
}

#[test]
fn a_window_does_not_become_remote_by_an_inherited_login() {
    let window = |login: &str| {
        FakeSystem::linux()
            .parents(&["bash", "some-new-terminal", "systemd"])
            .variable("SSH_CONNECTION", login)
    };
    let path = |report: &Report| only_screen(report).path.len();
    for login in [REMOTE_LOGIN, "127.0.0.1 50000 127.0.0.1 22"] {
        for (display, value) in [("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-0")] {
            let report = detect(window(login).variable(display, value));
            assert!(is_open(&report), "{display}");
            assert_eq!(path(&report), 1, "only the terminal");
            let evidence = report.locality.evidence();
            assert!(
                evidence
                    .iter()
                    .any(|one| { one.observation.starts_with("SSH_CONNECTION is set, but") })
            );
        }
    }
    // Some servers leave the login that started them, such as the one of VS Code.
    let detached = window(REMOTE_LOGIN);
    let forwarded = window(REMOTE_LOGIN).variable("DISPLAY", "localhost:10.0");
    let over_ssh = FakeSystem::linux()
        .parents(&["bash", "sshd-session"])
        .variable("SSH_CONNECTION", REMOTE_LOGIN)
        .variable("DISPLAY", ":0");
    for system in [detached, forwarded, over_ssh] {
        let report = detect(system);
        assert_eq!(report.locality.value(), Some(&Overall::Remote));
        assert_eq!(path(&report), 2, "ssh and the terminal");
    }
}

#[test]
fn nothing_found_is_unknown_and_never_local() {
    for system in [
        FakeSystem::linux(),
        FakeSystem::mac(),
        FakeSystem::linux().parents(&["bash"]),
        FakeSystem::linux().parents(&["bash", "some-new-terminal"]),
        FakeSystem::linux().parents_without_init(&["bash"]),
        FakeSystem::linux()
            .parents(&["bash"])
            .variable("TERM_PROGRAM", "ghostty")
            .variable("TERM", "xterm-ghostty"),
    ] {
        let report = detect(system.clone());
        assert!(is_open(&report), "{system:?}");
        assert_eq!(only_screen(&report).shares_files.value(), None);
    }
}

#[test]
fn inside_tmux_old_variables_do_not_decide() {
    let report = detect(
        FakeSystem::linux()
            .parents(&["zsh", "tmux: server"])
            .variable("TMUX", "/tmp/tmux-1000/default,100,0")
            .variable("TERM_PROGRAM", "tmux")
            .variable("TERM_PROGRAM_VERSION", "3.7")
            .variable("SSH_CONNECTION", REMOTE_LOGIN)
            .variable("GHOSTTY_RESOURCES_DIR", "/usr/share/ghostty"),
    );
    let tmux = &report.inside[0];
    assert_eq!(tmux.kind.value(), Some(&MultiplexerKind::Tmux));
    assert_eq!(tmux.version.value().map(String::as_str), Some("3.7"));
    assert!(matches!(report.screens.answer(), Answer::NotAsked { .. }));
    assert!(matches!(report.locality.answer(), Answer::NotAsked { .. }));
    assert!(report.screens.evidence().iter().any(|evidence| {
        evidence
            .observation
            .starts_with("SSH_CONNECTION is set, but")
    }));
}

#[test]
fn a_multiplexer_without_a_client_list_is_unknown() {
    let report = detect(
        FakeSystem::linux()
            .parents(&["zsh", "zellij"])
            .variable("ZELLIJ", "0"),
    );
    assert_eq!(
        report.inside[0].kind.value(),
        Some(&MultiplexerKind::Zellij)
    );
    assert!(matches!(report.screens.answer(), Answer::Unknown { .. }));
}

#[test]
fn herdr_core_is_not_taken_for_the_terminal_that_it_is_built_with() {
    let in_herdr_core = |system: FakeSystem| {
        let system = system
            .variable("TERM", "xterm-256color")
            .variable("TERM_PROGRAM", "ghostty")
            .variable("HC_TERMINAL_ID", "t1");
        let mut report = detect(system);
        let mut probe = Probe::new(&report);
        probe.feed(b"\x1bP>|ghostty 1.3.2-dev\x1b\\\x1b[?62;22c");
        probe.finish(&mut report);
        report
    };
    for (system, certainty) in [
        (
            // Whoever started it, and from where, says nothing about who is looking.
            FakeSystem::linux()
                .parents(&["bash", "herdr-core", "bash", "gnome-terminal-server"])
                .variable("SSH_CONNECTION", REMOTE_LOGIN),
            Certainty::Certain,
        ),
        (FakeSystem::windows(), Certainty::Hint),
    ] {
        let report = in_herdr_core(system);
        let [multiplexer] = report.inside.as_slice() else {
            panic!("one multiplexer");
        };
        assert_eq!(multiplexer.kind.value(), Some(&MultiplexerKind::HerdrCore));
        assert_eq!(multiplexer.kind.certainty(), Some(certainty));
        assert_eq!(multiplexer.version.value(), None);
        assert_eq!(report.screens.value(), None);
        assert!(is_open(&report));
    }
}

#[test]
fn herdr_core_is_noticed_on_the_other_side_of_ssh() {
    let ask = |version: &str| {
        let system = FakeSystem::linux()
            .parents(&["bash", "sshd-session"])
            .variable("SSH_CONNECTION", REMOTE_LOGIN)
            .variable("TERM", "xterm-256color");
        let mut report = detect(system);
        let mut probe = Probe::new(&report);
        probe.feed(format!("\x1bP>|ghostty {version}\x1b\\\x1b[?62;22c").as_bytes());
        probe.finish(&mut report);
        report
    };
    let report = ask("1.3.2-dev");
    let screen = only_screen(&report);
    let [
        Layer::Connection(_),
        Layer::Multiplexer(found),
        Layer::Terminal(_),
    ] = screen.path.as_slice()
    else {
        panic!("ssh, herdr-core and a terminal, not {:?}", screen.path);
    };
    assert_eq!(found.kind.value(), Some(&MultiplexerKind::HerdrCore));
    assert_eq!(found.kind.certainty(), Some(Certainty::Hint));
    assert_eq!(terminal(screen), None);
    // What is known about Ghostty doesn't count.
    assert_eq!(report.capabilities.hyperlinks.value(), None);
    assert_eq!(report.locality.value(), Some(&Overall::Remote));

    let ghostty = ask("1.3.2-main+e3ebb1d1b");
    assert_eq!(terminal(only_screen(&ghostty)), Some(TerminalKind::Ghostty));
}

#[test]
fn a_window_opened_from_tmux_is_not_in_tmux() {
    let report = detect(
        FakeSystem::linux()
            .parents(&["bash", "alacritty", "tmux: server"])
            .variable("TMUX", "/tmp/tmux-1000/default,100,0")
            .variable("TERM", "alacritty"),
    );
    assert!(report.inside.is_empty());
    assert_eq!(report.locality.value(), Some(&Overall::Local));
    let disputes = report.screens.evidence().iter();
    assert_eq!(
        disputes
            .filter(|evidence| evidence.stance == Stance::Against)
            .count(),
        1
    );
}

#[test]
fn an_inner_multiplexer_is_not_confused_by_the_outer_one() {
    let report = detect(
        FakeSystem::linux()
            .parents(&["bash", "zellij"])
            .variable("ZELLIJ", "0")
            .variable("TMUX", "/tmp/tmux-1000/default,100,0"),
    );
    assert_eq!(report.inside.len(), 1);
    let kind = &report.inside[0].kind;
    assert_eq!(kind.value(), Some(&MultiplexerKind::Zellij));
    assert!(kind.evidence().iter().all(|e| e.stance == Stance::For));
}

#[test]
fn term_can_tell_about_a_multiplexer_on_the_other_side_of_ssh() {
    let login = |term: &str| {
        detect(
            FakeSystem::linux()
                .parents(&["bash", "sshd"])
                .variable("SSH_CONNECTION", REMOTE_LOGIN)
                .variable("TERM", term),
        )
    };
    let report = login("tmux-256color");
    assert!(report.inside.is_empty());
    let Layer::Multiplexer(beyond) = &only_screen(&report).path[1] else {
        panic!("a multiplexer comes after the connection");
    };
    assert_eq!(beyond.kind.value(), Some(&MultiplexerKind::Tmux));
    assert_eq!(terminal(only_screen(&report)), None);

    // tmux and GNU Screen both use this name.
    let report = login("screen-256color");
    let Layer::Multiplexer(beyond) = &only_screen(&report).path[1] else {
        panic!("a multiplexer comes after the connection");
    };
    assert!(matches!(beyond.kind.answer(), Answer::Unknown { .. }));
}

#[test]
fn a_window_that_may_be_drawn_elsewhere_is_unknown() {
    let started_over_ssh =
        detect(FakeSystem::linux().parents(&["bash", "xterm", "bash", "sshd-session"]));
    assert!(is_open(&started_over_ssh));
    assert_eq!(
        terminal(only_screen(&started_over_ssh)),
        Some(TerminalKind::Xterm)
    );

    let forwarded_display = detect(
        FakeSystem::linux()
            .parents(&["bash", "xterm"])
            .variable("DISPLAY", "localhost:10.0"),
    );
    assert!(is_open(&forwarded_display));
}

#[test]
fn a_browser_can_be_anywhere() {
    let report = detect(FakeSystem::linux().parents(&["bash", "ttyd"]));
    assert!(is_open(&report));
}

#[test]
fn a_container_does_not_share_files() {
    let report = detect(
        FakeSystem::linux()
            .parents_without_init(&["bash"])
            .file("/.dockerenv", ""),
    );
    assert!(is_open(&report));
    assert_eq!(only_screen(&report).shares_files.value(), Some(&false));

    // A multiplexer outside of the container can't be seen, so one screen is a guess.
    let as_first_process = detect(
        FakeSystem::linux()
            .parents(&["bash"])
            .file("/.dockerenv", ""),
    );
    assert_eq!(as_first_process.screens.certainty(), Some(Certainty::Hint));
}

#[test]
fn term_tells_about_rex_only_on_the_other_side_of_ssh() {
    let rex = |system: FakeSystem| {
        let report = detect(system.variable("TERM", "xterm-rex"));
        only_screen(&report)
            .path
            .iter()
            .find_map(|layer| match layer {
                Layer::Multiplexer(found) => {
                    Some((found.kind.value().copied()?, found.kind.certainty()?))
                }
                _ => None,
            })
    };
    let login = FakeSystem::linux()
        .parents(&["bash", "sshd"])
        .variable("SSH_CONNECTION", REMOTE_LOGIN);
    assert_eq!(rex(login), Some((MultiplexerKind::Rex, Certainty::Likely)));
    // Another terminal that was started in Rex, with an old value.
    assert_eq!(rex(FakeSystem::linux().parents(&["bash", "kitty"])), None);
}

#[test]
fn an_inherited_vte_version_does_not_hide_rex_over_ssh() {
    let report = detect(
        FakeSystem::linux()
            .parents(&["bash", "sshd"])
            .variable("SSH_CONNECTION", REMOTE_LOGIN)
            .variable("TERM", "xterm-rex")
            .variable("VTE_VERSION", "7600"),
    );
    let Some(Nearest::Multiplexer(nearest)) = report.nearest() else {
        panic!("Rex gets what the program writes");
    };
    assert_eq!(nearest.kind.value(), Some(&MultiplexerKind::Rex));
    assert_eq!(nearest.kind.certainty(), Some(Certainty::Likely));
    // The variable can only be about what is behind Rex, and is no more than a hint.
    let Some(Layer::Terminal(behind)) = only_screen(&report).path.last() else {
        panic!("the path must end at a terminal");
    };
    assert_eq!(behind.kind.value(), Some(&TerminalKind::Vte));
    assert_eq!(behind.kind.certainty(), Some(Certainty::Hint));
}

#[test]
fn wsl_with_another_kernel_does_not_share_files_with_windows() {
    let report = detect(
        FakeSystem::linux()
            .parents(&["bash"])
            .file("/proc/sys/kernel/osrelease", "6.12.1-custom\n")
            .variable("WSL_DISTRO_NAME", "example")
            .variable("WT_SESSION", "example"),
    );
    assert_eq!(report.locality.value(), Some(&Overall::Local));
    assert_eq!(only_screen(&report).shares_files.value(), Some(&false));
}

#[test]
fn a_leaked_terminal_variable_loses_against_the_parents() {
    let report = detect(
        FakeSystem::linux()
            .parents(&["bash", "foot"])
            .variable("TERM", "foot")
            .variable("KITTY_WINDOW_ID", "1"),
    );
    let Some(Layer::Terminal(terminal)) = only_screen(&report).path.last() else {
        panic!("the path must end at a terminal");
    };
    assert_eq!(terminal.kind.value(), Some(&TerminalKind::Foot));
    let against = terminal
        .kind
        .evidence()
        .iter()
        .find(|e| e.stance == Stance::Against);
    assert_eq!(
        against.map(|e| e.observation.as_str()),
        Some("KITTY_WINDOW_ID is set")
    );
}

#[test]
fn overrides_win_and_say_so() {
    let ssh = FakeSystem::linux().parents(&["bash", "sshd"]);
    let by_user = detect(ssh.clone().variable("DETTY_LOCALITY", "local"));
    assert_eq!(by_user.locality.value(), Some(&Overall::Local));
    assert_eq!(
        only_screen(&by_user).locality.value(),
        Some(&Locality::Remote)
    );

    let by_program = Detector::with_system(ssh.clone())
        .assume_locality(Overall::Mixed)
        .detect();
    assert_eq!(by_program.locality.value(), Some(&Overall::Mixed));

    let nonsense = detect(ssh.variable("DETTY_LOCALITY", "maybe"));
    assert_eq!(nonsense.locality.value(), Some(&Overall::Remote));
}

#[test]
fn sizes_and_colors_come_without_asking_the_terminal() {
    let size = WindowSize {
        columns: 100,
        rows: 40,
        pixel_width: 1000,
        pixel_height: 800,
    };
    let system = FakeSystem::linux()
        .variable("TERM", "xterm-256color")
        .variable("COLORTERM", "truecolor");
    let report = detect(system.clone().window_size(size));
    let cell = report.capabilities.cell.value().expect("a cell size");
    assert_eq!((cell.width, cell.height), (10, 20));
    assert_eq!(
        report.capabilities.cell.certainty(),
        Some(Certainty::Likely)
    );
    let in_tmux = detect(system.clone().window_size(size).variable("TMUX", "x,1,0"));
    assert_eq!(in_tmux.capabilities.cell.certainty(), Some(Certainty::Hint));

    assert_eq!(report.capabilities.colors.value(), Some(&Colors::TrueColor));

    // Multiplexers often leave the pixels at 0.
    let no_pixels = WindowSize {
        pixel_width: 0,
        pixel_height: 0,
        ..size
    };
    let report = detect(system.window_size(no_pixels));
    assert!(report.capabilities.window.value().is_some());
    assert_eq!(report.capabilities.cell.value(), None);
}

#[test]
fn unknown_and_not_asked_differ_in_json() {
    let report = json::report(&detect(FakeSystem::linux()), Privacy::Hide);
    assert_eq!(report["schema"], json::SCHEMA);
    assert_eq!(report["locality"]["answer"], "unknown");
    assert_eq!(
        report["capabilities"]["kitty_graphics"]["answer"],
        "not asked"
    );
}

/// Not "unknown": that would mean that detty has looked.
#[test]
fn windows_says_what_was_not_looked_at() {
    let report = detect(FakeSystem::windows().variable("WT_SESSION", "1"));
    assert_eq!(report.host.platform, Platform::Windows);
    assert!(matches!(
        report.host.container.answer(),
        Answer::NotAsked { .. }
    ));
    assert!(matches!(
        report.host.machine.answer(),
        Answer::NotAsked { .. }
    ));
    assert!(matches!(
        report.locality.answer(),
        Answer::NotAsked { why } if why.contains("parent processes")
    ));
    let screen = only_screen(&report);
    assert_eq!(terminal(screen), Some(TerminalKind::WindowsTerminal));
    assert!(matches!(
        screen.shares_files.answer(),
        Answer::NotAsked { .. }
    ));

    // TERM is missing there, which says nothing. A program can still set it to `dumb`.
    assert!(!Probe::new(&report).questions().is_empty());
    let dumb = detect(FakeSystem::windows().variable("TERM", "dumb"));
    assert!(Probe::new(&dumb).questions().is_empty());
}

#[test]
fn variables_count_on_windows_as_well() {
    let login = FakeSystem::windows().variable("SSH_CONNECTION", REMOTE_LOGIN);
    let report = detect(login);
    assert_eq!(report.locality.value(), Some(&Overall::Remote));
    assert_eq!(report.locality.certainty(), Some(Certainty::Likely));

    let from_here = "192.0.2.7 50000 192.0.2.7 22";
    let report = detect(FakeSystem::windows().variable("SSH_CONNECTION", from_here));
    assert!(matches!(report.locality.answer(), Answer::Unknown { .. }));

    let report = detect(FakeSystem::windows().variable("ZELLIJ", "0"));
    let inside = report.inside.first().expect("a multiplexer");
    assert_eq!(inside.kind.value(), Some(&MultiplexerKind::Zellij));
}
