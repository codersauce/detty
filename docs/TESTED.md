# What was tested on real machines

Every pull request runs the tests with described machines and
[recorded reports](../tests/recorded). This page is about the real thing. "Nightly" is
[a workflow](../.github/workflows/terminals.yml) that opens real terminals, so its last
run is newer than the date here. "By a person" is
[the round below](#a-round-by-a-person). **Not tested** means that detty may be right, but
nobody has seen it.

If you have one of the untested ones,
[a report](https://github.com/codersauce/detty/issues/new?template=wrong-detection.yml)
helps, also when everything is right.

## A round by a person

On 2026-12-24 and 25, a person went through 53 cases on macOS and Ubuntu. Windows and WSL
weren't part of it: what this page says about WSL comes only from the nightly run on
GitHub's machines.

| System | Shown by | How |
|---|---|---|
| macOS 26.5, arm64 | Apple Terminal 2.15, iTerm2 3.7.10, WezTerm 20240203, Rex 1.0.3 snapshot 2524 | directly, and through `ssh localhost` |
| Ubuntu 24.04, x86-64 | GNOME Terminal 3.52.0, kitty 0.32.2, xterm 390 | directly and with tmux 3.4; through ssh to the same machine and to a virtual machine with Ubuntu 24.04.5, with tmux on either side or both |
| Ubuntu 24.04, x86-64 | GNOME Terminal 3.52.0 | herdr 0.9.5 and Zellij 0.46.2 on either side of ssh; tmux in tmux; tmux detached and attached again; local and remote viewers at once; a reverse tunnel |

**52 of the 53 were right** with the code before commit `77eb847`. The other one was
`ssh localhost` inside Rex, where macOS hides the variables of Rex. `77eb847` fixes it, and
changes only what detty does about Rex. With that commit, only this case and its controls
were tried again: on a fresh Mac with two panes open and the ssh of macOS, detty said
`ssh → Rex → Rex app` and `local`.

All other results here are from before `77eb847`, too. The nightly ones have the code of
`ce56dc6`.

## Terminals

Each one directly and in tmux on the same machine.

| Terminal | System | Version | Tested | How |
|---|---|---|---|---|
| Alacritty | Linux | 0.15.1 | 2026-12-24 | nightly |
| foot | Linux | 1.21.0 | 2026-12-24 | nightly |
| GNOME Terminal | Linux | 3.56.2 | 2026-12-24 | nightly |
| kitty | Linux | 0.41.1 | 2026-12-24 | nightly |
| Konsole | Linux | 25.04.2 | 2026-12-24 | nightly |
| rxvt-unicode | Linux | 9.31 | 2026-12-24 | nightly |
| Xfce Terminal | Linux | 1.1.4 | 2026-12-24 | nightly |
| xterm | Linux | 398 | 2026-12-24 | nightly |
| GNOME Terminal | Linux | 3.52.0 | 2026-12-24/25 | by a person |
| kitty | Linux | 0.32.2 | 2026-12-24/25 | by a person |
| xterm | Linux | 390 | 2026-12-24/25 | by a person |
| Apple Terminal | macOS | 2.15 | 2026-12-24 | nightly |
| Ghostty | macOS | 1.4.0 | 2026-12-25 | nightly |
| Ghostty | macOS | 1.3.2 | 2026-12-24 | by hand |
| iTerm2 | macOS | 3.7.10 | 2026-12-24 | nightly |
| WezTerm | macOS | 20240203 | 2026-12-24 | nightly |
| Windows Terminal | Windows | 1.23, 1.25 | 2026-12-25 | nightly |
| mintty (Git Bash) | Windows | 3.8.3 | 2026-12-25 | nightly, with and without ConPTY |
| Old console window | Windows | Server 2022 and 2025, Windows 11 | 2026-12-25 | nightly; detty can't name it |
| Windows Terminal | WSL2 | 1.23 | 2026-12-24 | nightly only |
| Old console window, without tmux | WSL2 | Windows Server 2025 | 2026-12-24 | nightly only; detty can't name it |
| kitty | macOS | | **not tested** | GitHub's Macs have no OpenGL 3.3 |
| Contour, Hyper, JetBrains, Linux console, mlterm, Rio, st, VS Code, Warp, Zed | | | **not tested** | |

## Systems

| System | Tested | How |
|---|---|---|
| macOS, Apple silicon | 2026-12-24/25 | every pull request; macOS 26.5 by a person |
| Ubuntu, x86-64 | 2026-12-24/25 | every pull request; 24.04 by a person |
| Alpine (musl) | 2026-12-24 | every pull request, in a container |
| Debian 11 with Rust 1.88 | 2026-12-24 | every pull request, in a container |
| WSL2 with Alpine 3.24 | 2026-12-24 | nightly only, on GitHub's machines |
| WSL1 | **not tested** | |
| Kubernetes, Podman | **not tested** | |
| Windows Server 2022 and 2025, x86-64, without WSL | 2026-12-25 | nightly; 2025 also every pull request |
| Windows 11, arm64, without WSL | 2026-12-25 | nightly |
| Windows 11, a desktop that somebody uses | **not tested** | [a round](WINDOWS_ROUND.md) is ready for it |

## Multiplexers

| Multiplexer | Version | Tested | How |
|---|---|---|---|
| tmux: one client | 3.5a, 3.7c, 3.8a | 2026-12-24 | nightly |
| tmux: nobody attached, two clients, tmux in tmux | 3.7c | 2026-12-24 | by hand |
| tmux: one client, tmux in tmux, detached and attached again | 3.4 | 2026-12-24/25 | by a person |
| tmux before 3.4 | | **not tested** | |
| Rex: its app here, and on another device at the same time | 1.0.2-preview.2 | 2026-12-24 | by hand |
| Rex: its app here, and `ssh localhost` in it | 1.0.3 snapshot 2524 | 2026-12-24/25 | by a person |
| Rex: a block on another machine | | **not tested** | |
| herdr, on either side of ssh | 0.9.5 | 2026-12-24/25 | by a person |
| Zellij, on either side of ssh | 0.46.2 | 2026-12-24/25 | by a person |
| GNU Screen, WezTerm's multiplexer, abduco, dtach | | **not tested** | |

## Connections

| Connection | Tested | How |
|---|---|---|
| ssh to the same machine, and through a reverse tunnel | 2026-12-24 | by hand, in containers |
| ssh to the same machine, and through a reverse tunnel | 2026-12-24/25 | by a person, on Ubuntu; without the tunnel also on macOS |
| ssh to the same machine, with Windows' own ssh server | 2026-12-25 | nightly; detty can't say yet where the screen is |
| ssh to a virtual machine with Ubuntu | 2026-12-24/25 | by a person |
| ssh to or from another physical computer | **not tested** | |
| mosh, Eternal Terminal, Codespaces, a terminal in the browser | **not tested** | |

## Chains that people use

| Chain | Tested |
|---|---|
| iTerm2 → tmux | 2026-12-24 |
| Ghostty → tmux | 2026-12-24 |
| GNOME Terminal → tmux | 2026-12-24 |
| Windows Terminal → WSL2 → tmux | 2026-12-24 |
| Rex on two devices at once | 2026-12-24 |
| Rex → `ssh localhost` | 2026-12-24/25 |
| GNOME Terminal → ssh → tmux | 2026-12-24/25 |
| GNOME Terminal → tmux → ssh → tmux | 2026-12-24/25 |
| Ghostty → ssh | **not tested** |
| Ghostty → ssh → tmux | **not tested** |
| Windows Terminal → ssh → tmux | **not tested** |
| VS Code → ssh | **not tested** |
