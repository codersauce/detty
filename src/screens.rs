//! From this program outwards, to every screen that shows it.

use crate::{
    ancestry::End,
    environment::{self, Marker},
    fact::{
        Certainty::{Certain, Hint, Likely},
        Claims, Fact, Source,
    },
    layers, locality, loopback,
    multiplexers::{Asker, Attached, Open, Passes, Session, rex, tmux},
    programs::{Recognised, Role},
    report::{
        Connection, Container, Host, Layer, Locality, Multiplexer, MultiplexerKind, Overall,
        Screen, Transport,
    },
    system::System,
    viewpoint::{Client, Viewpoint},
};

/// How many multiplexers inside each other are followed.
const MAX_NESTING: usize = 4;

/// What is around a program or a client.
pub(crate) struct Surroundings {
    /// The multiplexer it is in.
    pub(crate) inside: Option<Multiplexer>,
    /// The screens from there on.
    pub(crate) screens: Fact<Vec<Screen>>,
    /// What the multiplexer passes on, if there is one.
    pub(crate) passes: Option<Passes>,
}

/// Looks around, one multiplexer at a time.
pub(crate) struct Explorer<'a, S> {
    host: &'a Host,
    asker: &'a Asker<'a, S>,
}

impl<'a, S: System> Explorer<'a, S> {
    pub(crate) const fn new(host: &'a Host, asker: &'a Asker<'a, S>) -> Self {
        Self { host, asker }
    }

    pub(crate) fn explore(&self, viewpoint: &Viewpoint<'a, S>) -> Surroundings {
        self.explore_level(viewpoint, 0)
    }

    fn explore_level(&self, viewpoint: &Viewpoint<'a, S>, level: usize) -> Surroundings {
        let ancestry = viewpoint.ancestry();
        let markers = environment::multiplexers(viewpoint);
        let nearest = ancestry.found.first().copied();
        let is_multiplexer = |found: &Recognised| matches!(found.role, Role::Multiplexer(_));
        if nearest.as_ref().is_some_and(is_multiplexer) || nearest.is_none() && !markers.is_empty()
        {
            return self.behind_multiplexer(viewpoint, nearest, &markers, level);
        }

        let login = environment::ssh_login(viewpoint);
        let mut other_end = None;
        if let Some(login) = login
            && login.same_address
            && nearest.is_some_and(|found| found.role == Role::Connection(Transport::Ssh))
            && level + 1 < MAX_NESTING
        {
            match loopback::ssh_client(viewpoint.system(), &login) {
                Ok(client) => {
                    let connection = layers::connection(viewpoint, nearest, Some(login));
                    return self.through_ssh(client, connection, level);
                }
                Err(why) => other_end = Some(why),
            }
        }

        // A multiplexer outside of the container would be invisible from here.
        let sees_everything = ancestry.end == End::FirstProcess
            && matches!(self.host.container.value(), None | Some(Container::None));
        let mut claims = Claims::new();
        let screen = vec![layers::one_screen(
            viewpoint, self.host, &ancestry, login, other_end,
        )];
        match nearest {
            Some(found) => claims.claim(
                screen,
                found.certainty,
                Source::ProcessTree,
                format!(
                    "the parents of {} lead to {} without a multiplexer",
                    viewpoint.subject(),
                    found.name
                ),
            ),
            None if sees_everything => claims.claim(
                screen,
                Likely,
                Source::ProcessTree,
                format!(
                    "no multiplexer among the parents of {}",
                    viewpoint.subject()
                ),
            ),
            None => claims.claim(
                screen,
                Hint,
                Source::Environment,
                "no variable names a multiplexer",
            ),
        }
        for marker in &markers {
            claims.dispute(
                Source::Environment,
                format!(
                    "{}, but {} is not a parent of {}, so the variable was probably inherited",
                    marker.observation,
                    marker.kind,
                    viewpoint.subject()
                ),
            );
        }
        Surroundings {
            inside: None,
            passes: None,
            screens: claims.decide("nothing shows this program"),
        }
    }

    /// The login comes from an ssh client on this machine, so the screens are those
    /// of the client.
    fn through_ssh(
        &self,
        client: u32,
        connection: Option<Connection>,
        level: usize,
    ) -> Surroundings {
        // Another ssh client can share the connection (ControlMaster), and that one
        // can be in another terminal. So this is never certain.
        let found = "an ssh client on this machine has the other end of the connection";
        let viewpoint = Viewpoint::client(self.asker.system(), Client::ssh(client));
        let mut screens = continue_path(self.explore_level(&viewpoint, level + 1));
        for screen in &mut screens {
            let connection = connection.clone().map(Layer::Connection);
            screen.path.splice(0..0, connection);
            screen.locality = screen
                .locality
                .clone()
                .seen_through(Source::ProcessTree, found);
        }
        Surroundings {
            inside: None,
            passes: None,
            screens: Fact::known(screens, Likely, Source::ProcessTree, found),
        }
    }

