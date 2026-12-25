//! Whole situations where tmux or Rex is asked. All names, addresses and IDs are
//! invented; the addresses come from the ranges reserved for documentation.

use detty::{
    Answer, Certainty, Detector, Layer, Locality, MultiplexerKind, Nearest, Overall, Probe, Report,
    Screen, Support, TerminalKind, WindowSize,
    json::{self, Privacy},
    system::{CommandError, FakeSystem, TcpConnection},
};

const SERVER: u32 = 900;
const SOCKET: &str = "/tmp/tmux-1000/default";

/// This program in pane %1 of a tmux server with the given clients.
fn in_tmux(clients: &str) -> FakeSystem {
    let answer = format!("pane|900|%1|999|$0|3.7c|on|external\n{clients}");
    program_in_tmux().command(&["tmux", SOCKET, "list-clients"], Ok(&answer))
}

fn program_in_tmux() -> FakeSystem {
    FakeSystem::linux()
        .processes(FakeSystem::PROCESS_ID, &["program", "zsh"])
        .processes(SERVER, &["tmux: server"])
        .process(process(FakeSystem::PROCESS_ID - 1, SERVER, "zsh"))
        .variable("TERM", "tmux-256color")
        .variable("TMUX", &format!("{SOCKET},{SERVER},0"))
        .variable("TMUX_PANE", "%1")
}

fn process(id: u32, parent: u32, name: &str) -> detty::system::Process {
    detty::system::Process {
        id,
        parent,
        name: name.into(),
        executable: None,
    }
}

fn client(process: u32, identity: &str) -> String {
    format!("client|{process}|$0|/dev/pts/{process}|xterm-256color|hyperlinks|{identity}\n")
}

/// A tmux client in block `block` of a Rex server.
fn client_in_rex(system: FakeSystem, id: u32, block: &str) -> FakeSystem {
    system
        .processes(id, &["tmux: client", "fish", "rex"])
        .process_variable(id, "REX_SERVER", "unix:///run/rex.sock")
        .process_variable(id, "REX_BLOCK", block)
}

/// Rex with one app on this machine, which is process 70.
fn with_rex(system: FakeSystem) -> FakeSystem {
    with_rex_clients(
        system,
        r#"{"clients": [
        {"principal": {"kind": "peer", "transport": "unix", "pid": 70},
         "info": {"kind": "app", "name": "Rex.app", "version": "1.0.2"}},
        {"principal": {"kind": "peer", "transport": "unix", "pid": 70}},
        {"principal": {"kind": "peer", "transport": "unix", "pid": 71}, "info": {"kind": "cli"}}
    ]}"#,
    )
}

fn with_rex_clients(system: FakeSystem, clients: &str) -> FakeSystem {
    // Its answers come after the ones that a test has given already.
    let block = r#"{"session_id": "s1", "block": {"host_id": "h1"}}"#;
    let server = r#"{"host_id": "h1", "rex_version": "1.0.2"}"#;
    system
        .processes(70, &["Rex"])
        .command(&["rex", "block", "inspect"], Ok(block))
        .command(&["rex", "client", "ls"], Ok(clients))
        .command(&["rex", "whoami"], Ok(server))
}

fn detect(system: FakeSystem) -> Report {
    Detector::with_system(system).detect()
}

fn screens(report: &Report) -> &[Screen] {
    report.screens.value().expect("known screens")
}

/// The path in words, such as `["tmux", "Ghostty"]`.
fn path(screen: &Screen) -> Vec<String> {
    let name = |known: Option<String>| known.unwrap_or_else(|| "?".into());
    screen
        .path
        .iter()
        .map(|layer| match layer {
            Layer::Multiplexer(one) => name(one.kind.value().map(ToString::to_string)),
            Layer::Connection(one) => name(one.transport.value().map(ToString::to_string)),
            Layer::Terminal(one) => name(one.kind.value().map(ToString::to_string)),
            _ => "?".into(),
        })
        .collect()
}

#[test]
fn two_people_on_one_session_are_mixed() {
    let clients = client(501, "ghostty 1.3.0") + &client(601, "kitty(0.45.0)");
    let system = in_tmux(&clients)
        .processes(501, &["tmux: client", "fish", "ghostty"])
        .processes(601, &["tmux: client", "bash", "sshd-session"])
        .process_variable(601, "SSH_CONNECTION", "192.0.2.7 50000 198.51.100.1 22");
    let report = detect(system);

    assert_eq!(report.inside.len(), 1);
    let version = &report.inside[0].version;
    assert_eq!(version.value().map(String::as_str), Some("3.7c"));
    assert_eq!(version.certainty(), Some(Certainty::Certain));

    let [local, remote] = screens(&report) else {
        panic!("two screens");
    };
    assert_eq!(path(local), ["Ghostty"]);
    assert_eq!(local.locality.value(), Some(&Locality::Local));
    // tmux asked the terminal, so its name is known across ssh.
    assert_eq!(path(remote), ["ssh", "kitty"]);
    assert_eq!(remote.locality.value(), Some(&Locality::Remote));
    assert_eq!(report.locality.value(), Some(&Overall::Mixed));

    let hidden = json::report(&report, Privacy::Hide).to_string();
    assert!(!hidden.contains("192.0.2.7"));
}

