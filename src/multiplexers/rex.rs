//! Rex: lists the apps that show the session of a block.
//!
//! Every call has `--autostart=false`, since `rex` would start a missing server.
//! The answers contain account names and addresses; only what is needed is kept.

use std::net::{IpAddr, SocketAddr};

use serde_json::Value;

use super::{Asker, Attached, Open, Passes, Session, programs};
use crate::{
    environment::plain_text, private::Private, report::MultiplexerKind::Rex, system::System,
    viewpoint::Viewpoint,
};

/// A client that is itself the terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct App {
    /// Whether it says that it is Rex's own app.
    pub(crate) is_rex_app: bool,
    pub(crate) version: Option<String>,
    pub(crate) route: Route,
    /// Its process on the server's machine.
    pub(crate) process: Option<u32>,
    pub(crate) address: Option<Private<IpAddr>>,
    pub(crate) device: Option<Private<String>>,
    /// Whether the block belongs to the same machine and account as the server.
    /// This is about files; it doesn't say where a screen is.
    pub(crate) server_shares_files: Result<bool, Open>,
}

/// How the client reached the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    /// A socket on the server's machine.
    Socket,
    /// A socket, but a login server connected for somebody else.
    LoginServer,
    Tailscale,
    Tcp,
    Pairing,
    Unknown,
}

