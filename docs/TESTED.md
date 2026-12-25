# What was tested on real machines

Every pull request runs the tests with described machines and
[recorded reports](../tests/recorded). This page is about the real thing. "Nightly" is
[a workflow](../.github/workflows/terminals.yml) that opens real terminals, so its last
run is newer than the date here. **Not tested** means that detty may be right, but nobody
has seen it.

If you have one of the untested ones,
[a report](https://github.com/codersauce/detty/issues/new?template=wrong-detection.yml)
helps, also when everything is right.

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
| Apple Terminal | macOS | 2.15 | 2026-12-24 | nightly |
| Ghostty | macOS | 1.3.2 | 2026-12-24 | by hand |
| iTerm2 | macOS | 3.7.10 | 2026-12-24 | nightly |
| WezTerm | macOS | 20240203 | 2026-12-24 | nightly |
| Windows Terminal | WSL2 | 1.23 | 2026-12-24 | nightly |
| Old console window, without tmux | WSL2 | Windows Server 2025 | 2026-12-24 | nightly; detty can't name it |
| kitty | macOS | | **not tested** | GitHub's Macs have no OpenGL 3.3 |
| Contour, Hyper, JetBrains, Linux console, mintty, mlterm, Rio, st, VS Code, Warp, Zed | | | **not tested** | |

## Systems

| System | Tested | How |
|---|---|---|
| macOS, Apple silicon | 2026-12-24 | every pull request |
| Ubuntu, x86-64 | 2026-12-24 | every pull request |
| Alpine (musl) | 2026-12-24 | every pull request, in a container |
| Debian 11 with Rust 1.88 | 2026-12-24 | every pull request, in a container |
| WSL2 with Alpine 3.24 | 2026-12-24 | nightly |
| WSL1 | **not tested** | |
| Kubernetes, Podman | **not tested** | |
| Windows without WSL | doesn't compile yet | planned for 0.2.0 |

## Multiplexers

| Multiplexer | Version | Tested | How |
|---|---|---|---|
| tmux: one client | 3.5a, 3.7c, 3.8a | 2026-12-24 | nightly |
| tmux: nobody attached, two clients, tmux in tmux | 3.7c | 2026-12-24 | by hand |
| tmux before 3.5 | | **not tested** | |
| Rex: its app here, and on another device at the same time | 1.0.2-preview.2 | 2026-12-24 | by hand |
| Rex: a block on another machine | | **not tested** | |
| GNU Screen, Zellij, herdr, WezTerm's multiplexer, abduco, dtach | | **not tested** | |

## Connections

| Connection | Tested | How |
|---|---|---|
| ssh to the same machine, and through a reverse tunnel | 2026-12-24 | by hand, in containers |
| ssh from another computer | **not tested** | |
| mosh, Eternal Terminal, Codespaces, a terminal in the browser | **not tested** | |

## Chains that people use

| Chain | Tested |
|---|---|
| iTerm2 → tmux | 2026-12-24 |
| Ghostty → tmux | 2026-12-24 |
| GNOME Terminal → tmux | 2026-12-24 |
| Windows Terminal → WSL2 → tmux | 2026-12-24 |
| Rex on two devices at once | 2026-12-24 |
| Ghostty → ssh | **not tested** |
| Ghostty → ssh → tmux | **not tested** |
| tmux → ssh → tmux | **not tested** |
| Windows Terminal → ssh → tmux | **not tested** |
| VS Code → ssh | **not tested** |
