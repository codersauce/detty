//! Describes the layers of a screen: connection, multiplexer and terminal.

use std::net::IpAddr;

use crate::{
    ancestry::Ancestry,
    environment::{self, SshLogin, TERM_PROGRAM_VERSION, VTE_VERSION},
    fact::{
        Certainty::{Certain, Hint, Likely},
        Claims, Fact, Source,
    },
    identity::{Identity, Name},
    locality,
    multiplexers::{
        Open, Session,
        rex::{App, Route},
    },
    private::Private,
    programs::{Recognised, Role},
    quirks,
    report::{
        Connection, Host, Layer, Multiplexer, MultiplexerKind, Screen, Terminal, TerminalKind,
        Transport,
    },
    system::System,
    viewpoint::Viewpoint,
};

const NO_VERSION: &str = "nothing tells its version";

/// The one screen of a process that isn't in a multiplexer. `other_end` says what is
/// known about the other end of a login from the same address.
pub(crate) fn one_screen<S: System>(
    viewpoint: &Viewpoint<'_, S>,
    host: &Host,
    ancestry: &Ancestry,
    login: Option<SshLogin>,
    other_end: Option<&str>,
) -> Screen {
    let nearest = ancestry.found.first().copied();

    let mut path = Vec::new();
    // A terminal among the parents is the nearest thing, whatever is behind it.
    let own_terminal = matches!(nearest, Some(found) if matches!(found.role, Role::Terminal(_)));
    if !own_terminal {
        let login = login.filter(|_| !locality::is_left_over(viewpoint, ancestry));
        let connection = connection(viewpoint, nearest, login);
        let beyond = multiplexer_beyond(viewpoint, connection.is_some());
        path.extend(connection.map(Layer::Connection));
        path.extend(beyond.map(Layer::Multiplexer));
    }
    path.push(Layer::Terminal(terminal(viewpoint, nearest)));

    let locality = locality::of_process(viewpoint, host, ancestry, login, other_end);
    Screen {
        path,
        shares_files: locality::shares_files(host, &locality),
        locality,
    }
}

/// The screen of an app that Rex lists.
pub(crate) fn app_screen(system: &impl System, host: &Host, app: App) -> Screen {
    let locality = locality::of_app(system, &app);
    let shares_files = locality::app_shares_files(host, &app, &locality);

    let transport = match app.route {
        Route::Tailscale => Some(Transport::Tailscale),
        Route::Tcp => Some(Transport::Tcp),
        Route::Pairing => Some(Transport::Pairing),
        Route::Socket | Route::LoginServer | Route::Unknown => None,
    };
    let mut path = Vec::new();
    if let Some(transport) = transport {
        let told = "Rex tells it";
        path.push(Layer::Connection(Connection {
            transport: Fact::known(
                transport,
                Certain,
                Source::Multiplexer,
                "Rex tells how the app reached it",
            ),
            peer: known_or(app.address, told, "Rex doesn't tell the address"),
            peer_name: known_or(app.device, told, "Rex doesn't tell the name"),
        }));
    }

    let mut kind = Claims::new();
    if app.is_rex_app {
        kind.claim(
            TerminalKind::Rex,
            Likely,
            Source::Multiplexer,
            "the app says so to the Rex server",
        );
    }
    path.push(Layer::Terminal(Terminal {
        kind: kind.decide("the app doesn't say which one it is"),
        version: known_or(app.version, "the app says so to the Rex server", NO_VERSION),
    }));
    Screen {
        path,
        locality,
        shares_files,
    }
}

fn known_or<T: PartialEq>(value: Option<T>, observation: &str, otherwise: &str) -> Fact<T> {
    match value {
        Some(value) => Fact::known(value, Likely, Source::Multiplexer, observation),
        None => Claims::new().decide(otherwise),
    }
}

/// A multiplexer around `viewpoint`, with what it told when it was asked.
pub(crate) fn multiplexer<S: System>(
    viewpoint: &Viewpoint<'_, S>,
    kind: Fact<MultiplexerKind>,
    session: &Result<Session, Open>,
) -> Multiplexer {
    let version = match session.as_ref().ok().and_then(|told| told.version.clone()) {
        Some(version) => Fact::known(version, Certain, Source::Multiplexer, "it was asked"),
        None => version_from_environment(
            TERM_PROGRAM_VERSION,
            kind.value()
                .and_then(|kind| environment::multiplexer_version(viewpoint, *kind)),
        ),
    };
    let passthrough = match session {
        Ok(session) => session
            .passthrough
            .clone()
            .unwrap_or_else(|| Claims::new().decide("it doesn't tell")),
        Err(Open::Unknown(why)) => Claims::new().decide(why),
        Err(Open::NotInTime(why)) => Claims::new().not_in_time(why.clone()),
        Err(Open::NotAsked(why)) => Fact::not_asked(why.clone()),
    };
    Multiplexer {
        kind,
        version,
        passthrough,
    }
}

