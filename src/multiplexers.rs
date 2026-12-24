//! Asking multiplexers who is attached. Only commands that change nothing.

use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};

use crate::{
    report::MultiplexerKind,
    system::{CommandError, System},
    viewpoint::Client,
};

pub(crate) mod rex;
pub(crate) mod tmux;

/// What a multiplexer says about the session that a program is in.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Session {
    pub(crate) version: Option<String>,
    pub(crate) clients: Vec<Attached>,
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
    answers: RefCell<HashMap<Vec<String>, Result<String, String>>>,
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

    /// Runs the first of `programs` that exists. An error says why there is no
    /// answer.
    fn run(
        &self,
        kind: MultiplexerKind,
        programs: &[String],
        arguments: &[&str],
    ) -> Result<String, String> {
        let key: Vec<String> = programs
            .iter()
            .cloned()
            .chain(arguments.iter().map(ToString::to_string))
            .collect();
        if let Some(answer) = self.answers.borrow().get(&key) {
            return answer.clone();
        }
        let answer = self.run_now(kind, programs, arguments);
        self.answers.borrow_mut().insert(key, answer.clone());
        answer
    }

    fn run_now(
        &self,
        kind: MultiplexerKind,
        programs: &[String],
        arguments: &[&str],
    ) -> Result<String, String> {
        let limit = self.limit.unwrap_or_default();
        for program in programs {
            let spent = self.spent.borrow().get(&kind).copied().unwrap_or_default();
            let remaining = limit.saturating_sub(spent);
            if remaining.is_zero() {
                return Err(format!("{kind} didn't answer in time"));
            }
            let start = Instant::now();
            let result = self.system.run(program, arguments, remaining);
            let spent = match result {
                Err(CommandError::TimedOut) => limit,
                _ => spent + start.elapsed(),
            };
            self.spent.borrow_mut().insert(kind, spent);
            match result {
                Ok(output) => return Ok(output),
                Err(CommandError::NotFound) => {}
                Err(CommandError::TimedOut) => {
                    return Err(format!("{kind} didn't answer in time"));
                }
                Err(CommandError::Failed) => return Err(format!("{kind} refused to answer")),
            }
        }
        Err(format!("the command of {kind} wasn't found"))
    }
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
