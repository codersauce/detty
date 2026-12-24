//! Who is at the other end when an ssh login comes from this same machine.
//!
//! An `ssh` process there isn't enough. The client that keeps a reverse tunnel open
//! (`ssh -R`) has such a socket too, and then whoever is typing is somewhere else.

use crate::{environment::SshLogin, system::System};

/// Finds the ssh client that this login belongs to. An error says why there is none
/// to rely on.
pub(crate) fn ssh_client(system: &impl System, login: &SshLogin) -> Result<u32, &'static str> {
    let connection = login
        .connection
        .ok_or("no variable has the ports of the connection")?;
    let processes = system.own_processes();
    let (client, connections) = processes
        .iter()
        .filter(|process| process.name == "ssh")
        .map(|process| (process.id, system.tcp_connections(process.id)))
        .find(|(_, connections)| connections.contains(&connection))
        .ok_or("no ssh client of this user has the other end")?;
    // A tunnel needs a connection of its own, or a child process in its place
    // (ProxyCommand). A tunnel in the background can lose the child, but it has no
    // terminal among its parents either.
    let has_children = processes.iter().any(|process| process.parent == client);
    if connections.len() > 1 || has_children {
        return Err("the ssh client at the other end can be a tunnel, \
                    because this isn't its only connection");
    }
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        environment,
        system::{FakeSystem, TcpConnection},
        viewpoint::Viewpoint,
    };

    fn connection(local: &str, remote: &str) -> TcpConnection {
        TcpConnection {
            local: local.parse().expect("an address"),
            remote: remote.parse().expect("an address"),
        }
    }

    fn client(system: &FakeSystem) -> Option<u32> {
        let login = environment::ssh_login(&Viewpoint::this_program(system)).expect("a login");
        ssh_client(system, &login).ok()
    }

    fn login() -> FakeSystem {
        FakeSystem::linux().variable("SSH_CONNECTION", "::1 50000 ::1 22")
    }

    #[test]
    fn the_client_is_the_process_with_the_other_end() {
        let system = login()
            .processes(70, &["ssh", "zsh"])
            .processes(80, &["ssh", "zsh"])
            .tcp_connection(70, connection("[::1]:50001", "[::1]:22"))
            .tcp_connection(80, connection("[::1]:50000", "[::1]:22"));
        assert_eq!(client(&system), Some(80));
        // The server's end of the same connection isn't it.
        let server = login()
            .processes(70, &["ssh"])
            .tcp_connection(70, connection("[::1]:22", "[::1]:50000"));
        assert_eq!(client(&server), None);
        assert_eq!(client(&login()), None);
    }

    #[test]
    fn a_tunnel_is_not_a_client() {
        let base = login()
            .processes(70, &["ssh", "zsh"])
            .tcp_connection(70, connection("[::1]:50000", "[::1]:22"));
        assert_eq!(client(&base), Some(70));
        let tunnel = base
            .clone()
            .tcp_connection(70, connection("192.0.2.1:40000", "198.51.100.1:22"));
        assert_eq!(client(&tunnel), None);
        let with_proxy_command = base.processes(71, &["ssh", "ssh", "zsh"]);
        assert_eq!(client(&with_proxy_command), None);
    }

    #[test]
    fn other_programs_that_forward_are_not_clients() {
        for name in ["sshd", "tailscaled", "socat"] {
            let system = login()
                .processes(70, &[name])
                .tcp_connection(70, connection("[::1]:50000", "[::1]:22"));
            assert_eq!(client(&system), None);
        }
    }
}
