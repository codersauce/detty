//! tmux: lists the clients that show the session of a pane.

use super::{Asker, Attached, Open, Passes, Session, programs};
use crate::{
    environment::plain_text,
    fact::{
        Certainty::{Certain, Likely},
        Claims, Fact, Source,
    },
    identity, quirks,
    report::{MultiplexerKind::Tmux, Support},
    system::System,
    viewpoint::{Client, Viewpoint},
};

/// `|` and not a tab: tmux replaces control characters in its output.
const PANE_FORMAT: &str = "pane|#{pid}|#{pane_id}|#{pane_pid}|#{session_id}|#{version}|#{allow-passthrough}|#{set-clipboard}";
/// The last field comes from the terminal and can contain anything.
const CLIENT_FORMAT: &str = "client|#{client_pid}|#{session_id}|#{client_tty}|#{client_termname}|#{client_termfeatures}|#{client_termtype}";

/// Asks the server that `viewpoint` is in. `server` is the process that was found
/// among the parents, if there was one.
pub(crate) fn ask<S: System>(
    asker: &Asker<'_, S>,
    viewpoint: &Viewpoint<'_, S>,
    server: Option<u32>,
) -> Result<Session, Open> {
    let system = viewpoint.system();
    // The variable can be missing, or belong to another server.
    let from_variable = viewpoint
        .session_variable("TMUX")
        .and_then(|variable| address(&variable))
        .filter(|(_, process)| server.is_none_or(|server| server == *process));
    let (socket, server) = from_variable
        .or_else(|| {
            let server = server?;
            Some((socket_of(system, server)?, server))
        })
        .ok_or("nothing tells where the tmux server listens")?;

    let executable = system
        .process(server)
        .and_then(|process| process.executable);
    let list = [
        "-S",
        &socket,
        "list-panes",
        "-a",
        "-F",
        PANE_FORMAT,
        ";",
        "list-clients",
        "-F",
        CLIENT_FORMAT,
    ];
    let output = asker
        .run(Tmux, &programs(executable, "tmux"), &[&list])
        .remove(0)?;
    let pane = Pane {
        lineage: viewpoint.lineage(),
        variable: viewpoint.session_variable("TMUX_PANE"),
    };
    read(system, &output, server, &pane)
}

/// Reads `TMUX`: the socket, the ID of the server process, and a session that may
/// have changed since.
fn address(variable: &str) -> Option<(String, u32)> {
    let mut parts = variable.rsplitn(3, ',').skip(1);
    let server = parts.next()?.parse().ok()?;
    let socket = parts.next().filter(|socket| socket.starts_with('/'))?;
    Some((socket.to_owned(), server))
}

/// Finds the socket in the command line that started the server. The answer is
/// checked later, because it has the ID of the server.
fn socket_of(system: &impl System, server: u32) -> Option<String> {
    let arguments = system.process_arguments(server)?;
    let mut name = "default".to_owned();
    let mut arguments = arguments.into_iter().skip(1);
    while let Some(argument) = arguments.next() {
        // Options can be joined, and their value too: `-2L name`, `-Lname`.
        let Some(letters) = argument.strip_prefix('-') else {
            break;
        };
        let Some(position) = letters.find(['c', 'f', 'L', 'S', 'T']) else {
            continue;
        };
        let (option, joined) = letters[position..].split_at(1);
        let value = if joined.is_empty() {
            arguments.next()?
        } else {
            joined.to_owned()
        };
        match option {
            "S" => return value.starts_with('/').then_some(value),
            "L" => name = value,
            _ => {}
        }
    }
    let folder = system
        .process_variable(server, "TMUX_TMPDIR")
        .filter(|folder| folder.starts_with('/'))
        .unwrap_or_else(|| "/tmp".into());
    Some(format!("{folder}/tmux-{}/{name}", system.user_id()?))
}

/// What is known about the pane that the program is in.
struct Pane {
    /// The program and its parents. One of them is the first process of the pane.
    lineage: Vec<u32>,
    /// `TMUX_PANE`, for when the parents can't be seen.
    variable: Option<String>,
}

