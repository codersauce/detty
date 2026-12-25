//! Whether a screen is on this machine, and whether it sees the same files.
//!
//! No sign at all means unknown, never local.

use crate::{
    ancestry::{Ancestry, End},
    environment::{self, SshLogin},
    fact::{
        Answer,
        Certainty::{Certain, Hint, Likely},
        Claims, Fact, Source, Stance,
    },
    multiplexers::{
        Open,
        rex::{App, Route},
    },
    programs::{Role, recognise},
    report::{Container, Host, Locality, Machine, Overall, Screen, Transport},
    system::{Platform, System},
    viewpoint::Viewpoint,
};

const FROM_HERE_OR_TUNNEL: &str =
    "this connection comes from this machine itself, or through a tunnel that ends here";

/// Whether the variables of an ssh login are probably left over: all parents are known, none
/// of them is an ssh server, and there is a display here. So it looks like a window that was
/// opened from an ssh login. The parents alone don't decide, because some servers leave the
/// login that started them, and their screens are still remote.
pub(crate) fn is_left_over<S: System>(viewpoint: &Viewpoint<'_, S>, ancestry: &Ancestry) -> bool {
    ancestry.found.is_empty()
        && ancestry.end == End::FirstProcess
        && environment::has_display_here(viewpoint)
}

