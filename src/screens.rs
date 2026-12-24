//! From this program outwards: multiplexers, connections and terminals.

use std::net::IpAddr;

use crate::{
    ancestry::{self, Ancestry, End},
    environment::{self, Marker, SshLogin},
    fact::{
        Certainty::{Certain, Hint, Likely},
        Claims, Fact, Source, Stance,
    },
    private::Private,
    programs::{Recognised, Role},
    report::{
        Connection, Container, Host, Layer, Locality, Machine, Multiplexer, MultiplexerKind,
        Overall, Screen, Terminal, TerminalKind, Transport,
    },
    system::{Platform, System},
};

/// What is around this program.
pub(crate) struct Surroundings {
    pub(crate) inside: Vec<Multiplexer>,
    pub(crate) screens: Fact<Vec<Screen>>,
}

pub(crate) fn detect(system: &impl System, host: &Host) -> Surroundings {
    let ancestry = ancestry::walk(system, system.process_id());
    let markers = environment::multiplexers(system);

    let nearest = ancestry.found.first().copied();
    if let Some(Recognised {
        role: Role::Multiplexer(kind),
        ..
    }) = nearest
    {
        return behind_multiplexer(system, nearest.map(|found| (kind, found)), &markers);
    }
    if nearest.is_none() && !markers.is_empty() {
        return behind_multiplexer(system, None, &markers);
    }

    // A multiplexer outside of the container would be invisible from here.
    let sees_everything = ancestry.end == End::FirstProcess
        && matches!(host.container.value(), None | Some(Container::None));
    let screen = one_screen(system, host, &ancestry);
    let mut claims = Claims::new();
    match nearest {
        Some(found) => claims.claim(
            vec![screen],
            found.certainty,
            Source::ProcessTree,
            format!(
                "the parents of this program lead to {} without a multiplexer",
                found.name
            ),
        ),
        None if sees_everything => claims.claim(
            vec![screen],
            Likely,
            Source::ProcessTree,
            "no multiplexer among the parents of this program",
        ),
        None => claims.claim(
            vec![screen],
            Hint,
            Source::Environment,
            "no variable names a multiplexer",
        ),
    }
    for marker in &markers {
        claims.dispute(
            Source::Environment,
            format!(
                "{}, but {} is not a parent of this program, so the variable was probably inherited",
                marker.observation, marker.kind
            ),
        );
    }
    Surroundings {
        inside: Vec::new(),
        screens: claims.decide("nothing shows this program"),
    }
}

/// The multiplexer knows who is looking; our own parents and variables don't.
fn behind_multiplexer(
    system: &impl System,
    ancestor: Option<(MultiplexerKind, Recognised)>,
    markers: &[Marker],
) -> Surroundings {
    let mut kinds = Claims::new();
    if let Some((kind, found)) = ancestor {
        kinds.claim(
            kind,
            found.certainty,
            Source::ProcessTree,
            format!("{} is a parent of this program", found.name),
        );
    }
    let mut screens = Claims::new();
    for marker in markers {
        let is_outer = ancestor.is_some_and(|(kind, _)| kind != marker.kind);
        if is_outer {
            screens.note(
                Source::Environment,
                format!(
                    "{}: the multiplexer was probably started inside {}",
                    marker.observation, marker.kind
                ),
            );
        } else {
            kinds.claim(
                marker.kind,
                marker.certainty,
                Source::Environment,
                marker.observation.clone(),
            );
        }
    }
    if let Some(login) = environment::ssh_login(system) {
        screens.note(
            Source::Environment,
            format!(
                "{} is set, but it describes the login that started this session, \
                 not who is looking now",
                login.variable
            ),
        );
    }

    let kind = kinds.decide("the variables of several multiplexers are set");
    let screens = match kind.value() {
        Some(kind @ (MultiplexerKind::Tmux | MultiplexerKind::Rex)) => {
            screens.not_asked(format!("asking {kind} who is attached isn't built yet"))
        }
        Some(kind) => screens.decide(&format!("{kind} doesn't tell who is attached")),
        None => screens.decide("it isn't clear which multiplexer to ask"),
    };
    let version = version(kind.value(), |kind| {
        environment::multiplexer_version(system, *kind)
    });
    Surroundings {
        inside: vec![Multiplexer { kind, version }],
        screens,
    }
}

/// Without a multiplexer there is exactly one screen.
fn one_screen(system: &impl System, host: &Host, ancestry: &Ancestry) -> Screen {
    let login = environment::ssh_login(system);
    let locality = locality(system, host, ancestry, login);
    let nearest = ancestry.found.first().copied();

    let mut path = Vec::new();
    // A terminal among the parents is the nearest thing, whatever is behind it.
    let own_terminal = matches!(
        nearest,
        Some(Recognised {
            role: Role::Terminal(_),
            ..
        })
    );
    if !own_terminal && let Some(connection) = connection(system, nearest, login) {
        path.push(Layer::Connection(connection));
        // TERM crosses ssh, so it can tell about a multiplexer over there.
        if let Some(multiplexer) = multiplexer_beyond(system) {
            path.push(Layer::Multiplexer(multiplexer));
        }
    }
    path.push(Layer::Terminal(terminal(system, nearest)));

    Screen {
        path,
        shares_files: shares_files(host, &locality),
        locality,
    }
}

