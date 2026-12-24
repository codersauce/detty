# Is the person's screen local or remote?

Reviewed on 2026-12-24, before detty was written. [The design](../DESIGN.md) says what came of it.

**Bottom line:** no single signal answers this. Walk up the process tree from the multiplexer's *client*, treat environment variables as hints, and offer an opt-in shared-memory probe. Return "unknown" often. Sources were read at branch heads, so line numbers may drift. † = inferred or unconfirmed.

## Signals, ranked

| Signal | Proves | Trust | Cost | Main failure |
|---|---|---|---|---|
| Ancestor is `sshd*`, `dropbear`, `tailscaled`, `mosh-server`, `etterminal`, `ttyd`† | Arrived over that hop | High | Low | Stops at multiplexer servers, PID namespaces and [hidepid](https://man7.org/linux/man-pages/man5/proc.5.html) |
| Kitty query, `t=s` | Whatever answered shares this machine's memory | High if OK, none if not | Round trip | Remote multiplexer answers; private container `/dev/shm`† |
| `KITTY_WINDOW_ID` without `KITTY_PID` | [`kitten ssh`](https://github.com/kovidgoyal/kitty/blob/master/shell-integration/zsh/kitty-integration#L258) | High | Free | Only kitty |
| `SSH_CONNECTION` | An ancestor used SSH; gives peer IP | Medium | Free | Stale in multiplexers, lost by sudo |
| utmp / `who -m` | Remote host for this tty | Medium | Low | New ptys; [musl stubs it](https://github.com/kraj/musl/blob/kraj/master/src/legacy/utmpx.c) |
| logind `Remote`, `RemoteHost` | Login came from a [non-localhost PAM host](https://github.com/systemd/systemd/blob/main/src/login/pam_systemd.c#L1066) | Medium | Low | Loopback tunnels; stale for tmux servers† |
| Container/VM markers | A boundary, **not** remoteness | High | Low | Misread as "remote" |
| DA1 round-trip time | Slow suggests remote; fast proves nothing | Low | Round trip | [mosh](https://github.com/mobile-shell/mosh/blob/master/src/terminal/terminalfunctions.cc#L140) and [tmux](https://github.com/tmux/tmux/blob/master/input.c#L1667) answer themselves |

## Details that matter

**SSH**
- OpenSSH sets [`SSH_CLIENT` and `SSH_CONNECTION` always, `SSH_TTY` only with a pty](https://github.com/openssh/openssh-portable/blob/master/session.c#L1123). So `ssh host cmd` lacks `SSH_TTY`.
- Match the prefix `sshd-`: [`sshd-session` arrived in 9.8](https://www.openssh.com/txt/release-9.8).
- [Dropbear](https://github.com/mkj/dropbear/blob/master/src/svr-chansession.c#L1026), [Tailscale](https://github.com/tailscale/tailscale/blob/main/ssh/tailssh/incubator.go#L952) and [Teleport](https://github.com/gravitational/teleport/blob/master/lib/srv/ctx.go#L1200) set the same variables. Tailscale also puts `--remote-ip=` in its child's arguments.
- sudo's [keep list](https://github.com/sudo-project/sudo/blob/main/plugins/sudoers/env.c#L214) omits `SSH_*`. Since 1.9.14 it uses a new pty by default, which breaks `who -m`†. Look up [`SUDO_TTY`](https://github.com/sudo-project/sudo/blob/main/NEWS#L215) (1.9.17) instead.
- [`su -` clears the environment](https://github.com/util-linux/util-linux/blob/master/login-utils/su-common.c#L727).
- tty ownership adds little: local and SSH ptys both belong to the user†.
- macOS: use `PROC_PIDT_SHORTBSDINFO`. [XNU skips the same-user check](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/kern/proc_info.c#L2198). Tested: it reads PID 1 unprivileged, while `PROC_PIDTBSDINFO` fails with EPERM.

**Multiplexers**
- **tmux:** attaching refreshes [`SSH_CONNECTION` but not `SSH_TTY` or `SSH_CLIENT`](https://github.com/tmux/tmux/blob/master/options-table.c#L1387), and never changes running panes. The last attach wins. Use `list-clients -F '#{client_pid} #{client_tty} #{client_activity}'`.
- **zellij:** `list-clients` returns only [pane and command](https://github.com/zellij-org/zellij/blob/main/zellij-server/src/session_layout_metadata.rs#L66).
- **screen:** I found no client query†.
- **herdr:** sets `HERDR_ENV` and `TERM_PROGRAM=herdr`, and [strips outer-terminal variables but not `SSH_*`](https://github.com/herdrdev/herdr/blob/v0.9.5/src/pane.rs#L100). I found no documented client-origin query.
- **Rex:** `rex client ls` shows each client's [principal](https://www.superlogical.com/rex/docs/linux/remote-access.md). [Client info](https://www.superlogical.com/rex/docs/reference/events.md) has kind, name and platform, but no documented local/remote flag.

**Other transports and boundaries**
- **mosh:** the server detaches, so no sshd ancestor remains. It [unsets only `STY`](https://github.com/mobile-shell/mosh/blob/master/src/frontend/mosh-server.cc#L586), so the original `SSH_*` values survive†.
- **sshx:** sets [`TERM_PROGRAM=sshx`](https://github.com/ekzhang/sshx/blob/main/crates/sshx/src/terminal/unix.rs#L101).
- **VS Code:** its remote server sets [`VSCODE_IPC_HOOK_CLI`](https://github.com/microsoft/vscode/blob/main/src/vs/server/node/remoteTerminalChannel.ts#L268). Codespaces sets [`CODESPACES` and `CODESPACE_NAME`](https://docs.github.com/en/codespaces/developing-in-a-codespace/default-environment-variables-for-your-codespace).
- **Containers, WSL, chroot:** follow [systemd's `virt.c`](https://github.com/systemd/systemd/blob/main/src/basic/virt.c#L618). WSL is a separate kernel on the same physical computer.
- **Lima:** [uses ssh](https://github.com/lima-vm/lima/blob/master/cmd/limactl/shell.go#L47), so a local VM looks remote.
- **Not confirmed:** Gitpod, JetBrains Gateway, Cursor, kubectl exec, distrobox, OrbStack, Multipass, tmate, serial consoles, ET's environment.

**Names and terminal knowledge**
- OSC 7 tells the terminal your host. [fish](https://github.com/fish-shell/fish-shell/blob/master/share/functions/__fish_config_interactive.fish#L172) and WezTerm's integration emit it; [Ghostty](https://github.com/ghostty-org/ghostty/blob/main/src/os/hostname.zig) compares it with its own hostname. I found no standard way to read it back.
- **iTerm2 is the only terminal I found that can answer directly.** Its OSC 7 carries a [hashed boot-session ID](https://github.com/gnachman/iTerm2-shell-integration/blob/main/shell_integration/bash#L842), and [`ReportVariable`](https://iterm2.com/documentation-escape-codes.html) can return [`isLocalhost`](https://iterm2.com/documentation-variables.html). That needs [user permission](https://github.com/gnachman/iTerm2/blob/master/sources/PTYSession/iTermNaggingController.m) (file path†).
- kitty compares [hashed machine IDs](https://github.com/kovidgoyal/kitty/blob/master/docs/dnd-protocol.rst), but tells the program only during a drop. Cloned VMs can share IDs.
- [OSC 3008](https://github.com/uapi-group/specifications/blob/main/specs/osc_context.md) carries hostname, machine ID and boot ID, but is write-only. It defines `remote`; systemd's [emitter](https://github.com/systemd/systemd/blob/main/src/shared/osc-context.c) never sends that type.
- [Ghostty's `ssh-env`](https://github.com/ghostty-org/ghostty/blob/main/src/cli/ssh.zig#L379) forwards `TERM_PROGRAM`. `LC_TERMINAL` may cross SSH too. Both name the terminal, not its location.

**Probe safety**
- Follow [`icat`](https://github.com/kovidgoyal/kitty/blob/master/kittens/icat/detect.go#L46): `a=q`, your own 3-byte object with a random name, then DA1 as the end marker.
- Prefer `t=s` over `t=f`, because network mounts can fool files.
- WezTerm's [query handler](https://github.com/wezterm/wezterm/blob/main/term/src/terminalstate/kitty.rs#L181) reads the object itself, so a remote WezTerm multiplexer can say OK†.
- tmux 3.9 [accepts only direct data](https://github.com/tmux/tmux/blob/master/image-kitty.c#L1575).

## What programs do

| Program | Heuristic |
|---|---|
| [Pure](https://github.com/sindresorhus/pure/blob/main/pure.zsh#L944), [powerlevel10k](https://github.com/romkatv/powerlevel10k/blob/master/internal/p10k.zsh#L8498) | `SSH_*`, then `who -m`; best of the prompts |
| [oh-my-posh](https://github.com/JanDeDobbeleer/oh-my-posh/blob/main/src/segments/session.go#L23) | Same, IPv4 only |
| kitty integration | `KITTY_PID` means local, then `SSH_TTY`, then `who` |
| [fastfetch](https://github.com/fastfetch-cli/fastfetch/blob/dev/src/detection/terminalshell/terminalshell_linux.c#L325) | Parent walk to `sshd` or `sshd-*` |
| [starship](https://github.com/starship/starship/blob/main/src/context/mod.rs#L526), [yazi](https://github.com/sxyazi/yazi/blob/main/yazi-shared/src/env.rs#L24) | Any `SSH_*`; yazi also probes shared memory |
| [fish](https://github.com/fish-shell/fish-shell/blob/master/share/functions/prompt_login.fish#L24) | `SSH_TTY` only |
| [neovim](https://github.com/neovim/neovim/blob/master/runtime/plugin/osc52.lua) | 0.10 required `SSH_TTY`; now asks the terminal about OSC 52 |

I found no remote check in the files I read for chafa, timg, notcurses, delta, gh, chezmoi or emacs.

## Recommended algorithm

1. Record this host: name, hashed machine ID, container/VM/WSL boundary.
2. Choose starting points: your own PID, or every tmux client PID. If a multiplexer hides its clients, mark them unknown.
3. Walk up from each. A remote-access server gives **remote**. A known terminal emulator gives **local**. A nested tmux server means repeating step 2. PID 1 or a namespace edge gives **unknown**.
4. Get the peer from the *client's* environment, then utmp by tty, then logind. Trust your own `SSH_*` only outside multiplexers.
5. Optionally probe `t=s`. OK upgrades unknown to local, but never overrides a remote ancestor. Failure adds nothing.
6. Return a verdict **per client**, plus a summary: local, remote, mixed or unknown. Never infer "local" from missing evidence.
7. Build hops from this end. Each host knows only its previous peer, so mark earlier hops unknown.

For full chains, add a cooperative `LC_*` variable listing `hash@host` per hop. Sudo keeps `LC_*` values [without `%` or `/`](https://github.com/sudo-project/sudo/blob/main/plugins/sudoers/env.c#L202). The server must accept it: the sshd config that ships with macOS does, while OpenSSH's sample config has no `AcceptEnv` line.

## Nobody handles well

- Mixed local and remote clients on one session.
- Sessions that change sides after a program starts; re-check on focus or resize.
- `run0`: a new pty, [almost no environment](https://github.com/systemd/systemd/blob/main/src/run/run.c#L1395), and no useful ancestry†.
- `docker exec` inside an SSH session: ancestry and environment both vanish†.
- Names of hops before the last one.
- VNC, RDP or browser terminals: the terminal is local, but the person's screen is not.
