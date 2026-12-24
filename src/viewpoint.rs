//! Whose surroundings are looked at: this program's, or those of a client that a
//! multiplexer named.

use crate::{
    ancestry::{self, Ancestry, End},
    identity::Identity,
    programs::{Role, recognise},
    report::MultiplexerKind,
    system::{Process, System},
};

/// Real process trees are far shallower; this only stops a loop.
const MAX_DEPTH: usize = 64;

#[derive(Debug)]
pub(crate) struct Viewpoint<'a, S> {
    system: &'a S,
    process: u32,
    client: Option<Client>,
}

/// A client process: of a multiplexer, as that describes it, or of ssh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Client {
    /// For the text of observations, such as "tmux client".
    name: String,
    pub(crate) process: u32,
    /// The value of `TERM` that the client had.
    pub(crate) term: Option<String>,
    /// What the layer around the client said when the multiplexer asked for its name.
    pub(crate) identity: Option<Identity>,
    /// Whether the process with this ID really is that client. In a container, the
    /// same ID can belong to something else.
    confirmed: bool,
}

fn is_multiplexer(process: &Process) -> bool {
    recognise(process).is_some_and(|found| matches!(found.role, Role::Multiplexer(_)))
}

impl Client {
    pub(crate) fn new(
        system: &impl System,
        of: MultiplexerKind,
        process: u32,
        term: Option<String>,
        identity: Option<Identity>,
    ) -> Self {
        let confirmed = system
            .process(process)
            .and_then(|process| recognise(&process))
            .is_some_and(|found| found.role == Role::Multiplexer(of));
        Self {
            name: format!("{of} client"),
            process,
            term,
            identity,
            confirmed,
        }
    }

    /// An ssh client that was found in the process table.
    pub(crate) fn ssh(process: u32) -> Self {
        Self {
            name: "ssh client".into(),
            process,
            term: None,
            identity: None,
            confirmed: true,
        }
    }
}

impl<'a, S: System> Viewpoint<'a, S> {
    pub(crate) fn this_program(system: &'a S) -> Self {
        Self {
            system,
            process: system.process_id(),
            client: None,
        }
    }

    pub(crate) fn client(system: &'a S, client: Client) -> Self {
        Self {
            system,
            process: client.process,
            client: Some(client),
        }
    }

    pub(crate) const fn system(&self) -> &'a S {
        self.system
    }

    /// Whom the observations are about, for their text.
    pub(crate) fn subject(&self) -> String {
        self.client.as_ref().map_or_else(
            || "this program".into(),
            |client| format!("the {}", client.name),
        )
    }

    /// The parents, if the process is the one we think it is.
    pub(crate) fn ancestry(&self) -> Ancestry {
        if self.is_confirmed() {
            ancestry::walk(self.system, self.process)
        } else {
            Ancestry {
                found: Vec::new(),
                end: End::Unreadable,
            }
        }
    }

    /// An environment variable, where empty counts as not set.
    pub(crate) fn variable(&self, name: &str) -> Option<String> {
        let value = match &self.client {
            None => self.system.variable(name),
            Some(client) if name == "TERM" && client.term.is_some() => client.term.clone(),
            Some(client) if client.confirmed => self.system.process_variable(client.process, name),
            Some(_) => None,
        };
        value.filter(|value| !value.is_empty())
    }

    /// A variable that a multiplexer gives to its sessions. `sudo` and others
    /// remove it, but a parent inside of the same session still has it.
    pub(crate) fn session_variable(&self, name: &str) -> Option<String> {
        if let Some(value) = self.variable(name) {
            return Some(value);
        }
        self.lineage()
            .into_iter()
            .skip(1)
            .filter_map(|parent| self.system.process_variable(parent, name))
            .find(|value| !value.is_empty())
    }

    /// The process itself and its parents, up to the multiplexer.
    pub(crate) fn lineage(&self) -> Vec<u32> {
        let mut lineage = Vec::new();
        let mut id = self.process;
        while self.is_confirmed() && id > 1 && lineage.len() < MAX_DEPTH {
            let Some(process) = self.system.process(id) else {
                break;
            };
            // The client itself is a process of a multiplexer too.
            if !lineage.is_empty() && is_multiplexer(&process) {
                break;
            }
            lineage.push(id);
            id = process.parent;
        }
        lineage
    }

    /// What the next layer called itself when the multiplexer asked it.
    pub(crate) fn identity(&self) -> Option<&Identity> {
        self.client.as_ref()?.identity.as_ref()
    }

    fn is_confirmed(&self) -> bool {
        self.client.as_ref().is_none_or(|client| client.confirmed)
    }
}
