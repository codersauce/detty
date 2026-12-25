# What was tested on real machines

Every pull request runs the tests with described machines and
[recorded reports](../tests/recorded). This page is about the real thing. "Nightly" is
[a workflow](../.github/workflows/terminals.yml) that opens real terminals, so its last
run is newer than the date here. "By a person" is
[the round below](#a-round-by-a-person), and "the separate run" is
[the one on Windows 11](#a-separate-run-on-windows-11). "The VTE and Orca run" is
[the last one](#a-run-for-vte-orca-rex-and-herdr-core). **Not tested** means that detty may be
right, but nobody has seen it.

If you have one of the untested ones,
[a report](https://github.com/codersauce/detty/issues/new?template=wrong-detection.yml)
helps, also when everything is right.

## A round by a person

On 2026-12-24 and 25, a person went through 53 cases on macOS and Ubuntu. Windows and WSL
weren't part of it.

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

All other results of 2026-12-24 on this page are from before `77eb847`, too. The nightly ones
of that day have the code of `ce56dc6`.

## A separate run on Windows 11

On 2026-12-25, [the ten steps for Windows](WINDOWS_ROUND.md) were run on a virtual desktop,
not by a person at a computer, with the code of `ee49e9c`: 27 setups with 54 reports.
**Steps 1 to 9 were right.** The slowest command took 2.05 seconds, and no reply was left in
the input.

| Part | Version |
|---|---|
| Windows 11 Pro, x86-64, a virtual desktop | build 26200.6584 |
| Windows Terminal | 1.18.10301.0 and 1.25.3131.0 |
| PowerShell | 5.1.26100.6584 |
| Git for Windows, with mintty | 2.56.1.2, with 3.8.3 |
| VS Code | 1.151.1 |
| ssh of Windows, to a virtual machine with Linux | 9.5.5.1 |
| WSL2 with Ubuntu 26.04 and tmux | 3.6 |
| herdr and Zellij | 0.9.5 and 0.46.2 |

- Windows Terminal 1.18 and 1.25 and the old console, each with PowerShell and `cmd`, and Git
  Bash were also tried through ssh into Ubuntu, there directly and in tmux.
- Windows Terminal 1.25 confirms Kitty's keyboard, also through WSL and ssh. 1.18 answers
  neither that question nor the one about Sixel.
- herdr and Zellij ran in WSL2, directly and after ssh, with Windows Terminal 1.25 only. Both
  were recognised. Who is attached and the locality were "unknown", as expected. Zellij didn't
  answer about Sixel in time.
- The old console had no name yet with this code. The nightly run tests the name.
- The program for Linux was built with `libc` 0.2.191, not with 0.2.192 as in `Cargo.lock`.

**Not covered:**

- Step 10, ssh into Windows from another computer. The nightly run only has ssh from the
  same machine, where detty can't tell the locality.
- A person at a computer: [the round for that](WINDOWS_ROUND.md) is still open.
- A physical computer that somebody uses every day, a second physical computer, and a Mac at
  the other end of ssh.
- WSL1.
- Arrow keys other than one, and whether an image is really drawn.

## A run for VTE, Orca, Rex and herdr-core

On 2026-12-25, what is new since 0.2.0 was tried in real programs, and herdr-core for the first
time. The code was that of `9d7dd28` for VTE and Orca, `4286aa5` for Rex and WSL, and `d3f0dec`
for herdr-core.

| Path | detty says |
|---|---|
| LXTerminal 0.4.0 on Ubuntu 24.04.5, with VTE 0.76.0 | VTE terminal 7600; links and locality unknown |
| GNOME Terminal 3.52.0 → ssh → Ubuntu 24.04.5 in a virtual machine | VTE terminal 7600, because its own name doesn't cross ssh; remote |
| Orca 1.4.323 on Ubuntu 24.04.5 | Orca 1.4.323; links; locality unknown |
| The same, in tmux 3.4 without settings | no links, because tmux doesn't pass them on; with its `hyperlinks` feature turned on, links |
| Rex 1.0.3 snapshot 2524 on macOS 26.5 → `TERM=xterm-rex ssh` → a virtual machine with Ubuntu 24.04.5 | Rex, likely, without asking the terminal, and certain after asking; remote |
| The same with `xterm-256color`, which Rex set there | Rex only after asking |
| Apple Terminal 2.15 → ssh → the same virtual machine | no Rex |
| Windows Terminal 1.18 → WSL2 with Ubuntu 26.04 and Microsoft's kernel | WSL, certain; local; files not shared |
| The same with a kernel of our own, `6.18.33.2-custom`, and the code of `d3f0dec` | WSL, likely, by `WSL_DISTRO_NAME`; local; files not shared |
| The same without `WSL_DISTRO_NAME` and `WSL_INTEROP` | a virtual machine; locality unknown; files not shared |

**Two things were wrong, and are right since `b34504d`:**

- **herdr-core 0.1.23** (`hc`) wasn't recognised. detty said Ghostty 1.3.2-dev, certain, because
  herdr-core is built with Ghostty's engine, and that answers. The locality was unknown, which is
  right, with a local viewer, a remote one, both, and as a service of systemd.
- **LXTerminal, opened from a remote command channel,** inherited `SSH_CONNECTION`, and detty
  said remote (likely) for a window on the desktop.

Both were tried again on the same day with the code of `b34504d`, together with what the
changes could have broken. The computer had Ubuntu 24.04.5, and so had the virtual machine at
the other end of ssh.

| Path | detty says |
|---|---|
| GNOME Terminal 3.52.0 → herdr-core 0.1.23, with a local viewer, a remote one, both, and as a service of systemd | herdr-core, certain; who is attached and the locality unknown |
| GNOME Terminal → herdr-core → tmux 3.4 | tmux, then herdr-core, both certain; locality unknown |
| GNOME Terminal → herdr-core → ssh | Ghostty 1.3.2-dev, because only the engine's answer crosses ssh; remote |
| LXTerminal 0.4.0, opened from a remote command channel | VTE terminal 7600, without ssh; locality unknown |
| LXTerminal, opened on the desktop | the same |
| GNOME Terminal → ssh | VTE terminal; remote, certain |
| VS Code 1.151.1 → Remote-SSH 0.128.0 | VS Code; remote, certain |
| The same after closing the window and opening it again, when the server has left its ssh login | VS Code; remote, likely, by `SSH_CONNECTION` alone |

The last row is a limit that is still there: with such a kernel, only the variables tell that
it is WSL, so a program that doesn't get them, as with `sudo`, doesn't know it.

**Not covered:** nobody clicked on a link.

## Terminals

Each one directly and in tmux on the same machine, except on Windows itself, which has no
tmux.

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
| LXTerminal, known as a VTE terminal | Linux | 0.4.0 | 2026-12-25 | the VTE and Orca run, without tmux |
| Orca | Linux | 1.4.323 | 2026-12-25 | the VTE and Orca run |
| Apple Terminal | macOS | 2.15 | 2026-12-24 | nightly |
| Ghostty | macOS | 1.4.0 | 2026-12-25 | nightly |
| Ghostty | macOS | 1.3.2 | 2026-12-24 | by hand |
| iTerm2 | macOS | 3.7.10 | 2026-12-24 | nightly |
| WezTerm | macOS | 20240203 | 2026-12-24 | nightly |
| Windows Terminal | Windows | 1.23, 1.25 | 2026-12-25 | nightly |
| mintty (Git Bash) | Windows | 3.8.3 | 2026-12-25 | nightly, with and without ConPTY |
| Windows Terminal | Windows | 1.18, 1.25 | 2026-12-25 | the separate run |
| Windows Terminal | WSL2 | 1.25 | 2026-12-25 | the separate run |
| VS Code | Windows | 1.151.1 | 2026-12-25 | the separate run |
| VS Code, with Remote-SSH | Linux | 1.151.1 | 2026-12-25 | the VTE and Orca run, without tmux |
| Old console window | Windows | Server 2022 and 2025, Windows 11 | 2026-12-25 | nightly |
| Windows Terminal | WSL2 | 1.23 | 2026-12-24 | nightly |
| Old console window, without tmux | WSL2 | Windows Server 2025 | 2026-12-24 | nightly only |
| kitty | macOS | | **not tested** | GitHub's Macs have no OpenGL 3.3 |
| Contour, Hyper, JetBrains, Linux console, mlterm, Rio, st, Warp, Zed, other terminals built with VTE | | | **not tested** | |

## Systems

| System | Tested | How |
|---|---|---|
| macOS, Apple silicon | 2026-12-24/25 | every pull request; macOS 26.5 by a person |
| Ubuntu, x86-64 | 2026-12-24/25 | every pull request; 24.04 by a person |
| Alpine (musl) | 2026-12-24 | every pull request, in a container |
| Debian 11 with Rust 1.88 | 2026-12-24 | every pull request, in a container |
| WSL2 with Alpine 3.24 | 2026-12-24 | nightly, on GitHub's machines |
| WSL2 with Ubuntu 26.04 | 2026-12-25 | the separate run |
| WSL2 with a kernel that doesn't name Microsoft | 2026-12-25 | the VTE and Orca run, with Ubuntu 26.04 |
| WSL1 | **not tested** | |
| Kubernetes, Podman | **not tested** | |
| Windows Server 2022 and 2025, x86-64, without WSL | 2026-12-25 | nightly; 2025 also every pull request |
| Windows 11, arm64, without WSL | 2026-12-25 | nightly |
| Windows 11, x86-64, a virtual desktop | 2026-12-25 | the separate run |
| Windows 11, a physical computer that somebody uses | **not tested** | [the round](WINDOWS_ROUND.md) is ready for it |

## Multiplexers

| Multiplexer | Version | Tested | How |
|---|---|---|---|
| tmux: one client | 3.5a, 3.7c, 3.8a | 2026-12-24 | nightly |
| tmux: nobody attached, two clients, tmux in tmux | 3.7c | 2026-12-24 | by hand |
| tmux: one client, tmux in tmux, detached and attached again | 3.4 | 2026-12-24/25 | by a person |
| tmux in WSL2 | 3.6 | 2026-12-25 | the separate run |
| herdr and Zellij in WSL2, directly and after ssh | 0.9.5, 0.46.2 | 2026-12-25 | the separate run |
| tmux before 3.4 | | **not tested** | |
| Rex: its app here, and on another device at the same time | 1.0.2-preview.2 | 2026-12-24 | by hand |
| Rex: its app here, and `ssh localhost` in it | 1.0.3 snapshot 2524 | 2026-12-24/25 | by a person |
| Rex: a block on another machine | | **not tested** | |
| herdr, on either side of ssh | 0.9.5 | 2026-12-24/25 | by a person |
| herdr-core | 0.1.23 | 2026-12-25 | the VTE and Orca run, also with tmux 3.4 in it |
| Zellij, on either side of ssh | 0.46.2 | 2026-12-24/25 | by a person |
| GNU Screen, WezTerm's multiplexer, abduco, dtach | | **not tested** | |

## Connections

| Connection | Tested | How |
|---|---|---|
| ssh to the same machine, and through a reverse tunnel | 2026-12-24 | by hand, in containers |
| ssh to the same machine, and through a reverse tunnel | 2026-12-24/25 | by a person, on Ubuntu; without the tunnel also on macOS |
| ssh to the same machine, with Windows' own ssh server | 2026-12-25 | nightly; detty can't say yet where the screen is |
| ssh to a virtual machine with Ubuntu | 2026-12-24/25 | by a person |
| ssh from macOS to a virtual machine with Ubuntu | 2026-12-25 | the VTE and Orca run, from Rex and Apple Terminal |
| ssh from Windows to a virtual machine with Linux | 2026-12-25 | the separate run, from Windows Terminal, the old console and Git Bash |
| ssh to Windows from another computer | **not tested** | |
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
| Rex → ssh | 2026-12-25 |
| Orca → tmux | 2026-12-25 |
| GNOME Terminal → ssh → tmux | 2026-12-24/25 |
| GNOME Terminal → tmux → ssh → tmux | 2026-12-24/25 |
| Windows Terminal → ssh | 2026-12-25 |
| Windows Terminal → ssh → tmux | 2026-12-25 |
| Git Bash → ssh → tmux | 2026-12-25 |
| Ghostty → ssh | **not tested** |
| Ghostty → ssh → tmux | **not tested** |
| VS Code → ssh | 2026-12-25 |
| herdr-core → tmux | 2026-12-25 |
