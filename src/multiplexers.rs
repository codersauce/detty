//! Asking multiplexers who is attached. Only commands that change nothing.

use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};

use crate::{
    fact::{Claims, Fact},
    report::{MultiplexerKind, Passthrough, Support},
    system::{CommandError, System},
    viewpoint::Client,
};

pub(crate) mod rex;
pub(crate) mod tmux;

/// Why a multiplexer didn't tell who is attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Open {
    Unknown(String),
    NotInTime(String),
    NotAsked(String),
}

impl<T: Into<String>> From<T> for Open {
    fn from(why: T) -> Self {
        Self::Unknown(why.into())
    }
}

/// What a multiplexer says about the session that a program is in.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Session {
    pub(crate) version: Option<String>,
    /// Whether it passes sequences on, if it tells.
    pub(crate) passthrough: Option<Fact<Passthrough>>,
    pub(crate) passes: Passes,
    pub(crate) clients: Vec<Attached>,
}

/// What a multiplexer passes on by itself, to everybody who is attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Passes {
    pub(crate) clipboard: Fact<Support>,
    pub(crate) hyperlinks: Fact<Support>,
}

impl Passes {
    /// For a multiplexer that says nothing about it.
    pub(crate) fn unknown(why: &str) -> Self {
        Self {
            clipboard: Claims::new().decide(why),
            hyperlinks: Claims::new().decide(why),
        }
    }

    /// For when there is no session to read it from.
    pub(crate) fn open(why: &Open) -> Self {
        let fact = || match why {
            Open::Unknown(why) => Claims::new().decide(why),
            Open::NotInTime(why) => Claims::new().not_in_time(why.clone()),
            Open::NotAsked(why) => Fact::not_asked(why.clone()),
        };
        Self {
            clipboard: fact(),
            hyperlinks: fact(),
        }
    }
}

/// Someone who is attached.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Attached {
    /// A process on this machine that draws into another terminal.
    Process(Client),
    /// An app that is itself the terminal.
    App(rex::App),
}

/// Runs the commands of multiplexers.
///
/// All commands of one program share one time limit, so a program that hangs
/// costs its limit once. The same command is never run twice.
#[derive(Debug)]
pub(crate) struct Asker<'a, S> {
    system: &'a S,
    /// The time for each program, or nothing if asking is turned off.
    limit: Option<Duration>,
    spent: RefCell<HashMap<MultiplexerKind, Duration>>,
    answers: RefCell<HashMap<Vec<String>, Result<String, Open>>>,
}

impl<'a, S: System> Asker<'a, S> {
    pub(crate) fn new(system: &'a S, limit: Option<Duration>) -> Self {
        Self {
            system,
            limit,
            spent: RefCell::default(),
            answers: RefCell::default(),
        }
    }

    pub(crate) const fn system(&self) -> &'a S {
        self.system
    }

    pub(crate) const fn is_turned_off(&self) -> bool {
        self.limit.is_none()
    }

    /// Runs the first of `programs` that exists, once for each list of arguments
    /// and all at the same time. An error says why there is no answer.
    fn run(
        &self,
        kind: MultiplexerKind,
        programs: &[String],
        argument_lists: &[&[&str]],
    ) -> Vec<Result<String, Open>> {
        let key = |arguments: &[&str]| -> Vec<String> {
            let arguments = arguments.iter().map(ToString::to_string);
            programs.iter().cloned().chain(arguments).collect()
        };
        let new: Vec<&[&str]> = argument_lists
            .iter()
            .copied()
            .filter(|arguments| !self.answers.borrow().contains_key(&key(arguments)))
            .collect();
        let results = self.run_now(kind, programs, &new);
        let mut answers = self.answers.borrow_mut();
        for (arguments, result) in new.into_iter().zip(results) {
            answers.insert(key(arguments), result);
        }
        argument_lists
            .iter()
            .map(|arguments| answers[&key(arguments)].clone())
            .collect()
    }

    fn run_now(
        &self,
        kind: MultiplexerKind,
        programs: &[String],
        argument_lists: &[&[&str]],
    ) -> Vec<Result<String, Open>> {
        let limit = self.limit.unwrap_or_default();
        for program in programs {
            let spent = self.spent.borrow().get(&kind).copied().unwrap_or_default();
            let remaining = limit.saturating_sub(spent);
            if remaining.is_zero() {
                let late = Err(not_in_time(kind));
                return vec![late; argument_lists.len()];
            }
            let start = Instant::now();
            let results = self.system.run(program, argument_lists, remaining);
            let spent = if results.contains(&Err(CommandError::TimedOut)) {
                limit
            } else {
                spent + start.elapsed()
            };
            self.spent.borrow_mut().insert(kind, spent);
            if results.contains(&Err(CommandError::NotFound)) {
                continue;
            }
            return results
                .into_iter()
                .map(|result| {
                    result.map_err(|error| match error {
                        CommandError::TimedOut => not_in_time(kind),
                        _ => format!("{kind} refused to answer").into(),
                    })
                })
                .collect();
        }
        let missing = Err(format!("the command of {kind} wasn't found").into());
        vec![missing; argument_lists.len()]
    }
}

fn not_in_time(kind: MultiplexerKind) -> Open {
    Open::NotInTime(format!("{kind} didn't answer in time"))
}

/// The command of a multiplexer: first the program that its server runs, since
/// another version may not understand the server, then the one in `PATH`.
fn programs(server: Option<String>, name: &str) -> Vec<String> {
    let same_name = |path: &String| path.rsplit('/').next() == Some(name) && path.starts_with('/');
    server
        .filter(same_name)
        .into_iter()
        .chain(std::iter::once(name.to_owned()))
        .collect()
}