#[test]
fn herdr_core_around_tmux_is_noticed_across_ssh() {
    let system = in_tmux(&client(501, "ghostty 1.3.2-dev"))
        .processes(501, &["tmux: client", "bash", "sshd-session"])
        .process_variable(501, "SSH_CONNECTION", "192.0.2.7 50000 198.51.100.1 22");
    let report = detect(system);
    assert_eq!(path(&screens(&report)[0]), ["ssh", "herdr-core", "?"]);
}

#[test]
fn old_variables_of_the_pane_do_not_matter() {
    let system = in_tmux(&client(501, ""))
        .processes(501, &["tmux: client", "ghostty"])
        .variable("SSH_CONNECTION", "192.0.2.7 50000 198.51.100.1 22");
    assert_eq!(detect(system).locality.value(), Some(&Overall::Local));
}

#[test]
fn a_detached_session_has_no_screens() {
    let report = detect(in_tmux(""));
    assert_eq!(screens(&report), []);
    // Nobody is attached, which is neither local nor remote.
    assert!(matches!(report.locality.answer(), Answer::Unknown { .. }));
}

#[test]
fn tmux_inside_rex_leads_to_the_app() {
    let system = client_in_rex(with_rex(in_tmux(&client(501, "rex 1.0.2"))), 501, "b1");
    let report = detect(system.clone());
    let [screen] = screens(&report) else {
        panic!("one screen, although the app has two connections");
    };
    assert_eq!(path(screen), ["Rex", "Rex app"]);
    assert_eq!(screen.locality.value(), Some(&Locality::Local));
    assert_eq!(screen.locality.certainty(), Some(Certainty::Certain));
    assert_eq!(screen.shares_files.value(), Some(&true));

    let calls = system.calls().list();
    assert_eq!(calls.len(), 4, "{calls:#?}");
    let of_rex = calls.iter().filter(|call| call.starts_with("rex "));
    assert!(of_rex.clone().count() == 3);
    for call in of_rex {
        assert!(call.contains("--autostart=false"), "{call}");
        // rex refuses it before the subcommand.
        let command = ["inspect", "ls", "whoami"]
            .iter()
            .find_map(|one| call.find(one));
        assert!(command < call.find("--json"), "{call}");
    }
}

#[test]
fn a_multiplexer_that_hangs_costs_its_time_once() {
    let clients = client(501, "") + &client(601, "") + &client(701, "");
    let mut system = in_tmux(&clients).command(&["rex"], Err(CommandError::TimedOut));
    for (id, block) in [(501, "b1"), (601, "b2"), (701, "b3")] {
        system = client_in_rex(system, id, block);
    }
    let report = detect(system.clone());
    let calls = system.calls().list();
    let to_rex = calls.iter().filter(|call| call.starts_with("rex ")).count();
    // The three questions about the first block, at the same time, and no more.
    assert_eq!(to_rex, 3, "{calls:#?}");

    // The people are there; only what they look at is unknown.
    assert_eq!(screens(&report).len(), 3);
    for screen in screens(&report) {
        assert_eq!(path(screen), ["Rex"]);
        assert!(matches!(screen.locality.answer(), Answer::NotInTime { .. }));
    }
    // Worth asking again, unlike an answer that stays unknown.
    assert!(matches!(report.locality.answer(), Answer::NotInTime { .. }));
}

#[test]
fn no_answer_is_unknown_and_not_an_empty_list() {
    for error in [
        CommandError::NotFound,
        CommandError::TimedOut,
        CommandError::Failed,
    ] {
        let report = detect(program_in_tmux().command(&["tmux"], Err(error)));
        assert_eq!(
            report.inside[0].kind.value(),
            Some(&MultiplexerKind::Tmux),
            "{error:?}"
        );
        let answer = report.locality.answer();
        match error {
            CommandError::TimedOut => assert!(matches!(answer, Answer::NotInTime { .. })),
            _ => assert!(matches!(answer, Answer::Unknown { .. })),
        }
    }
}