pub(crate) fn connection<S: System>(
    viewpoint: &Viewpoint<'_, S>,
    nearest: Option<Recognised>,
    login: Option<SshLogin>,
) -> Option<Connection> {
    let mut transport = Claims::new();
    if let Some(found) = nearest
        && let Role::Connection(kind) = found.role
    {
        transport.claim(
            kind,
            found.certainty,
            Source::ProcessTree,
            format!("{} is a parent of {}", found.name, viewpoint.subject()),
        );
    } else if let Some(login) = login {
        transport.claim(
            Transport::Ssh,
            Likely,
            Source::Environment,
            format!("{} is set", login.variable),
        );
    } else if environment::is_codespace(viewpoint) {
        transport.claim(
            Transport::Codespaces,
            Likely,
            Source::Environment,
            "CODESPACES is true",
        );
    }
    (!transport.is_undecided()).then(|| Connection {
        transport: transport.decide("nothing names the connection"),
        peer: peer(login),
        peer_name: Claims::new().decide("this end only sees an address"),
    })
}

fn peer(login: Option<SshLogin>) -> Fact<Private<IpAddr>> {
    match login {
        Some(SshLogin {
            variable,
            peer: Some(address),
            ..
        }) => Fact::known(
            Private::new(address),
            Likely,
            Source::Environment,
            format!("{variable} has the address"),
        ),
        _ => Claims::new().decide("no variable has the address of the other end"),
    }
}

/// A multiplexer that nothing but its own answer to the terminal's questions tells of.
pub(crate) fn unnamed_multiplexer() -> Multiplexer {
    Multiplexer {
        kind: Claims::new().decide("nothing names the multiplexer"),
        version: Claims::new().decide(NO_VERSION),
        passthrough: Fact::not_asked("it can't be asked from here"),
    }
}

/// A multiplexer that isn't among the parents, but can be noticed.
fn multiplexer_beyond<S: System>(
    viewpoint: &Viewpoint<'_, S>,
    behind_connection: bool,
) -> Option<Multiplexer> {
    let mut claims = Claims::new();
    let mut version = None;
    if let Some(identity) = viewpoint.identity()
        && let Name::Multiplexer(kind) = identity.name
    {
        let (certainty, seen) = identity.seen();
        let observation = seen.map_or_else(
            || format!("it said so when it was asked by {}", viewpoint.subject()),
            Into::into,
        );
        claims.claim(kind, certainty, Source::Multiplexer, observation);
        version.clone_from(&identity.version);
    }
    // TERM crosses ssh, so it can tell about a multiplexer over there.
    if behind_connection {
        for marker in environment::multiplexers_from_term(viewpoint) {
            claims.claim(
                marker.kind,
                marker.certainty,
                Source::Environment,
                marker.observation,
            );
        }
    }
    (!claims.is_undecided()).then(|| Multiplexer {
        kind: claims.decide("nothing names the multiplexer"),
        version: version.map_or_else(
            || Claims::new().decide(NO_VERSION),
            |version| Fact::known(version, Certain, Source::Multiplexer, "it said so"),
        ),
        passthrough: Fact::not_asked("it can't be asked from here"),
    })
}

fn terminal<S: System>(viewpoint: &Viewpoint<'_, S>, nearest: Option<Recognised>) -> Terminal {
    let mut claims = Claims::<TerminalKind>::new();
    if let Some(found) = nearest
        && let Role::Terminal(kind) = found.role
    {
        claims.claim(
            kind,
            found.certainty,
            Source::ProcessTree,
            format!("{} is a parent of {}", found.name, viewpoint.subject()),
        );
    }
    let mut told = None;
    if let Some(Identity {
        name: Name::Terminal(kind),
        version,
    }) = viewpoint.identity()
    {
        claims.claim(
            *kind,
            Certain,
            Source::Multiplexer,
            format!("it said so when it was asked by {}", viewpoint.subject()),
        );
        told = Some((*kind, version.clone()));
    }
    environment::claim_terminal(viewpoint, &mut claims);
    claims.prefer_exact(&TerminalKind::Vte, |kind| quirks::is_built_with_vte(*kind));

    let kind = claims.decide("nothing names the terminal");
    let version = match (kind.value(), told) {
        (Some(kind), Some((told_kind, Some(version)))) if *kind == told_kind => {
            Fact::known(version, Certain, Source::Multiplexer, "it said so")
        }
        (Some(TerminalKind::Vte), _) => {
            version_from_environment(VTE_VERSION, environment::vte_version(viewpoint))
        }
        (Some(kind), _) => version_from_environment(
            TERM_PROGRAM_VERSION,
            environment::terminal_version(viewpoint, *kind),
        ),
        (None, _) => Claims::new().decide(NO_VERSION),
    };
    Terminal { kind, version }
}

fn version_from_environment(variable: &str, version: Option<String>) -> Fact<String> {
    match version {
        Some(version) => Fact::known(
            version,
            Hint,
            Source::Environment,
            format!("{variable} has the version"),
        ),
        None => Claims::new().decide(NO_VERSION),
    }
}