/// Asks the server that `viewpoint` is in.
pub(crate) fn ask<S: System>(
    asker: &Asker<'_, S>,
    viewpoint: &Viewpoint<'_, S>,
    ancestor: Option<u32>,
) -> Result<Session, Open> {
    let executable = ancestor
        .and_then(|pid| viewpoint.system().process(pid))
        .and_then(|process| process.executable);
    let programs = programs(executable, "rex");
    let server = viewpoint.session_variable("REX_SERVER");
    let block = viewpoint.session_variable("REX_BLOCK");
    let recovered = server.is_none() || block.is_none();
    let (server, block) = match (server, block) {
        (Some(server), Some(block)) => (server, block),
        (server, hint) => {
            let target = recover(asker, viewpoint, &programs, ancestor, server)?;
            if hint.is_some_and(|hint| hint != target.1) {
                return Err(NO_BLOCK.into());
            }
            target
        }
    };
    // A value that starts like an option must not become one.
    if server.starts_with('-') || block.starts_with('-') {
        return Err(NO_BLOCK.into());
    }
    let common = ["--autostart=false", "--server", &server];
    // `--json` belongs to the subcommand, so it can't come before it.
    let question = |command: &[&'static str]| [&common[..], command, &["--json"]].concat();
    // Every `rex` takes a while to start, so all questions go out together. That is
    // why the clients of all sessions are listed and chosen here.
    let mut inspect = question(&["block", "inspect"]);
    inspect.push(&block);
    let questions = [
        &inspect[..],
        &question(&["client", "ls"]),
        &question(&["whoami"]),
    ];
    let [details, clients, server] = asker
        .run(Rex, &programs, &questions)
        .try_into()
        .map_err(|_| "Rex wasn't asked")?;
    let details = parse(details?)?;
    // With explicit session variables, a late server reply doesn't hide the clients.
    let server = server.and_then(parse);
    if recovered {
        let identity = server.as_ref().map_err(Clone::clone)?;
        let host = text(identity, "/host_id").ok_or(NO_BLOCK)?;
        if !local_server(identity, ancestor.ok_or(NO_BLOCK)?)
            || text(&details, "/block/host_id") != Some(host)
            || text(&details, "/block/block_id") != Some(&block)
        {
            return Err(NO_BLOCK.into());
        }
    }
    read(&details, &parse(clients?)?, server.as_ref())
}

const NO_BLOCK: &str = "Detty couldn't identify the Rex block";

fn parse(output: String) -> Result<Value, Open> {
    serde_json::from_str(&output).map_err(|_| "Rex's answer can't be read".into())
}

/// PIDs are only meaningful on the same host. Reject forwarded connections.
fn local_server(identity: &Value, pid: u32) -> bool {
    let path = &identity["principal"]["path"];
    identity["pid"].as_u64() == Some(pid.into())
        && text(identity, "/principal/transport") == Some("unix")
        && (path.is_null() || path.as_array().is_some_and(Vec::is_empty))
}

/// macOS hides the environment of stock ssh and zsh. Rex knows the process
/// it started for each terminal (often login). Only one local block may own
/// the child of the Rex ancestor. The focused block is irrelevant.
fn recover<S: System>(
    asker: &Asker<'_, S>,
    viewpoint: &Viewpoint<'_, S>,
    programs: &[String],
    ancestor: Option<u32>,
    endpoint: Option<String>,
) -> Result<(String, String), Open> {
    let pid = ancestor.ok_or(NO_BLOCK)?;
    let child = *viewpoint.lineage().last().ok_or(NO_BLOCK)?;
    if viewpoint.system().process(child).ok_or(NO_BLOCK)?.parent != pid {
        return Err(NO_BLOCK.into());
    }
    let mut who = vec!["--autostart=false"];
    // Without a hint Rex uses its local default. Don't follow an inherited
    // remote address when trying to identify a process on this machine.
    let endpoint = endpoint.or_else(|| asker.system().variable("REX_SERVER"));
    if let Some(address) = &endpoint {
        if !address.starts_with("unix:///") {
            return Err(NO_BLOCK.into());
        }
        who.extend(["--server", address]);
    }
    who.extend(["whoami", "--json"]);
    let query = |args: &[&str]| parse(asker.run(Rex, programs, &[args]).pop().ok_or(NO_BLOCK)??);
    let identity = query(&who)?;
    let address = text(&identity, "/endpoint").ok_or(NO_BLOCK)?;
    let host = text(&identity, "/host_id").ok_or(NO_BLOCK)?;
    if !address.starts_with("unix:///") || !local_server(&identity, pid) {
        return Err(NO_BLOCK.into());
    }
    let prefix = ["--autostart=false", "--server", address];
    let sessions = query(&[&prefix[..], &["session", "ls", "--json"]].concat())?;
    let sessions = sessions["sessions"].as_array().ok_or(NO_BLOCK)?;
    // Bound the number of subprocesses as well as sharing the asker's deadline.
    if sessions.len() > 32 {
        return Err(NO_BLOCK.into());
    }
    let mut ids = Vec::new();
    for session in sessions {
        let id = text(session, "/session_id")
            .filter(|s| s.starts_with("session:"))
            .ok_or(NO_BLOCK)?;
        let list = [&prefix[..], &["block", "ls", "-s", id, "--json"]].concat();
        // Rex 1.0.2 and older refuse `--local`, and list what is on other machines, too.
        let blocks = match query(&[&list[..], &["--local"]].concat()) {
            Err(Open::Unknown(_)) => query(&list)?,
            answer => answer?,
        };
        for block in blocks["blocks"].as_array().ok_or(NO_BLOCK)? {
            if text(block, "/creator_name").ok_or(NO_BLOCK)? != "com.superlogical.terminal" {
                continue;
            }
            if text(block, "/host_id").ok_or(NO_BLOCK)? != host {
                continue;
            }
            if ids.len() >= 128 {
                return Err(NO_BLOCK.into());
            }
            let id = text(block, "/block_id")
                .filter(|s| s.starts_with("block:"))
                .ok_or(NO_BLOCK)?;
            ids.push(id.to_owned());
        }
    }
    let block = match_child(asker, programs, &prefix, &ids, child)?;
    Ok((address.to_owned(), block))
}

/// Check every candidate, even after a match. Missing replies can't prove uniqueness.
fn match_child<S: System>(
    asker: &Asker<'_, S>,
    programs: &[String],
    prefix: &[&str],
    ids: &[String],
    child: u32,
) -> Result<String, Open> {
    let mut found = None;
    for group in ids.chunks(4) {
        let calls: Vec<_> = group
            .iter()
            .map(|id| [prefix, &["block", "call", "-b", id.as_str(), "process"]].concat())
            .collect();
        let args: Vec<_> = calls.iter().map(Vec::as_slice).collect();
        for (id, reply) in group.iter().zip(asker.run(Rex, programs, &args)) {
            let process = parse(reply?)?;
            let root = process.get("child").ok_or(NO_BLOCK)?;
            if root.is_null() || root["pid"].as_u64().ok_or(NO_BLOCK)? != u64::from(child) {
                continue;
            }
            if found.is_some() {
                return Err(NO_BLOCK.into());
            }
            found = Some(id);
        }
    }
    Ok(found.ok_or(NO_BLOCK)?.clone())
}

fn read(block: &Value, clients: &Value, server: Result<&Value, &Open>) -> Result<Session, Open> {
    let session = text(block, "/session_id").ok_or("Rex doesn't tell the session of this block")?;
    let server_shares_files = server.map_err(Clone::clone).and_then(|server| {
        text(block, "/block/host_id")
            .zip(text(server, "/host_id"))
            .map(|(block, server)| block == server)
            .ok_or_else(|| "Rex doesn't tell the machine of this block".into())
    });
    // An answer without a list isn't the same as a list without clients.
    let clients = match clients.get("clients") {
        Some(Value::Array(clients)) => clients.as_slice(),
        Some(Value::Null) => &[],
        _ => return Err("Rex's list of clients can't be read".into()),
    };
    let apps = one_per_app(clients)
        .into_iter()
        .filter(|client| is_screen(client) && shows(client, session))
        .map(|client| Attached::App(app(client, server_shares_files.clone())))
        .collect();
    Ok(Session {
        passthrough: None,
        passes: Passes::unknown("Rex doesn't tell"),
        version: server
            .ok()
            .and_then(|server| text(server, "/rex_version"))
            .and_then(plain_text),
        clients: apps,
    })
}

/// One app can be connected twice, and only one of the two describes itself.
fn one_per_app(clients: &[Value]) -> Vec<&Value> {
    let process = |client: &Value| client.pointer("/principal/pid").and_then(Value::as_u64);
    let mut apps: Vec<&Value> = Vec::new();
    for client in clients {
        let same = apps
            .iter_mut()
            .find(|app| process(client).is_some() && process(app) == process(client));
        match same {
            Some(app) if app.get("info").is_none() => *app = client,
            Some(_) => {}
            None => apps.push(client),
        }
    }
    apps
}

/// Whether the client is attached to the session. If it doesn't say, it counts:
/// somebody may be looking.
fn shows(client: &Value, session: &str) -> bool {
    client
        .get("session_ids")
        .and_then(Value::as_array)
        .is_none_or(|sessions| sessions.iter().any(|one| one == session))
}

/// Whether a person looks at this client.
fn is_screen(client: &Value) -> bool {
    let is_program = matches!(text(client, "/info/kind"), Some("cli" | "agent"));
    // A tagged device is a machine, not a person.
    let is_machine = client
        .pointer("/principal/tags")
        .and_then(Value::as_array)
        .is_some_and(|tags| !tags.is_empty());
    let is_lost = text(client, "/connection_state") == Some("lost");
    !(is_program || is_machine || is_lost)
}

fn app(client: &Value, server_shares_files: Result<bool, Open>) -> App {
    let through_login_server = client
        .pointer("/principal/path")
        .and_then(Value::as_array)
        .is_some_and(|path| path.iter().any(|step| step == "login-server"));
    let route = match text(client, "/principal/transport") {
        Some("unix") if through_login_server => Route::LoginServer,
        Some("unix") => Route::Socket,
        Some("tailscale") => Route::Tailscale,
        Some("tcp") => Route::Tcp,
        Some("pairing") => Route::Pairing,
        _ => Route::Unknown,
    };
    App {
        is_rex_app: text(client, "/info/kind") == Some("app")
            && text(client, "/info/name").is_some_and(|name| name.starts_with("Rex")),
        version: text(client, "/info/version").and_then(plain_text),
        route,
        process: client
            .pointer("/principal/pid")
            .and_then(Value::as_u64)
            .and_then(|process| u32::try_from(process).ok()),
        address: text(client, "/principal/remote_addr")
            .and_then(address)
            .map(Private::new),
        device: text(client, "/principal/node")
            .and_then(plain_text)
            .map(Private::new),
        server_shares_files,
    }
}

fn text<'a>(value: &'a Value, path: &str) -> Option<&'a str> {
    value
        .pointer(path)?
        .as_str()
        .filter(|text| !text.is_empty())
}