fn read(system: &impl System, output: &str, server: u32, pane: &Pane) -> Result<Session, Open> {
    let mut version = None;
    let mut set_clipboard = "";
    // A window can be linked into several sessions.
    let mut by_process = Vec::new();
    let mut by_variable = Vec::new();
    for line in output.lines() {
        let fields: Vec<&str> = line.split('|').collect();
        let [
            "pane",
            answered_by,
            id,
            process,
            session,
            tmux_version,
            option,
            clipboard,
        ] = fields[..]
        else {
            continue;
        };
        if answered_by.parse() != Ok(server) {
            return Err("another tmux server answered".into());
        }
        version = version.or_else(|| plain_text(tmux_version));
        // An option of the server, so it is the same in every line.
        set_clipboard = clipboard;
        if process
            .parse()
            .is_ok_and(|process| pane.lineage.contains(&process))
        {
            by_process.push((session, option));
        }
        if Some(id) == pane.variable.as_deref() {
            by_variable.push((session, option));
        }
    }
    if version.is_none() {
        // A running server has at least one pane, so this isn't an answer.
        return Err("tmux's answer can't be read".into());
    }
    let panes = if by_process.is_empty() {
        by_variable
    } else {
        by_process
    };
    let Some((_, option)) = panes.first() else {
        return Err("tmux doesn't have the pane that this runs in".into());
    };
    let passthrough = quirks::passthrough(option);

    let mut clients = Vec::new();
    let mut features = Vec::new();
    for line in output.lines() {
        let fields: Vec<&str> = line.splitn(7, '|').collect();
        let [
            "client",
            process,
            session,
            tty,
            term,
            known_features,
            identity,
        ] = fields[..]
        else {
            continue;
        };
        // Without a terminal, it is a script that controls tmux.
        if tty.is_empty() || !panes.iter().any(|(shown, _)| *shown == session) {
            continue;
        }
        if let Ok(process) = process.parse() {
            features.push(known_features);
            clients.push(Attached::Process(Client::new(
                system,
                Tmux,
                process,
                plain_text(term),
                identity::parse(identity),
            )));
        }
    }
    Ok(Session {
        version,
        passthrough,
        passes: passes(set_clipboard, &features),
        clients,
    })
}

