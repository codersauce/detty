# What Rex answers

Checked on macOS with a preview build of Rex 1.0.2 (API revision 37) on 2026-12-24, read-only. "Docs" means the public documentation. Names and addresses are left out on purpose.

**Environment in a block:** `TERM_PROGRAM=rex`, `TERM_PROGRAM_VERSION`, `TERM=xterm-256color` (`xterm-rex` after `rex terminfo setup`), `REX_SERVER` (server address), `REX_BLOCK`, `REX_APP`, `REX_BIN_DIR`. The docs mention `REX_BLOCK`, `REX_SERVER`, `REX_BIN_DIR` and `REX_SESSION`. They don't document that any of these cross ssh.

**Which machine runs this block?** `rex block inspect --json` has `.block.host_id`, and `rex whoami --json` has `.host_id` of the server. The API's own description (`rex api describe session.describe_block`): it identifies the machine and account the block runs as; if it equals your local server's `host_id`, the block sees the same files you do, otherwise treat the block as remote.

**Who is attached, and from where?** `rex client ls --json` (`-s SESSION` for one session, API `session.list_clients`):
- `info`: `kind` (app, cli, agent, other), `platform` (macos, ios, linux, windows, freebsd, web, other), `name`, `version`, `label` (chosen by the person). The client says these itself.
- `principal`, set by the server: `kind` (peer, windows_peer, tailscale, paired_device, anonymous), `transport` (unix, named_pipe, tcp, tailscale, pairing; "a login server passes it on unchanged"), `remote_addr`, the Tailscale device name, `tags` (a tagged client is a machine, not a person), `pid` for peers.
- `connection_state`: connected, or lost for up to 60 seconds.
- One app shows up as two clients with the same pid; only one of them has `info`.
- There is no local/remote flag. Our inference: a `unix` peer is on the server's machine, unless something forwards the socket; `tailscale` and `tcp` came over the network, which can still be the same machine.

**Has it changed?** Session events `client_connected` and `client_disconnected`; `client_joined`, `client_left`, `client_changed` for the whole server (`rex events --all --json`).

**Is there an ssh inside the block?** Block method `process` ("Describe the terminal's child and foreground processes") and event `terminal.process_changed`. `terminal.pwd_changed` carries `file://host/...` from shells that report it. Not tried.

**Not documented:** XTVERSION, image and keyboard protocols, behavior with tmux, a host name of the server.

**Privacy:** these replies hold account names, email addresses, device names and network addresses. A library must not print them by default, and recordings must use invented ones.

**Careful:** the `rex` command starts a missing local server by default (`--autostart`, default true). A library that only wants to look must pass `--autostart=false`.