#[test]
fn sudo_removes_the_variables_but_the_shell_still_has_them() {
    let shell = FakeSystem::PROCESS_ID - 1;
    let system = FakeSystem::linux()
        .processes(SERVER, &["tmux: server"])
        .process(process(FakeSystem::PROCESS_ID, shell, "program"))
        .process(process(shell, SERVER, "zsh"))
        .process_variable(shell, "TMUX", &format!("{SOCKET},{SERVER},0"))
        .process_variable(shell, "TMUX_PANE", "%1")
        .command(
            &["tmux", SOCKET],
            Ok("pane|900|%1|999|$0|3.7c|on|external\n"),
        );
    assert_eq!(screens(&detect(system)), []);
}

#[test]
fn a_variable_of_another_server_is_not_used() {
    let other = in_tmux("").variable("TMUX", "/tmp/other,77,0");
    let report = detect(other.clone());
    assert_eq!(report.screens.value(), None);
    assert!(other.calls().list().is_empty());

    // The right server can still be found through its command line.
    let known = other.process_arguments(SERVER, &["tmux", "new"]);
    assert_eq!(screens(&detect(known)), []);
}

#[test]
fn a_process_that_is_not_the_client_is_ignored() {
    // As in a container, where the ID of the client means something else.
    let system = in_tmux(&client(501, "ghostty 1.3.0"))
        .processes(501, &["cron", "sshd"])
        .process_variable(501, "SSH_CONNECTION", "192.0.2.7 50000 198.51.100.1 22");
    let report = detect(system);
    let [screen] = screens(&report) else {
        panic!("one screen");
    };
    assert_eq!(path(screen), ["Ghostty"]);
    assert_eq!(screen.locality.value(), None);
}

#[test]
fn a_client_in_a_multiplexer_that_does_not_tell_is_unknown() {
    let system = in_tmux(&client(501, "")).processes(501, &["tmux: client", "sh", "zellij"]);
    let report = detect(system);
    assert_eq!(path(&screens(&report)[0]), ["Zellij"]);
    assert_eq!(report.locality.value(), None);
}

#[test]
fn tmux_in_tmux_is_followed_and_a_loop_ends() {
    let outer = 800;
    let system = in_tmux(&client(501, "tmux 3.7c"))
        .processes(outer, &["tmux: server"])
        .processes(501, &["tmux: client"])
        .process(process(501, outer, "tmux: client"))
        .process_variable(501, "TMUX", "/tmp/outer,800,4")
        .process_variable(501, "TMUX_PANE", "%9")
        .processes(301, &["tmux: client", "foot"]);
    let nested = system.clone().command(
        &["tmux", "/tmp/outer"],
        Ok("pane|800|%9|501|$4|3.6|off|external\nclient|301|$4|/dev/pts/3|foot|hyperlinks|foot(1.25.0)\n"),
    );
    let report = detect(nested);
    assert_eq!(path(&screens(&report)[0]), ["tmux", "foot"]);
    assert_eq!(report.locality.value(), Some(&Overall::Local));

    // Two servers that seem to show each other.
    let looping = system.command(
        &["tmux", "/tmp/outer"],
        Ok("pane|800|%9|501|$4|3.6|off|external\nclient|501|$4|/dev/pts/3|tmux||\n"),
    );
    assert_eq!(detect(looping).locality.value(), None);
}

#[test]
fn asking_can_be_turned_off() {
    let system = in_tmux(&client(501, ""));
    let report = Detector::with_system(system.clone())
        .ask_multiplexers(None)
        .detect();
    assert!(matches!(report.screens.answer(), Answer::NotAsked { .. }));
    assert!(system.calls().list().is_empty());
}

#[test]
fn a_program_directly_in_rex_is_shown_by_its_app() {
    let system = with_rex(
        FakeSystem::mac()
            .parents(&["fish", "rex"])
            .variable("REX_SERVER", "unix:///run/rex.sock")
            .variable("REX_BLOCK", "b1"),
    );
    let report = detect(system);
    let [screen] = screens(&report) else {
        panic!("one screen");
    };
    let Some(Layer::Terminal(terminal)) = screen.path.last() else {
        panic!("the path must end at a terminal");
    };
    assert_eq!(terminal.kind.value(), Some(&TerminalKind::Rex));
    assert_eq!(report.locality.value(), Some(&Overall::Local));
}

/// This program in a block of a Rex server on this Mac.
fn in_rex(clients: &[&str]) -> FakeSystem {
    in_rex_on(FakeSystem::mac(), clients)
}