/// With or without a port.
fn address(text: &str) -> Option<IpAddr> {
    let with_port = text.parse::<SocketAddr>().map(|address| address.ip());
    let address = with_port.or_else(|_| text.parse()).ok()?;
    Some(address.to_canonical())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn apps(clients: &Value) -> Vec<App> {
        let block = json!({"session_id": "s", "block": {"host_id": "h1"}});
        let server = json!({"host_id": "h1", "rex_version": "1.0.2"});
        read(&block, &json!({ "clients": clients }), Ok(&server))
            .expect("a list of clients")
            .clients
            .into_iter()
            .map(|client| match client {
                Attached::App(app) => app,
                Attached::Process(_) => panic!("Rex has no client processes"),
            })
            .collect()
    }

    fn peer(process: u32) -> Value {
        json!({"kind": "peer", "transport": "unix", "display": "uid 501", "pid": process})
    }

    #[test]
    fn an_app_with_two_connections_counts_once_and_keeps_its_description() {
        let described = json!({
            "principal": peer(70),
            "info": {"kind": "app", "name": "Rex.app", "version": "1.0.2"}
        });
        let bare = json!({ "principal": peer(70) });
        for clients in [json!([described, bare]), json!([bare, described])] {
            let apps = apps(&clients);
            assert_eq!(apps.len(), 1);
            assert!(apps[0].is_rex_app);
            assert_eq!(apps[0].version.as_deref(), Some("1.0.2"));
        }
    }

    #[test]
    fn only_clients_of_this_session_count() {
        let of = |sessions: Value| json!({"principal": {}, "session_ids": sessions});
        assert_eq!(
            apps(&json!([
                of(json!(["s", "t"])),
                of(json!(["t"])),
                of(json!([]))
            ]))
            .len(),
            1
        );
        assert_eq!(apps(&json!([of(json!(null))])).len(), 1);
    }

    #[test]
    fn clients_without_a_process_are_not_taken_for_one_app() {
        let phone = |address: &str| {
            json!({
                "principal": {"kind": "tailscale", "transport": "tailscale", "display": "x",
                              "remote_addr": address},
                "info": {"kind": "app", "name": "Rex", "platform": "ios"}
            })
        };
        let apps = apps(&json!([phone("192.0.2.1:4000"), phone("192.0.2.2:4000")]));
        assert_eq!(apps.len(), 2);
        assert_eq!(
            apps[1].address.as_ref().map(ToString::to_string).as_deref(),
            Some("<hidden>")
        );
    }

    #[test]
    fn programs_machines_and_lost_clients_are_not_screens() {
        let apps = apps(&json!([
            {"principal": peer(1), "info": {"kind": "cli"}},
            {"principal": peer(2), "info": {"kind": "agent"}},
            {"principal": {"kind": "tailscale", "transport": "tailscale", "display": "x",
                           "tags": ["tag:ci"]}, "info": {"kind": "app"}},
            {"principal": peer(3), "info": {"kind": "app"}, "connection_state": "lost"},
        ]));
        assert_eq!(apps, []);
    }

    #[test]
    fn a_broken_list_is_an_error_and_not_an_empty_one() {
        for empty in [json!(null), json!([])] {
            assert_eq!(apps(&empty), []);
        }
        for broken in [json!({}), json!({"clients": {"a": 1}}), json!([])] {
            assert!(read(&json!({}), &broken, Ok(&json!({}))).is_err());
        }
        // Someone is there, even if we can't tell who.
        assert_eq!(apps(&json!([{}])).len(), 1);
    }
}
