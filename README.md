# detty

**detect tty**: where does this program run, what shows it, is the person's
screen on this machine, and what can their terminal do?

Every answer comes with its evidence and with how certain it is. Missing evidence
never means "local".

Early work, not released. macOS and Linux. This version looks at the environment,
the process tree and the operating system, and asks tmux and Rex who is attached. It
doesn't ask the terminal yet, and says "not asked" where that matters. The [design](docs/DESIGN.md) has the
plan.

## The command

```sh
cargo run              # everything it found, and why
cargo run -- --json
```

Host names and addresses are hidden, so the output can go into a bug report.
`--show-private` shows them. `--no-asking` doesn't start `tmux` or `rex`.

## The library

```rust
use detty::{Detector, Overall};

let report = Detector::new().detect();
let native_clipboard = report.locality.value() == Some(&Overall::Local);
for evidence in report.locality.evidence() {
    eprintln!("{}: {}", evidence.source, evidence.observation);
}
```

`detty::system::FakeSystem` describes a machine for tests.

## License

MIT
