# What Rex answers

Checked on 2026-12-24 with stable Rex 1.0.1 (API revision 31) in a Linux container: its command line, the replies of its server, and the descriptions that `rex api describe` prints. What needs an app was seen with the Rex app 1.0.2 on macOS, whose server was a preview of 1.0.2. Both versions describe the list of clients in the same words. "Docs" means the [public documentation](https://www.superlogical.com/rex/docs/). Names and addresses are left out on purpose.

**Environment in a block:** `TERM_PROGRAM=rex`, `TERM_PROGRAM_VERSION`, `TERM=xterm-256color` (or `xterm-rex`), `COLORTERM`, `REX_SERVER` (server address), `REX_BLOCK`, `REX_BIN_DIR`, and on macOS `REX_APP`. The [docs](https://www.superlogical.com/rex/docs/automate/cli) mention all with `REX_`. They don't say that any of these cross ssh.

**Which machine runs this block?** `rex block inspect --json` has `.block.host_id`, and `rex whoami --json` has `.host_id` of the server. The API describes it (`rex api describe session.describe_block`): it identifies the machine and account the block runs as; if it equals your local server's `host_id`, the block sees the same files you do, otherwise treat the block as remote.

**Who is attached, and from where?** `rex client ls --json` (`-s SESSION` for one session, API `client.list` and `session.list_clients`):
- `info`: `kind` (app, cli, agent, other), `platform` (macos, ios, linux, windows, freebsd, web, other), `name`, `version`, `label`. The client says these itself.
- `principal`, set by the server: `kind` (peer, windows_peer, tailscale, paired_device, anonymous), `transport`, `remote_addr`, `node` (the name of the Tailscale device), `tags`, `path` (contains `login-server` if one passed the client on), and `pid` for peers.
- `connection_state`: connected, or lost for up to 60 seconds.
- The app on macOS shows up as two clients with the same `pid`; only one of them has `info`.
- There is no local/remote flag. Our inference: a `unix` peer is on the server's machine, unless something forwards the socket; `tailscale` and `tcp` came over the network, which can still be the same machine.
- Only apps show a session. The `rex` command has no way to attach a plain terminal, so its clients (`cli`) aren't screens.

**Who answers the terminal's questions?** Rex itself, also while nobody is attached: its name and version, Kitty images and keyboard, 24-bit color, and a cell size of 8x16 pixels that nobody measured. So these answers needn't be true for the device that is looking.

**Has it changed?** [Events](https://www.superlogical.com/rex/docs/reference/events.md) `client_connected` and `client_disconnected` for a session; `client_joined`, `client_left` and `client_changed` for the whole server (`rex events --all --json`).

**Is there an ssh inside the block?** `rex block call process` gives the terminal's child and foreground processes, and the event `terminal.process_changed` tells when that changes. detty doesn't use it.

**Not found in the docs:** the fields inside `principal`, `host_id`, `TERM_PROGRAM`, image and keyboard protocols, and how it works with tmux.

**Privacy:** these replies hold account names, email addresses, device names and network addresses. A library must not print them by default, and recordings must use invented ones.

**Careful:** the `rex` command starts a missing local server by default (`--autostart`, default true). A library that only wants to look must pass `--autostart=false`.