fn in_rex_on(system: FakeSystem, clients: &[&str]) -> FakeSystem {
    let system = system
        .parents(&["fish", "rex"])
        .variable("TERM", "xterm-256color")
        .variable("REX_SERVER", "unix:///run/rex.sock")
        .variable("REX_BLOCK", "b1");
    let clients = format!(r#"{{"clients": [{}]}}"#, clients.join(","));
    with_rex_clients(system, &clients)
}

/// What Rex told about its app on the same Mac: two connections of one process.
const APP_ON_THIS_MAC: &str = r#"
    {"client_id": "c1", "connection_state": "connected", "session_ids": ["s1", "s2"],
     "info": {"kind": "app", "platform": "macos", "name": "Rex", "version": "1.0.2",
              "label": "atlas"},
     "principal": {"kind": "peer", "transport": "unix", "display": "uid 501",
                   "uid": 501, "gid": 20, "pid": 70}},
    {"client_id": "c2", "connection_state": "connected",
     "principal": {"kind": "peer", "transport": "unix", "display": "uid 501",
                   "uid": 501, "gid": 20, "pid": 70}}"#;

/// And about its app on another device.
const APP_ON_A_TABLET: &str = r#"
    {"client_id": "c3", "connection_state": "connected", "session_ids": ["s1", "s2"],
     "info": {"kind": "app", "platform": "ios", "name": "Rex",
              "version": "1.0.4", "label": "tablet"},
     "principal": {"kind": "tailscale", "transport": "tailscale",
                   "display": "someone@example.com", "remote_addr": "192.0.2.7:40000",
                   "user_id": "user-1", "login_name": "someone@example.com",
                   "node": "my-tablet", "path": ["tailscale"]}}"#;

/// A `rex` command that is running.
const REX_COMMAND: &str = r#"
    {"client_id": "c4", "connection_state": "connected",
     "info": {"kind": "cli", "platform": "macos", "name": "rex", "version": "1.0.1"},
     "principal": {"kind": "peer", "transport": "unix", "display": "uid 501",
                   "uid": 501, "gid": 20, "pid": 71}}"#;

#[test]
fn rex_on_this_mac_and_on_a_tablet_is_mixed() {
    let report = detect(in_rex(&[APP_ON_THIS_MAC, APP_ON_A_TABLET, REX_COMMAND]));
    let [here, there] = screens(&report) else {
        panic!("two screens");
    };
    assert_eq!(path(here), ["Rex app"]);
    assert_eq!(here.locality.value(), Some(&Locality::Local));
    assert_eq!(here.locality.certainty(), Some(Certainty::Certain));
    assert_eq!(path(there), ["Tailscale", "Rex app"]);
    assert_eq!(there.locality.value(), Some(&Locality::Remote));
    // Rex would also list an app on this Mac that came over the network.
    assert_eq!(there.locality.certainty(), Some(Certainty::Likely));
    assert_eq!(report.locality.value(), Some(&Overall::Mixed));

    let hidden = json::report(&report, Privacy::Hide).to_string();
    for private in ["192.0.2.7", "my-tablet"] {
        assert!(!hidden.contains(private), "{private}");
    }
    // The account isn't needed, so it isn't even kept.
    let shown = json::report(&report, Privacy::Show).to_string();
    assert!(shown.contains("my-tablet") && !shown.contains("someone@example.com"));
}

#[test]
fn a_tablet_that_comes_or_leaves_is_news_and_a_command_is_not() {
    let with = |clients: &[&str]| Detector::with_system(in_rex(clients));
    let alone = with(&[APP_ON_THIS_MAC]).detect();
    let commanded = [APP_ON_THIS_MAC, REX_COMMAND];
    assert_eq!(with(&commanded).detect_again(&alone), None);

    let both = with(&[APP_ON_THIS_MAC, APP_ON_A_TABLET])
        .detect_again(&alone)
        .expect("somebody came");
    assert_eq!(both.locality.value(), Some(&Overall::Mixed));
    let turned = [APP_ON_A_TABLET, APP_ON_THIS_MAC];
    assert_eq!(with(&turned).detect_again(&both), None);

    let left = with(&[APP_ON_A_TABLET])
        .detect_again(&both)
        .expect("somebody left");
    assert_eq!(left.locality.value(), Some(&Overall::Remote));
}

#[test]
fn one_late_answer_of_rex_is_not_news() {
    let report = detect(in_rex(&[APP_ON_THIS_MAC, APP_ON_A_TABLET]));
    for late in ["block", "client", "whoami"] {
        let busy = FakeSystem::mac().command(&["rex", late], Err(CommandError::TimedOut));
        let busy = in_rex_on(busy, &[APP_ON_THIS_MAC, APP_ON_A_TABLET]);
        let newer = Detector::with_system(busy).detect_again(&report);
        assert_eq!(newer, None, "{late}");
    }
}

/// A login from an ssh client on the same machine, whose parents are given.
fn login_from_here(system: FakeSystem, parents: &[&str]) -> FakeSystem {
    let programs = [&["ssh"], parents].concat();
    system
        .parents(&["zsh", "sshd-session"])
        .variable("SSH_CONNECTION", "::1 50000 ::1 22")
        .processes(500, &programs)
        .tcp_connection(
            500,
            TcpConnection {
                local: "[::1]:50000".parse().expect("an address"),
                remote: "[::1]:22".parse().expect("an address"),
            },
        )
}

#[test]
fn ssh_to_the_same_machine_leads_to_the_terminal_of_the_client() {
    let report = detect(login_from_here(FakeSystem::mac(), &["zsh", "ghostty"]));
    let screens = report.screens.value().expect("one screen");
    let [screen] = &screens[..] else {
        panic!("one screen, not {screens:#?}");
    };
    assert!(matches!(
        &screen.path[..],
        [Layer::Connection(_), Layer::Terminal(_)]
    ));
    assert_eq!(report.locality.value(), Some(&Overall::Local));
    // The connection can be shared with another ssh client.
    assert_eq!(report.locality.certainty(), Some(Certainty::Likely));
}

#[test]
fn ssh_inside_ssh_is_as_remote_as_the_first_one() {
    let system = login_from_here(FakeSystem::linux(), &["bash", "sshd"]).process_variable(
        500,
        "SSH_CONNECTION",
        "192.0.2.7 40000 198.51.100.1 22",
    );
    assert_eq!(detect(system).locality.value(), Some(&Overall::Remote));
}

#[test]
fn an_ssh_client_without_a_terminal_says_nothing() {
    // As for a tunnel in the background.
    let report = detect(login_from_here(FakeSystem::linux(), &[]));
    assert_eq!(report.locality.value(), None);
}

#[test]
fn ssh_from_a_rex_block_leads_to_the_rex_app() {
    let system = login_from_here(with_rex(FakeSystem::mac()), &["zsh", "rex"])
        .process_variable(500, "REX_SERVER", "unix:///run/rex.sock")
        .process_variable(500, "REX_BLOCK", "b1");
    let report = detect(system);
    let [screen] = screens(&report) else {
        panic!("one screen, not {:#?}", report.screens);
    };
    assert!(matches!(
        &screen.path[..],
        [
            Layer::Connection(_),
            Layer::Multiplexer(_),
            Layer::Terminal(_)
        ]
    ));
    assert_eq!(report.locality.value(), Some(&Overall::Local));
}

/// Stock macOS ssh (500), zsh (499), login (498), Rex (497).
fn hidden_rex(system: FakeSystem) -> FakeSystem {
    let system = login_from_here(system, &["zsh", "login", "rex"])
        .command(
            &["rex", "whoami"],
            Ok(r#"{"pid":497,"endpoint":"unix:///run/rex.sock","host_id":"h1","principal":{"transport":"unix"}}"#),
        )
        .command(
            &["rex", "session", "ls"],
            Ok(r#"{"sessions":[{"session_id":"session:a"}]}"#),
        )
        .command(
            &["rex", "block", "ls", "--local", "session:a"],
            Ok(r#"{"blocks":[
            {"block_id":"block:b","creator_name":"com.superlogical.terminal","host_id":"h1"},
            {"block_id":"block:a","creator_name":"com.superlogical.terminal","host_id":"h1"}
        ]}"#),
        )
        .command(
            &["rex", "block:b", "process"],
            Ok(r#"{"child":{"pid":123}}"#),
        )
        .command(
            &["rex", "block:a", "process"],
            Ok(r#"{"child":{"pid":498}}"#),
        )
        .command(
            &["rex", "block:a", "inspect"],
            Ok(r#"{"session_id":"s1","block":{"block_id":"block:a","host_id":"h1"}}"#),
        );
    with_rex(system)
}

#[test]
fn hidden_rex_variables_use_the_pane_that_started_the_ssh_clients_login() {
    let system = hidden_rex(FakeSystem::mac());
    let calls = system.calls();
    let detector = Detector::with_system(system);
    assert!(detector.detect_quickly().locality.value().is_none());
    assert!(calls.list().is_empty());
    let report = detector.detect();
    assert_eq!(report.locality.value(), Some(&Overall::Local));
    assert_eq!(path(&screens(&report)[0]), ["ssh", "Rex", "Rex app"]);
    assert!(
        calls
            .list()
            .iter()
            .all(|call| call.contains("--autostart=false"))
    );
}

/// Rex 1.0.2 has no `--local`, and lists the blocks of other machines, too.
#[test]
fn an_older_rex_leads_to_the_hidden_block_as_well() {
    let system = FakeSystem::mac()
        .command(&["rex", "ls", "--local"], Err(CommandError::Failed))
        .command(
            &["rex", "block", "ls", "session:a"],
            Ok(r#"{"blocks":[
            {"block_id":"block:c","creator_name":"com.superlogical.terminal","host_id":"h2"},
            {"block_id":"block:a","creator_name":"com.superlogical.terminal","host_id":"h1"}
        ]}"#),
        )
        .command(&["rex", "block:c", "process"], Err(CommandError::Failed));
    let report = detect(hidden_rex(system));
    assert_eq!(report.locality.value(), Some(&Overall::Local));
    assert_eq!(path(&screens(&report)[0]), ["ssh", "Rex", "Rex app"]);
}

#[test]
fn recovering_a_local_block_does_not_make_its_viewers_local() {
    let clients = format!(r#"{{"clients":[{APP_ON_THIS_MAC},{APP_ON_A_TABLET}]}}"#);
    let system = FakeSystem::mac().command(&["rex", "client", "ls"], Ok(&clients));
    assert_eq!(
        detect(hidden_rex(system)).locality.value(),
        Some(&Overall::Mixed)
    );
}

#[test]
fn a_wrong_server_or_unproven_block_cannot_identify_rex_viewers() {
    for (args, reply) in [
        (
            &["rex", "whoami"][..],
            r#"{"pid":88,"endpoint":"unix:///run/rex.sock","host_id":"h1","principal":{"transport":"unix"}}"#,
        ),
        (
            &["rex", "whoami"],
            r#"{"pid":497,"endpoint":"unix:///run/rex.sock","host_id":"h1","principal":{"transport":"unix","path":["login-server"]}}"#,
        ),
        (&["rex", "block:b", "process"], r#"{"child":{"pid":498}}"#),
        (&["rex", "block:b", "process"], r#"{}"#),
        (&["rex", "block:a", "process"], r#"{"child":null}"#),
        (
            &["rex", "inspect"],
            r#"{"session_id":"s1","block":{"block_id":"block:a","host_id":"elsewhere"}}"#,
        ),
    ] {
        let system = FakeSystem::mac().command(args, Ok(reply));
        let report = detect(hidden_rex(system));
        assert!(
            matches!(report.locality.answer(), Answer::Unknown { .. }),
            "{reply}"
        );
    }
}

#[test]
fn a_slow_block_search_stays_a_timeout() {
    let system = FakeSystem::mac().command(&["rex", "process"], Err(CommandError::TimedOut));
    assert!(matches!(
        detect(hidden_rex(system)).locality.answer(),
        Answer::NotInTime { .. }
    ));
}

#[test]
fn kitty_images_through_tmux_need_the_option_and_every_terminal() {
    let answer = |option: &str, clients: &str| {
        let output = format!("pane|900|%1|999|$0|3.7c|{option}|external\n{clients}");
        let system = program_in_tmux()
            .processes(501, &["tmux: client", "fish", "ghostty"])
            .processes(601, &["tmux: client", "fish", "wezterm-gui"])
            .processes(701, &["tmux: client", "fish", "foot"])
            .command(&["tmux", SOCKET, "list-clients"], Ok(&output));
        let through = detect(system).capabilities.kitty_through_tmux;
        through.value().copied()
    };
    let (ghostty, wezterm, foot) = (client(501, ""), client(601, ""), client(701, ""));
    assert_eq!(answer("on", &ghostty), Some(Support::Yes));
    assert_eq!(answer("off", &ghostty), Some(Support::No));
    assert_eq!(
        answer("on", &format!("{ghostty}{wezterm}")),
        Some(Support::No)
    );
    assert_eq!(answer("on", &format!("{ghostty}{foot}")), None);
    assert_eq!(answer("on", ""), None);
    // Before 3.3 there was no option, and everything passed.
    assert_eq!(answer("", &ghostty), Some(Support::Yes));
}

#[test]
fn only_who_is_attached_is_news() {
    let with = |clients: &[String]| Detector::with_system(in_tmux(&clients.concat()));
    let (one, other) = (client(501, "foot(1.25.0)"), client(502, "ghostty 1.3.0"));
    let both = [one.clone(), other.clone()];

    let mut report = with(&both).detect();
    assert_eq!(with(&both).detect_again(&report), None);
    let turned = [other.clone(), one.clone()];
    assert_eq!(with(&turned).detect_again(&report), None);

    // What the terminal says itself isn't news either.
    let mut probe = Probe::new(&report);
    probe.feed(b"\x1bP>|tmux 9.9\x1b\\\x1b[?62;4c");
    probe.finish(&mut report);
    assert_eq!(with(&both).detect_again(&report), None);

    let newer = with(&[one]).detect_again(&report).expect("somebody left");
    assert_eq!(screens(&newer).len(), 1);
    assert!(with(&[]).detect_again(&newer).is_some());
}

#[test]
fn an_answer_that_is_late_is_not_news() {
    let report = detect(in_tmux(&client(501, "")));
    let busy = program_in_tmux().command(&["tmux"], Err(CommandError::TimedOut));
    assert_eq!(Detector::with_system(busy).detect_again(&report), None);
    // But the answer that follows a late one is.
    let busy = program_in_tmux().command(&["tmux"], Err(CommandError::TimedOut));
    let late = detect(busy);
    let detector = Detector::with_system(in_tmux(&client(501, "")));
    assert!(detector.detect_again(&late).is_some());
}

#[test]
fn tmux_ignores_the_clipboard_by_default_and_passes_links_on() {
    let system = in_tmux(&client(501, "")).processes(501, &["tmux: client", "fish", "ghostty"]);
    let mut report = detect(system.clone());
    assert_eq!(report.capabilities.clipboard.value(), Some(&Support::No));
    assert_eq!(report.capabilities.hyperlinks.value(), Some(&Support::Yes));

    // The features that tmux lists can't change that.
    let mut probe = Probe::new(&report);
    probe.feed(b"\x1b[?1;2;4;52c");
    probe.finish(&mut report);
    assert_eq!(report.capabilities.clipboard.value(), Some(&Support::No));

    // Without asking, nothing is known about either.
    let quick = Detector::with_system(system).detect_quickly();
    for fact in [
        &quick.capabilities.clipboard,
        &quick.capabilities.hyperlinks,
    ] {
        assert!(matches!(fact.answer(), Answer::NotAsked { .. }));
    }
}

#[test]
fn a_size_that_tmux_made_up_is_unknown() {
    let window = |cell: (u16, u16)| WindowSize {
        columns: 80,
        rows: 23,
        pixel_width: 80 * cell.0,
        pixel_height: 23 * cell.1,
    };
    let in_window = |cell, reply: &[u8]| {
        let mut report = detect(in_tmux(&client(501, "")).window_size(window(cell)));
        let before = report.capabilities.cell.value().copied();
        let mut probe = Probe::new(&report);
        probe.feed(reply);
        probe.finish(&mut report);
        assert_eq!(report.capabilities.cell.value().copied(), before);
        let window = *report.capabilities.window.value().expect("a size");
        (before.map(|size| (size.width, size.height)), window)
    };

    let (cell, seen) = in_window((16, 32), b"\x1b[6;32;16t\x1b[?1;2;4c");
    assert_eq!(cell, None);
    assert_eq!((seen.columns, seen.rows), (80, 23));
    assert_eq!((seen.pixel_width, seen.pixel_height), (0, 0));

    let (cell, seen) = in_window((9, 18), b"\x1b[6;18;9t\x1b[?1;2;4c");
    assert_eq!(cell, Some((9, 18)));
    assert_eq!(seen, window((9, 18)));
}

#[test]
fn a_size_that_tmux_made_up_is_unknown_across_ssh_too() {
    // ssh passes on the size of the window that it runs in.
    let system = FakeSystem::linux()
        .parents(&["bash", "sshd-session"])
        .variable("SSH_CONNECTION", "192.0.2.7 50000 198.51.100.1 22")
        .variable("TERM", "xterm-256color")
        .window_size(WindowSize {
            columns: 80,
            rows: 23,
            pixel_width: 1280,
            pixel_height: 736,
        });
    let mut report = detect(system);
    let mut probe = Probe::new(&report);
    probe.feed(b"\x1bP>|tmux 3.7c\x1b\\\x1b[6;32;16t\x1b[?1;2;4c");
    probe.finish(&mut report);
    assert_eq!(report.capabilities.cell.value(), None);
    let [screen] = screens(&report) else {
        panic!("one screen");
    };
    assert!(matches!(
        &screen.path[..],
        [
            Layer::Connection(_),
            Layer::Multiplexer(_),
            Layer::Terminal(_)
        ]
    ));
    assert_eq!(report.locality.value(), Some(&Overall::Remote));
}

/// tmux with an answer to everything, also about the size of a cell.
const TMUX_ANSWERS: &[u8] = b"\x1bP>|tmux 9.9\x1b\\\x1b[6;20;10t\x1b[?2026;1$y\x1b[?62;4c";

fn answered(mut report: Report, answers: &[u8]) -> Report {
    let mut probe = Probe::new(&report);
    probe.feed(answers);
    probe.finish(&mut report);
    report
}

#[test]
fn a_newer_report_keeps_what_tmux_said_about_itself() {
    let (one, other) = (client(501, "foot(1.25.0)"), client(502, "ghostty 1.3.0"));
    let first = answered(detect(in_tmux(&one)), TMUX_ANSWERS);
    assert!(first.capabilities.cell.value().is_some());
    assert!(first.capabilities.sixel.value().is_some());

    let look = |clients: &str, before| {
        let detector = Detector::with_system(in_tmux(clients));
        detector.detect_again(before).expect("news")
    };
    let second = look(&format!("{one}{other}"), &first);
    let can = &second.capabilities;
    assert_eq!(screens(&second).len(), 2);
    assert_eq!(
        can.synchronized_output,
        first.capabilities.synchronized_output
    );
    assert_eq!(can.sixel, first.capabilities.sixel);
    assert_eq!(second.inside[0].kind, first.inside[0].kind);
    // This is the size in whichever terminal was attached then.
    assert_eq!(can.cell.value(), None);

    // The third report gets them from the second one.
    let third = look(&other, &second);
    assert_eq!(third.capabilities.sixel, first.capabilities.sixel);
}

#[test]
fn the_answers_to_a_quick_report_reach_the_full_one() {
    let quick = Detector::with_system(in_tmux(&client(501, ""))).detect_quickly();
    let quick = answered(quick, TMUX_ANSWERS);
    let full = Detector::with_system(in_tmux(&client(501, "")))
        .detect_again(&quick)
        .expect("now it is known who is attached");
    assert_eq!(screens(&full).len(), 1);
    let synchronized = full.capabilities.synchronized_output.value();
    assert_eq!(synchronized, Some(&Support::Yes));
}

#[test]
fn a_round_that_broke_off_does_not_replace_a_full_one() {
    let first = answered(detect(in_tmux(&client(501, ""))), TMUX_ANSWERS);
    let first = answered(first, b"");
    assert!(first.capabilities.sixel.value().is_some());
    let detector = Detector::with_system(in_tmux(""));
    let second = detector.detect_again(&first).expect("nobody is left");
    assert_eq!(second.capabilities.sixel, first.capabilities.sixel);
}

/// It can hand on what the attached terminal says, and another one may look now.
#[test]
fn the_answers_through_rex_are_not_kept() {
    let first = detect(in_rex(&[APP_ON_THIS_MAC]));
    let first = answered(first, b"\x1b[?2026;1$y\x1b[?62;4c");
    assert!(first.capabilities.sixel.value().is_some());
    let second = Detector::with_system(in_rex(&[APP_ON_A_TABLET]))
        .detect_again(&first)
        .expect("somebody else came");
    assert!(matches!(
        second.capabilities.sixel.answer(),
        Answer::NotAsked { .. }
    ));
}

#[test]
fn the_nearest_layer_is_the_multiplexer_or_else_the_terminal() {
    let report = detect(in_tmux(&client(501, "foot(1.25.0)")));
    let Some(Nearest::Multiplexer(nearest)) = report.nearest() else {
        panic!("{:?}", report.nearest());
    };
    assert_eq!(nearest.kind.value(), Some(&MultiplexerKind::Tmux));

    let report = detect(FakeSystem::linux().parents(&["foot"]));
    let Some(Nearest::Terminal(nearest)) = report.nearest() else {
        panic!("{:?}", report.nearest());
    };
    assert_eq!(nearest.kind.value(), Some(&TerminalKind::Foot));
}

#[test]
fn a_tmux_client_in_a_terminal_built_with_vte_keeps_the_exact_name() {
    // tmux passes on what the terminal called itself, and VTE only names the engine.
    for (parent, expected) in [
        ("gnome-terminal-server", TerminalKind::GnomeTerminal),
        ("some-new-terminal", TerminalKind::Vte),
    ] {
        let system =
            in_tmux(&client(501, "VTE(7600)")).processes(501, &["tmux: client", "bash", parent]);
        let report = Detector::with_system(system).detect();
        let screens = report.screens.value().expect("known screens");
        let Some(Layer::Terminal(terminal)) = screens[0].path.last() else {
            panic!("the path must end at a terminal");
        };
        assert_eq!(terminal.kind.value(), Some(&expected));
        let version = terminal.version.value().map(String::as_str);
        let is_vte = expected == TerminalKind::Vte;
        assert_eq!(version, is_vte.then_some("7600"));
    }
}
