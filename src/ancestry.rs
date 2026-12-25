//! The parents of a process, up to the first one that explains the screen.

use crate::{
    programs::{Recognised, Role, recognise},
    system::{Platform, System},
};

/// Real process trees are far shallower; this only stops a loop.
const MAX_DEPTH: usize = 64;

/// What was found on the way up.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Ancestry {
    /// Parents with a role, nearest first. Nothing follows a multiplexer,
    /// because its parents only say who started it.
    pub(crate) found: Vec<Recognised>,
    pub(crate) end: End,
}

/// Why the walk stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    Multiplexer,
    FirstProcess,
    HiddenParent,
    Unreadable,
    TooDeep,
    NotAsked,
}

impl End {
    pub(crate) const fn describe(self) -> &'static str {
        match self {
            Self::Multiplexer => "the walk ends at a multiplexer",
            Self::FirstProcess => "the walk reached process 1",
            Self::HiddenParent => {
                "a parent is outside of what we can see, as at the edge of a container"
            }
            Self::Unreadable => "a parent can't be read",
            Self::TooDeep => "the process tree is too deep",
            Self::NotAsked => "detty doesn't look at parent processes on Windows yet",
        }
    }
}

/// Walks from the parent of `start` upwards.
pub(crate) fn walk(system: &impl System, start: u32) -> Ancestry {
    let mut found = Vec::new();
    if system.platform() == Platform::Windows {
        let end = End::NotAsked;
        return Ancestry { found, end };
    }
    let end = walk_into(system, start, &mut found);
    Ancestry { found, end }
}

fn walk_into(system: &impl System, start: u32, found: &mut Vec<Recognised>) -> End {
    let Some(first) = system.process(start) else {
        return End::Unreadable;
    };
    let mut child = first;
    for _ in 0..MAX_DEPTH {
        if child.id == 1 {
            return End::FirstProcess;
        }
        if child.parent == 0 {
            return End::HiddenParent;
        }
        let Some(process) = system.process(child.parent) else {
            return End::Unreadable;
        };
        if let Some(recognised) = recognise(&process) {
            // Several processes of one program count once, such as the two
            // that sshd has for each login.
            if found
                .last()
                .is_none_or(|last: &Recognised| last.role != recognised.role)
            {
                found.push(recognised);
            }
            if matches!(recognised.role, Role::Multiplexer(_)) {
                return End::Multiplexer;
            }
        }
        child = process;
    }
    End::TooDeep
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        report::{MultiplexerKind, TerminalKind, Transport},
        system::{FakeSystem, Process},
    };

    fn roles(system: &FakeSystem) -> (Vec<Role>, End) {
        let ancestry = walk(system, FakeSystem::PROCESS_ID);
        let roles = ancestry.found.iter().map(|found| found.role).collect();
        (roles, ancestry.end)
    }

    #[test]
    fn a_login_over_ssh_is_one_connection() {
        let system =
            FakeSystem::linux().parents(&["zsh", "sudo", "bash", "sshd-session", "sshd-session"]);
        assert_eq!(
            roles(&system),
            (vec![Role::Connection(Transport::Ssh)], End::FirstProcess)
        );
    }

    #[test]
    fn nothing_after_a_multiplexer_counts() {
        let system = FakeSystem::linux().parents(&["fish", "tmux: server", "ghostty"]);
        assert_eq!(
            roles(&system),
            (
                vec![Role::Multiplexer(MultiplexerKind::Tmux)],
                End::Multiplexer
            )
        );
    }

    #[test]
    fn a_terminal_opened_from_ssh_shows_both() {
        let system = FakeSystem::linux().parents(&["bash", "xterm", "bash", "sshd"]);
        assert_eq!(
            roles(&system).0,
            [
                Role::Terminal(TerminalKind::Xterm),
                Role::Connection(Transport::Ssh)
            ]
        );
    }

    #[test]
    fn a_container_edge_is_not_process_1() {
        let system = FakeSystem::linux().parents_without_init(&["bash"]);
        assert_eq!(roles(&system), (vec![], End::HiddenParent));
    }

    #[test]
    fn unreadable_and_looping_trees_end() {
        let process = |id, parent| Process {
            id,
            parent,
            name: "bash".into(),
            executable: None,
        };
        let me = FakeSystem::PROCESS_ID;
        assert_eq!(
            roles(&FakeSystem::linux().process(process(me, 500))).1,
            End::Unreadable
        );
        assert_eq!(roles(&FakeSystem::linux()).1, End::Unreadable);
        let looping = FakeSystem::linux()
            .process(process(me, 500))
            .process(process(500, me));
        assert_eq!(roles(&looping).1, End::TooDeep);
    }
}
