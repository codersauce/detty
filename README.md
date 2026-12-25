# detty

**detect tty**: where does this program run, what shows it, is the person's
screen on this machine, and what can their terminal do?

- **Through multiplexers and ssh.** It asks tmux and [Rex](https://www.superlogical.com/rex)
  who is attached, and follows each client to its terminal, one answer per screen.
- **With evidence.** Every answer says how certain it is and why. Without evidence it
  says "unknown", never "local".
- **Without side effects.** It changes no settings, and gives back every key that was
  typed while it asked the terminal.

It runs on macOS, Linux and Windows. **On Windows it doesn't look at parent processes,
containers and virtual machines yet.** It says "not asked" about them, and about where the
screen is, except after an ssh login. In WSL it is a Linux program, and knows more. It is
young: see [what is tested](#what-is-tested).

## The command

```sh
cargo install detty
detty          # everything it found, and why
detty --json
```

Without Rust on Windows, there is a `detty.exe` to try: open the newest run of
[Real terminals](https://github.com/codersauce/detty/actions/workflows/terminals.yml) and
take `detty-windows`. That needs a GitHub login. The file is a build of that night, and not
part of the crate or of a release.

A part of the answer, for `ssh localhost` inside Rex:

```text
Screen 1
  connection            ssh (certain)
      + process tree: sshd-session is a parent of this program
  from                  <hidden> (likely)
      + environment: SSH_CONNECTION has the address
  multiplexer           Rex (likely)
      + process tree: rex is a parent of the ssh client
  terminal              Rex app (likely)
      + multiplexer: the app says so to the Rex server
  locality              local (likely)
      + process tree: the Rex app runs on this machine and is connected to the Rex server
      + process tree: an ssh client on this machine has the other end of the connection
```

Host names, device names and addresses are hidden. `--show-private` shows them. `--no-asking` asks neither tmux, Rex nor the terminal.

## The library

```rust,no_run
use std::time::Duration;

use detty::{Detector, Overall, Support};

let detector = Detector::new();
let mut report = detector.detect();

// Is everybody who looks at this program on this machine?
let local = report.locality.value() == Some(&Overall::Local);
for evidence in report.locality.evidence() {
    println!("{}: {}", evidence.source, evidence.observation);
}

// Ask the terminal, before anything else reads the input.
let asked = detector.ask_terminal(&mut report, Duration::from_millis(500));
let images = report.capabilities.kitty_graphics.value() == Some(&Support::Yes);
println!("local: {local}, images: {images}, typed meanwhile: {:?}", asked.typed);
```

- `detect_quickly` asks nobody and takes about a millisecond, for a quick start.
- `detect_again` returns a new report if somebody came or left. It keeps what the terminal
  answered, if that still holds.
- `Probe` asks the terminal for programs that read their input themselves.
- `system::FakeSystem` describes a machine for your tests.

[The design](docs/DESIGN.md) explains how it decides, and compares detty with
[qwertty](https://github.com/joshka/qwertty), the closest library.

## What is tested

All of it is tested with described machines and with recorded reports of real ones. Real
terminals on Linux, macOS and Windows (with WSL2) are opened every night.
[What was tested](https://github.com/codersauce/detty/blob/main/docs/TESTED.md) has
the versions and dates.

**Not tested yet:** mosh, WSL1, Kubernetes and GNU Screen, among others.

- What detty knows about terminals that can't be asked comes from their sources and
  documentation, not from trying them. Such answers are at most "likely".
- Many terminals can set the clipboard (OSC 52) but don't tell, so that is often
  unknown.
- Zellij, GNU Screen, herdr and herdr-core are recognised, but don't tell who is attached.
- A local terminal that is itself seen through VNC, a remote desktop or a browser
  counts as local.

## If it is wrong

Please [report it](https://github.com/codersauce/detty/issues/new?template=wrong-detection.yml)
with the output of `detty --json` and what is true instead.

Host names, device names and addresses are replaced by `<hidden>` in it. It still tells
your system, the names and versions of your terminal and multiplexer, how you are
connected, and the size of the window. Read it before you send it.

## Licence

[MIT](LICENSE). It needs Rust 1.88 or newer and two small crates: `serde_json`,
and `libc` or, on Windows, `windows-sys`.
