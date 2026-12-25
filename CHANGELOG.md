# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
versions follow [Semantic Versioning](https://semver.org/). Before 1.0, a new minor
version can change the interface.

## [Unreleased]

### Added

- `MultiplexerKind::HerdrCore`: herdr-core, with the command `hc`. Until now detty took it for
  Ghostty, because it is built with Ghostty's engine, which answers when the terminal is
  asked for its name. Who is attached is unknown, because herdr-core doesn't tell. At the other
  end of an ssh login, the version in that answer is a hint.
- `TerminalKind::Vte`: a terminal that is built with VTE, if nothing tells which one. detty
  knows it by `VTE_VERSION` and by its answer, also over ssh. GNOME Terminal and Xfce
  Terminal keep their own names. The version is that of VTE, as a number: 7600 is 0.76.0.
- `TerminalKind::Orca`, by `TERM_PROGRAM`, and that it shows links. Where its screen is stays
  unknown, because Orca can show its sessions on another machine.
- Rex at the other end of an ssh login is known by `TERM=xterm-rex`, without asking the
  terminal.
- WSL with a kernel that doesn't name Microsoft is known by the folder `/run/WSL`, also with
  `sudo`, or by `WSL_DISTRO_NAME` or `WSL_INTEROP`. So detty knows there, too, that Windows uses
  different paths.

### Fixed

- A terminal window that was opened from an ssh login inherits `SSH_CONNECTION`, and detty
  took it for remote if it didn't know the terminal. Now it is unknown if no ssh server is
  among the parents and there is a display on this machine.

## [0.2.0] - 2026-12-25

detty now runs on Windows, and doesn't take the Windows console for the terminal any more.

### Changed: what a program has to do

- `Reaction` and `CommandError` can get more variants. A `match` on them needs a `_` arm.
- `Reaction::Intercepted` is new: something between the program and the terminal kept the
  question or answered it itself. For most programs it means the same as `Silent`.
- `System::user_id` returns `Option<u32>`, because users on Windows have no number. Only
  programs that call it themselves have to change.
- The report from `Detector::detect_again` keeps what the terminal answered, if that still
  holds. A program that asked again for every new report can stop doing that, except in
  multiplexers other than tmux. In tmux, only the size of a cell is missing.
- `Asked::outstanding` can also have the new `Question::WindowSize`. Nothing has to change,
  except for a program that counts the questions.

### Added

- **Windows.** detty reads the variables, the window size and the host name, and asks the
  terminal through the console. It doesn't look at parent processes, containers and virtual
  machines there yet, and says "not asked" with the reason. So the locality is only known
  after an ssh login from another computer.
- `Report::nearest`: the multiplexer or terminal that gets what the program writes.
- `Asked::read_ends`: where a read ended in what was typed, which tells Esc and then a key
  from Alt with that key. Windows also keeps keys apart that were pressed before detty asked.
- `TerminalKind::WindowsConsole`: the old console of Windows, which doesn't tell its name.
  detty knows it by its answers, also from WSL and over ssh.
- 24-bit color is known for Windows Terminal and the old console, also from WSL.
- `Platform::Windows`, and `FakeSystem::windows` for tests.

### Fixed

- The known problem of 0.1: the console of Windows (ConPTY) can answer in place of the
  terminal, also over ssh. Its "no Sixel" counted as the terminal's, and the terminal's own
  replies, which come later, looked like typed text.

## [0.1.1] - 2026-12-25

### Fixed

- `ssh localhost` inside Rex 1.0.2 or older was "unknown" when macOS hides Rex's variables,
  because these versions list their blocks in another way.

### Known problem

- Over ssh from Windows, the console there (ConPTY) can answer in place of the terminal, and
  before it. detty then takes "no Sixel" from the console, and the terminal's own replies,
  which come later, look like typed text. This happens when Windows' own `ssh.exe` runs in a
  terminal that uses the ConPTY of Windows, such as Git Bash with ConPTY turned on. Windows
  Terminal 1.22 and newer answer themselves. 0.2.0 will fix it.

## [0.1.0] - 2026-12-24

The first version, for macOS and Linux.

### Added

- `Detector::detect` finds out where a program runs, which multiplexers and terminals
  show it, and whether each screen is local or remote. It asks tmux and Rex who is
  attached.
- `Detector::detect_quickly` does the same without asking anyone.
- `Detector::ask_terminal` asks the terminal for its name, images, keyboard protocol,
  cell size, 24-bit color and synchronized output. It gives back everything that was
  typed meanwhile. `Probe` is the same without input and output.
- The report says whether programs can set the clipboard (OSC 52) and show links
  (OSC 8), also through tmux.
- `Detector::detect_again` returns a new report if somebody came or left.
- Every answer has its certainty and evidence. Unknown, unsupported, not in time and
  not asked are different answers.
- Host names and addresses are hidden unless they are asked for.
- `system::FakeSystem` describes a machine for tests.
- The `detty` command, with `--json` for programs and for bug reports.

### Not in this version

- Windows. detty doesn't compile there yet.

[0.2.0]: https://github.com/codersauce/detty/releases/tag/v0.2.0
[0.1.1]: https://github.com/codersauce/detty/releases/tag/v0.1.1
[0.1.0]: https://github.com/codersauce/detty/releases/tag/v0.1.0