/// Decides from the parents of a process, and else from its variables.
pub(crate) fn of_process<S: System>(
    viewpoint: &Viewpoint<'_, S>,
    host: &Host,
    ancestry: &Ancestry,
    login: Option<SshLogin>,
    other_end: Option<&str>,
) -> Fact<Locality> {
    let subject = viewpoint.subject();
    let mut claims = Claims::new();
    let left_over = login.filter(|_| is_left_over(viewpoint, ancestry));
    let login = login.filter(|_| left_over.is_none());
    let nearest = ancestry.found.first();
    match nearest.map(|found| (found, found.role)) {
        Some((found, Role::Terminal(kind))) => {
            let seen = format!("{kind} is a parent of {subject}, on this machine");
            let remote_above = ancestry
                .found
                .iter()
                .find(|above| matches!(above.role, Role::Connection(_)));
            let forwarded = viewpoint.system().platform() == Platform::Linux
                && environment::has_forwarded_display(viewpoint);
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
                "{} shows {subject} in a browser, which can be anywhere",
                found.name
            ),
        ),
        Some((found, Role::Connection(_))) => {
            let seen = format!("{} is a parent of {subject}", found.name);
            match login {
                Some(login) if login.same_address => {
                    claims.note(Source::ProcessTree, seen);
                    claims.note(
                        Source::Environment,
                        format!("{} has the same address at both ends", login.variable),
                    );
                    if let Some(other_end) = other_end {
                        claims.note(Source::ProcessTree, other_end);
                    }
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
            if let Some(login) = left_over {
                claims.note(
                    Source::Environment,
                    format!(
                        "{} is set, but no ssh server is a parent of {subject} and there is a \
                         display here, so it was probably inherited",
                        login.variable
                    ),
                );
            }
            claim_from_environment(viewpoint, host, login, &mut claims);
        }
    }
    if login.is_some_and(|login| login.same_address) {
        return claims.decide(FROM_HERE_OR_TUNNEL);
    }
    if ancestry.end == End::NotAsked && claims.is_undecided() {
        return Fact::not_asked(ancestry.end.describe());
    }
    claims.decide(match ancestry.end {
        End::HiddenParent => "not all parents can be seen from here",
        _ => "nothing says where the terminal is",
    })
}

/// Only for when the process tree has no answer.
fn claim_from_environment<S: System>(
    viewpoint: &Viewpoint<'_, S>,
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
    if environment::is_codespace(viewpoint) {
        claims.claim(
            Locality::Remote,
            Likely,
            Source::Environment,
            "CODESPACES is true",
        );
    }
    let is_wsl = host.machine.value() == Some(&Machine::Wsl);
    if is_wsl && login.is_none() && viewpoint.variable("WT_SESSION").is_some() {
        claims.claim(
            Locality::Local,
            Hint,
            Source::Environment,
            "Windows Terminal started it in WSL, on the same computer",
        );
    }
}

/// Decides for an app that Rex lists.
pub(crate) fn of_app(system: &impl System, app: &App) -> Fact<Locality> {
    let mut claims = Claims::new();
    if let Err(Open::NotInTime(why)) = &app.server_shares_files {
        return claims.not_in_time(why.clone());
    }
    let same_machine = app.server_shares_files == Ok(true);
    match app.route {
        // Both ends would then be somewhere else, or only one of them.
        _ if !same_machine => claims.note(
            Source::Multiplexer,
            "this block and the Rex server may be on different machines, \
             so the way to the server doesn't tell about this machine",
        ),
        Route::Socket => claim_from_socket(system, app, &mut claims),
        Route::Tailscale | Route::Tcp | Route::Pairing => {
            let own_address = app
                .address
                .as_ref()
                .is_some_and(|address| address.reveal().is_loopback());
            if own_address {
                claims.note(
                    Source::Multiplexer,
                    "the app comes from the loopback address: this machine, or a tunnel",
                );
            } else {
                // The same machine can come this way too.
                claims.claim(
                    Locality::Remote,
                    Likely,
                    Source::Multiplexer,
                    "the app reached the Rex server over the network",
                );
            }
        }
        Route::LoginServer => claims.note(
            Source::Multiplexer,
            "a login server connected for the app, which can be anywhere",
        ),
        Route::Unknown => {}
    }
    claims.decide("Rex doesn't tell where the app is")
}

/// A local socket can be forwarded, so the process that opened it decides.
fn claim_from_socket(system: &impl System, app: &App, claims: &mut Claims<Locality>) {
    let owner = app
        .process
        .and_then(|process| system.process(process))
        .and_then(|process| recognise(&process));
    match owner.map(|found| (found.role, found.name)) {
        Some((Role::Terminal(kind), _)) => claims.claim(
            Locality::Local,
            Certain,
            Source::ProcessTree,
            format!("the {kind} runs on this machine and is connected to the Rex server"),
        ),
        Some((Role::Connection(_), name)) => claims.claim(
            Locality::Remote,
            Likely,
            Source::ProcessTree,
            format!("{name} forwards the socket of the Rex server"),
        ),
        _ => claims.claim(
            Locality::Local,
            Likely,
            Source::Multiplexer,
            "the app uses a socket on this machine, which could be forwarded",
        ),
    }
}

/// Whether the terminal opens the same file for a path of this program.
pub(crate) fn shares_files(host: &Host, locality: &Fact<Locality>) -> Fact<bool> {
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

/// The same for an app that uses a socket of the Rex server. Rex tells this
/// apart from where the screen is.
pub(crate) fn app_shares_files(host: &Host, app: &App, locality: &Fact<Locality>) -> Fact<bool> {
    if app.route == Route::Socket && app.server_shares_files == Ok(false) {
        return Fact::known(
            false,
            Likely,
            Source::Multiplexer,
            "the block belongs to another machine or account than the Rex server",
        );
    }
    shares_files(host, locality)
}

/// One answer for several screens.
pub(crate) fn of_several(screens: &[Screen]) -> Fact<Overall> {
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
            claims.claim(answer, certainty, Source::Multiplexer, seen);
        }
        _ => claims.note(Source::Multiplexer, seen),
    }
    let missed = |screen: &Screen| matches!(screen.locality.answer(), Answer::NotInTime { .. });
    if answer.is_none() && screens.iter().any(missed) {
        return claims.not_in_time("the answer about some of the screens came too late");
    }
    claims.decide("it isn't known where some of the screens are")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{private::Private, system::FakeSystem};

    fn screen(locality: Option<Locality>) -> Screen {
        let locality = locality.map_or_else(
            || Claims::new().decide("a test"),
            |locality| Fact::known(locality, Certain, Source::ProcessTree, "a test"),
        );
        Screen {
            path: Vec::new(),
            shares_files: shares_files(&crate::host::detect(&FakeSystem::mac()), &locality),
            locality,
        }
    }

    fn overall_of(localities: &[Option<Locality>]) -> Option<Overall> {
        let screens: Vec<Screen> = localities.iter().copied().map(screen).collect();
        of_several(&screens).value().copied()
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
        assert_eq!(overall_of(&[None, None]), None);
    }

    fn app(route: Route) -> App {
        App {
            is_rex_app: true,
            version: None,
            route,
            process: Some(70),
            address: None,
            device: None,
            server_shares_files: Ok(true),
        }
    }

    fn found(system: &FakeSystem, app: &App) -> (Option<Locality>, Option<crate::Certainty>) {
        let fact = of_app(system, app);
        (fact.value().copied(), fact.certainty())
    }

    #[test]
    fn the_process_behind_the_socket_decides() {
        let mac = |name| FakeSystem::mac().processes(70, &[name]);
        let app = app(Route::Socket);
        assert_eq!(
            found(&mac("Rex"), &app),
            (Some(Locality::Local), Some(Certain))
        );
        assert_eq!(
            found(&mac("sshd-session"), &app),
            (Some(Locality::Remote), Some(Likely))
        );
        assert_eq!(
            found(&FakeSystem::mac(), &app),
            (Some(Locality::Local), Some(Likely))
        );
    }

    #[test]
    fn an_app_over_the_network_is_likely_remote() {
        let system = FakeSystem::mac();
        let mut app = app(Route::Tailscale);
        assert_eq!(found(&system, &app), (Some(Locality::Remote), Some(Likely)));
        app.address = "127.0.0.1".parse().ok().map(Private::new);
        assert_eq!(found(&system, &app), (None, None));
        assert_eq!(found(&system, &self::app(Route::LoginServer)).0, None);
    }

    #[test]
    fn a_block_of_another_server_tells_about_files_but_not_about_the_screen() {
        let system = FakeSystem::mac().processes(70, &["Rex"]);
        let host = crate::host::detect(&system);
        for route in [Route::Socket, Route::Tailscale] {
            let mut app = app(route);
            app.server_shares_files = Ok(false);
            let locality = of_app(&system, &app);
            assert_eq!(locality.value(), None);
            let shared = app_shares_files(&host, &app, &locality);
            let expected = (route == Route::Socket).then_some(&false);
            assert_eq!(shared.value(), expected);
        }
    }
}