    /// The multiplexer knows who is looking; parents and variables don't.
    fn behind_multiplexer(
        &self,
        viewpoint: &Viewpoint<'a, S>,
        ancestor: Option<Recognised>,
        markers: &[Marker],
        level: usize,
    ) -> Surroundings {
        let mut screens = Claims::new();
        let kind = which_multiplexer(viewpoint, ancestor, markers, &mut screens);
        if let Some(login) = environment::ssh_login(viewpoint) {
            screens.note(
                Source::Environment,
                format!(
                    "{} is set, but it describes the login that started this session, \
                     not who is looking now",
                    login.variable
                ),
            );
        }

        let session = match kind.value() {
            None => Err(Open::Unknown(
                "it isn't clear which multiplexer to ask".into(),
            )),
            Some(kind) => self.ask(viewpoint, *kind, ancestor),
        };
        let inside = Some(layers::multiplexer(viewpoint, kind.clone(), &session));
        let passes = match &session {
            Ok(session) => session.passes.clone(),
            Err(why) => Passes::open(why),
        };
        let screens = match session {
            Ok(session) => {
                screens.claim(
                    self.screens_of(session.clients, level),
                    Certain,
                    Source::Multiplexer,
                    "it lists who is attached",
                );
                screens.decide("nobody was asked")
            }
            Err(Open::Unknown(why)) => screens.decide(&why),
            Err(Open::NotInTime(why)) => screens.not_in_time(why),
            Err(Open::NotAsked(why)) => screens.not_asked(why),
        };
        Surroundings {
            inside,
            screens,
            passes: Some(passes),
        }
    }

    fn ask(
        &self,
        viewpoint: &Viewpoint<'a, S>,
        kind: MultiplexerKind,
        ancestor: Option<Recognised>,
    ) -> Result<Session, Open> {
        let can_be_asked = matches!(kind, MultiplexerKind::Tmux | MultiplexerKind::Rex);
        if !can_be_asked {
            return Err(Open::Unknown(format!(
                "{kind} doesn't tell who is attached"
            )));
        }
        if self.asker.is_turned_off() {
            return Err(Open::NotAsked("asking multiplexers is turned off".into()));
        }
        let server = ancestor.map(|found| found.process);
        if kind == MultiplexerKind::Tmux {
            tmux::ask(self.asker, viewpoint, server)
        } else {
            let executable = server
                .and_then(|server| viewpoint.system().process(server))
                .and_then(|process| process.executable);
            rex::ask(self.asker, viewpoint, executable)
        }
    }

    fn screens_of(&self, clients: Vec<Attached>, level: usize) -> Vec<Screen> {
        let mut screens = Vec::new();
        for client in clients {
            match client {
                Attached::App(app) => {
                    screens.push(layers::app_screen(self.asker.system(), self.host, app));
                }
                Attached::Process(client) => {
                    if level + 1 == MAX_NESTING {
                        let why = "there are too many multiplexers inside each other";
                        screens.push(open_screen(Vec::new(), Claims::new().decide(why)));
                        continue;
                    }
                    let viewpoint = Viewpoint::client(self.asker.system(), client);
                    let around = self.explore_level(&viewpoint, level + 1);
                    screens.extend(continue_path(around));
                }
            }
        }
        screens
    }
}

/// Puts the multiplexer around a client in front of the paths of its screens.
fn continue_path(around: Surroundings) -> Vec<Screen> {
    let Surroundings {
        inside, screens, ..
    } = around;
    let first = inside.map(Layer::Multiplexer);
    match screens.value() {
        Some(list) => list
            .iter()
            .cloned()
            .map(|mut screen| {
                screen.path.splice(0..0, first.clone());
                screen
            })
            .collect(),
        // Somebody is there, but the multiplexer in between doesn't say who.
        None => vec![open_screen(
            first.into_iter().collect(),
            screens.and_then(|_, _| Claims::new().decide("it isn't known who is attached")),
        )],
    }
}

/// A screen whose terminal we can't see.
fn open_screen(path: Vec<Layer>, locality: Fact<Locality>) -> Screen {
    Screen {
        path,
        shares_files: locality
            .and_then(|_, _| Claims::new().decide("it isn't known where the terminal is")),
        locality,
    }
}

/// Decides which multiplexer is the nearest. Signs of outer ones go to `notes`.
fn which_multiplexer<S: System, T: PartialEq>(
    viewpoint: &Viewpoint<'_, S>,
    ancestor: Option<Recognised>,
    markers: &[Marker],
    notes: &mut Claims<T>,
) -> Fact<MultiplexerKind> {
    let mut kinds = Claims::new();
    let mut nearest = None;
    if let Some(found) = ancestor
        && let Role::Multiplexer(kind) = found.role
    {
        nearest = Some(kind);
        kinds.claim(
            kind,
            found.certainty,
            Source::ProcessTree,
            format!("{} is a parent of {}", found.name, viewpoint.subject()),
        );
    }
    for marker in markers {
        if nearest.is_some_and(|kind| kind != marker.kind) {
            notes.note(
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
    kinds.decide("the variables of several multiplexers are set")
}

/// One answer for all screens.
pub(crate) fn overall(screens: &Fact<Vec<Screen>>) -> Fact<Overall> {
    screens.and_then(|list, _| match list.as_slice() {
        [] => Claims::new().decide("nobody is attached"),
        [screen] => screen.locality.map(|locality| (*locality).into()),
        several => locality::of_several(several),
    })
}