fn locality(
    system: &impl System,
    host: &Host,
    ancestry: &Ancestry,
    login: Option<SshLogin>,
) -> Fact<Locality> {
    let mut claims = Claims::new();
    let nearest = ancestry.found.first();
    match nearest.map(|found| (found, found.role)) {
        Some((found, Role::Terminal(kind))) => {
            let seen = format!("{kind} is a parent of this program, on this machine");
            let remote_above = ancestry
                .found
                .iter()
                .find(|above| matches!(above.role, Role::Connection(_)));
            let forwarded =
                system.platform() == Platform::Linux && environment::has_forwarded_display(system);
            if let Some(above) = remote_above {
                claims.note(Source::ProcessTree, seen);
                claims.note(
                    Source::ProcessTree,
                    format!(
                        "{} started it, so its window may be drawn elsewhere",
                        above.name
                    ),
                );
            } else if forwarded {
                claims.note(Source::ProcessTree, seen);
                claims.note(
                    Source::Environment,
                    "DISPLAY is forwarded, so its window may be drawn elsewhere",
                );
            } else {
                claims.claim(Locality::Local, found.certainty, Source::ProcessTree, seen);
            }
        }
        Some((found, Role::Connection(Transport::Browser))) => claims.note(
            Source::ProcessTree,
            format!(
                "{} shows this program in a browser, which can be anywhere",
                found.name
            ),
        ),
        Some((found, Role::Connection(_))) => {
            let seen = format!("{} is a parent of this program", found.name);
            match login {
                Some(login) if login.same_address => {
                    claims.note(Source::ProcessTree, seen);
                    claims.note(
                        Source::Environment,
                        "both ends have the same address: this machine, or a tunnel that ends here",
                    );
                }
                Some(login) if login.peer.is_some() => {
                    claims.claim(Locality::Remote, Certain, Source::ProcessTree, seen);
                    claims.claim(
                        Locality::Remote,
                        Likely,
                        Source::Environment,
                        format!("{} has the address of another machine", login.variable),
                    );
                }
                // Without the address, it could be a login to the same machine.
                _ => claims.claim(Locality::Remote, Likely, Source::ProcessTree, seen),
            }
        }
        _ => {
            claims.note(Source::ProcessTree, ancestry.end.describe());
            claim_locality_from_environment(system, host, login, &mut claims);
        }
    }
    claims.decide(match ancestry.end {
        End::HiddenParent => "the parents of this program can't all be seen from here",
        _ => "nothing says where the terminal is",
    })
}

/// Only for when the process tree has no answer.
fn claim_locality_from_environment(
    system: &impl System,
    host: &Host,
    login: Option<SshLogin>,
    claims: &mut Claims<Locality>,
) {
    match login {
        Some(login) if login.same_address => claims.note(
            Source::Environment,
            format!("{} has the same address at both ends", login.variable),
        ),
        Some(login) => claims.claim(
            Locality::Remote,
            Likely,
            Source::Environment,
            format!("{} is set", login.variable),
        ),
        None => {}
    }
    if is_codespace(system) {
        claims.claim(
            Locality::Remote,
            Likely,
            Source::Environment,
            "CODESPACES is true",
        );
    }
    let is_wsl = host.machine.value() == Some(&Machine::Wsl);
    if is_wsl && login.is_none() && system.variable("WT_SESSION").is_some() {
        claims.claim(
            Locality::Local,
            Hint,
            Source::Environment,
            "Windows Terminal started this program in WSL, on the same computer",
        );
    }
}

fn is_codespace(system: &impl System) -> bool {
    system.variable("CODESPACES").as_deref() == Some("true")
}

