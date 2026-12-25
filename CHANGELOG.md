# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
versions follow [Semantic Versioning](https://semver.org/). Before 1.0, a new minor
version can change the interface.

## Unreleased

### Added

- detty runs on Windows. It reads the variables, the window size and the host name, and
  asks the terminal through the console. Parent processes, containers and virtual machines
  are "not asked" yet, each with its reason.
- `Question::WindowSize`, and `Reaction::Intercepted` for questions that something between
  the program and the terminal kept or answered itself.
- `TerminalKind::WindowsConsole`: the old console of Windows, which doesn't tell its name.
  detty knows it by its answers, also from WSL and over ssh.
- 24-bit color is known for Windows Terminal and the old console, also from WSL.
- `Asked::read_ends`: where a read ended in what was typed, which tells Esc and then a key
  from Alt with that key.
- `Report::nearest`: the multiplexer or terminal that gets what the program writes.
- `Platform::Windows` and `FakeSystem::windows`.

### Changed

- `System::user_id` returns an `Option`, because users on Windows have no number.
- `Reaction` and `CommandError` can get more variants, so a `match` needs a `_` arm.
- The report from `Detector::detect_again` keeps what the terminal answered, if that still
  holds. Until now a program had to ask again.

### Fixed

- The console of Windows (ConPTY) can answer in place of the terminal, also over ssh. Its
  "no Sixel" counted as the terminal's, and the terminal's own replies, which come later,
  looked like typed text.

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

[0.1.1]: https://github.com/codersauce/detty/releases/tag/v0.1.1
[0.1.0]: https://github.com/codersauce/detty/releases/tag/v0.1.0