/// `set_clipboard` is the option, and `features` has what tmux knows about the terminal
/// of each client.
fn passes(set_clipboard: &str, features: &[&str]) -> Passes {
    let all_have = |wanted: &str| {
        let has = |list: &&str| list.split(',').any(|feature| feature == wanted);
        features.iter().all(has)
    };
    let known = |support, certainty, observation: &str| {
        Fact::known(support, certainty, Source::Multiplexer, observation)
    };
    let nobody = || Claims::new().decide("nobody is attached");
    let clipboard = match set_clipboard {
        // The default. It only lets tmux itself set the clipboard.
        "external" | "off" => known(
            Support::No,
            Certain,
            &format!("set-clipboard is {set_clipboard}, so tmux ignores it from programs"),
        ),
        "on" if features.is_empty() => nobody(),
        "on" if all_have("clipboard") => known(
            Support::Yes,
            Likely,
            "set-clipboard is on, and tmux knows it of every terminal",
        ),
        "on" => Claims::new().decide("tmux doesn't know it of every terminal"),
        _ => Claims::new().decide("tmux doesn't tell"),
    };
    let hyperlinks = if features.is_empty() {
        nobody()
    } else if all_have("hyperlinks") {
        known(Support::Yes, Likely, "tmux knows it of every terminal")
    } else {
        known(
            Support::No,
            Likely,
            "tmux doesn't know it of every terminal, and leaves links out there",
        )
    };
    Passes {
        clipboard,
        hyperlinks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{identity::Name, report::TerminalKind, system::FakeSystem};

    const SERVER: u32 = 900;
    const OUTPUT: &str = "\
pane|900|%0|10|$0|3.7c|off|on
pane|900|%1|20|$1|3.7c|on|on
pane|900|%1|20|$2|3.7c|on|on
client|501|$0|/dev/ttys001|xterm-256color||
client|502|$1|/dev/ttys002|xterm-ghostty|clipboard,hyperlinks|ghostty 1.3.0
client|503|$2|/dev/ttys003|xterm-256color|clipboard|odd | name
client|504|$1||||
garbage
";

    fn ask_for(lineage: &[u32], variable: Option<&str>) -> Result<Session, Open> {
        let pane = Pane {
            lineage: lineage.to_vec(),
            variable: variable.map(Into::into),
        };
        read(&FakeSystem::linux(), OUTPUT, SERVER, &pane)
    }

    fn processes(lineage: &[u32], variable: Option<&str>) -> Vec<u32> {
        ask_for(lineage, variable)
            .expect("an answer")
            .clients
            .iter()
            .map(|client| match client {
                Attached::Process(client) => client.process,
                Attached::App(_) => panic!("tmux has no apps"),
            })
            .collect()
    }

    #[test]
    fn clients_of_every_session_with_the_pane_count() {
        assert_eq!(processes(&[77, 20], None), [502, 503]);
        assert_eq!(processes(&[], Some("%0")), [501]);
    }

    #[test]
    fn the_process_of_the_pane_beats_the_variable() {
        assert_eq!(processes(&[77, 10], Some("%1")), [501]);
    }

    #[test]
    fn answers_that_do_not_fit_are_errors() {
        assert!(ask_for(&[77], Some("%9")).is_err());
        let pane = Pane {
            lineage: vec![20],
            variable: None,
        };
        let system = FakeSystem::linux();
        assert!(read(&system, "", SERVER, &pane).is_err());
        assert!(read(&system, OUTPUT, SERVER + 1, &pane).is_err());
    }

    #[test]
    fn the_name_of_the_terminal_and_the_version_are_read() {
        let session = ask_for(&[20], None).expect("an answer");
        assert_eq!(session.version.as_deref(), Some("3.7c"));
        let Attached::Process(client) = &session.clients[0] else {
            panic!("tmux has no apps");
        };
        assert_eq!(
            client.identity.as_ref().map(|identity| identity.name),
            Some(Name::Terminal(TerminalKind::Ghostty))
        );
    }

    #[test]
    fn the_clipboard_needs_the_option_and_links_need_the_terminal() {
        let of = |option, features: &[&str]| {
            let passes = passes(option, features);
            (
                passes.clipboard.value().copied(),
                passes.hyperlinks.value().copied(),
            )
        };
        let (yes, no) = (Some(Support::Yes), Some(Support::No));
        let both = "RGB,clipboard,hyperlinks";
        assert_eq!(of("on", &[both, both]), (yes, yes));
        assert_eq!(of("on", &[both, "title"]), (None, no));
        assert_eq!(of("external", &[both]), (no, yes));
        assert_eq!(of("off", &[]), (no, None));
        assert_eq!(of("on", &[]), (None, None));
    }

    #[test]
    fn a_socket_path_may_contain_commas() {
        assert_eq!(
            address("/tmp/a,b/default,77,3"),
            Some(("/tmp/a,b/default".into(), 77))
        );
        assert_eq!(address(""), None);
        assert_eq!(address("relative,1,2"), None);
    }

    #[test]
    fn the_socket_is_read_from_the_command_line() {
        let socket = |arguments: &[&str]| {
            socket_of(
                &FakeSystem::linux().process_arguments(SERVER, arguments),
                SERVER,
            )
        };
        let default = Some("/tmp/tmux-1000/default".to_owned());
        let work = Some("/tmp/tmux-1000/work".to_owned());
        assert_eq!(socket(&["tmux"]), default);
        assert_eq!(socket(&["tmux", "new", "-L", "work"]), default);
        assert_eq!(socket(&["tmux", "-2u", "-f", "-Lx", "attach"]), default);
        assert_eq!(socket(&["tmux", "-L", "work", "new"]), work);
        assert_eq!(socket(&["tmux", "-2Lwork"]), work);
        assert_eq!(socket(&["tmux", "-S", "/run/t"]), Some("/run/t".into()));
        assert_eq!(socket(&["tmux", "-S", "relative"]), None);
        assert_eq!(socket(&["tmux", "-L"]), None);
        assert_eq!(socket_of(&FakeSystem::linux(), SERVER), None);
    }
}