fn connection(
    system: &impl System,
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
            format!("{} is a parent of this program", found.name),
        );
    }
    if transport.is_undecided() {
        if let Some(login) = login {
            transport.claim(
                Transport::Ssh,
                Likely,
                Source::Environment,
                format!("{} is set", login.variable),
            );
        } else if is_codespace(system) {
            transport.claim(
                Transport::Codespaces,
                Likely,
                Source::Environment,
                "CODESPACES is true",
            );
        }
    }
    (!transport.is_undecided()).then(|| Connection {
        transport: transport.decide("nothing names the connection"),
        peer: peer(login),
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

fn multiplexer_beyond(system: &impl System) -> Option<Multiplexer> {
    let mut claims = Claims::new();
    for marker in environment::multiplexers_from_term(system) {
        claims.claim(
            marker.kind,
            marker.certainty,
            Source::Environment,
            marker.observation,
        );
    }
    (!claims.is_undecided()).then(|| Multiplexer {
        kind: claims.decide("nothing names the multiplexer"),
        version: Claims::new().decide("nothing tells its version"),
    })
}

fn terminal(system: &impl System, nearest: Option<Recognised>) -> Terminal {
    let mut claims = Claims::<TerminalKind>::new();
    if let Some(found) = nearest
        && let Role::Terminal(kind) = found.role
    {
        claims.claim(
            kind,
            found.certainty,
            Source::ProcessTree,
            format!("{} is a parent of this program", found.name),
        );
    }
    environment::claim_terminal(system, &mut claims);
    let kind = claims.decide("nothing names the terminal");
    let version = version(kind.value(), |kind| {
        environment::terminal_version(system, *kind)
    });
    Terminal { kind, version }
}

fn version<K>(kind: Option<&K>, read: impl FnOnce(&K) -> Option<String>) -> Fact<String> {
    match kind.and_then(read) {
        Some(version) => Fact::known(
            version,
            Hint,
            Source::Environment,
            "TERM_PROGRAM_VERSION has the version",
        ),
        None => Claims::new().decide("nothing tells its version"),
    }
}

fn shares_files(host: &Host, locality: &Fact<Locality>) -> Fact<bool> {
    // Whatever told us where the terminal is also answers this.
    let source = locality
        .evidence()
        .iter()
        .find(|evidence| evidence.stance == Stance::For)
        .map_or(Source::System, |evidence| evidence.source);
    let mut claims = Claims::new();
    match host.container.value() {
        None | Some(Container::None) => {}
        Some(_) => claims.claim(
            false,
            Likely,
            Source::System,
            "a container has its own files",
        ),
    }
    if host.machine.value() == Some(&Machine::Wsl) {
        claims.claim(
            false,
            Likely,
            Source::System,
            "WSL and Windows use different paths",
        );
    }
    if !claims.is_undecided() {
        return claims.decide("nothing says whether files are shared");
    }
    locality.and_then(|locality, certainty| {
        let (shared, observation) = match locality {
            Locality::Local => (true, "the terminal runs on this machine"),
            Locality::Remote => (false, "the terminal is on another machine"),
        };
        // Network mounts and private folders exist, so this is never certain.
        Fact::known(shared, certainty.min(Likely), source, observation)
    })
}

/// One answer for all screens.
pub(crate) fn overall(screens: &Fact<Vec<Screen>>) -> Fact<Overall> {
    screens.and_then(|list, _| match list.as_slice() {
        [] => Claims::new().decide("nobody is attached"),
        [screen] => screen.locality.map(|locality| (*locality).into()),
        several => overall_of_several(several),
    })
}

fn overall_of_several(screens: &[Screen]) -> Fact<Overall> {
    let count = |wanted| {
        screens
            .iter()
            .filter(|screen| screen.locality.value() == Some(&wanted))
            .count()
    };
    let (local, remote) = (count(Locality::Local), count(Locality::Remote));
    let seen = format!(
        "of {} screens, {local} are local and {remote} are remote",
        screens.len()
    );

    let answer = if local > 0 && remote > 0 {
        Some(Overall::Mixed)
    } else if local == screens.len() {
        Some(Overall::Local)
    } else if remote == screens.len() {
        Some(Overall::Remote)
    } else {
        None
    };
    // As certain as the least certain screen that has an answer.
    let certainty = screens
        .iter()
        .filter_map(|screen| screen.locality.certainty())
        .min();

    let mut claims = Claims::new();
    match (answer, certainty) {
        (Some(answer), Some(certainty)) => {
            claims.claim(answer, certainty, Source::ProcessTree, seen);
        }
        _ => claims.note(Source::ProcessTree, seen),
    }
    claims.decide("it isn't known where some of the screens are")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{FakeSystem, RealSystem};

    fn screen(locality: Option<Locality>) -> Screen {
        let locality = locality.map_or_else(
            || Claims::new().decide("a test"),
            |locality| Fact::known(locality, Certain, Source::ProcessTree, "a test"),
        );
        let host = crate::host::detect(&FakeSystem::mac());
        Screen {
            path: Vec::new(),
            shares_files: shares_files(&host, &locality),
            locality,
        }
    }

    fn overall_of(localities: &[Option<Locality>]) -> Option<Overall> {
        let screens = localities.iter().copied().map(screen).collect();
        overall(&Fact::known(
            screens,
            Certain,
            Source::ProcessTree,
            "a test",
        ))
        .value()
        .copied()
    }

    #[test]
    fn several_screens_give_one_answer() {
        use Locality::{Local, Remote};
        assert_eq!(
            overall_of(&[Some(Local), Some(Local)]),
            Some(Overall::Local)
        );
        assert_eq!(
            overall_of(&[Some(Remote), Some(Remote)]),
            Some(Overall::Remote)
        );
        assert_eq!(
            overall_of(&[Some(Local), Some(Remote), None]),
            Some(Overall::Mixed)
        );
    }

    #[test]
    fn a_screen_we_know_nothing_about_never_counts_as_local() {
        assert_eq!(overall_of(&[Some(Locality::Local), None]), None);
        assert_eq!(overall_of(&[None]), None);
        assert_eq!(overall_of(&[]), None);
    }

    #[test]
    fn the_real_machine_can_be_examined() {
        let host = crate::host::detect(&RealSystem);
        let _ = detect(&RealSystem, &host);
    }
}
