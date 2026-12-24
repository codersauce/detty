# detty: design

detty ("detect tty") tells a program where it runs, what shows it, whether the
person looking at it is on this machine, and what their terminal can do. Every
answer comes with its evidence and with how certain it is.

The background is in [`research/`](research/): [terminals](research/terminals.md),
[local or remote](research/remote.md) and [Rex](research/rex.md).

Status on 2026-12-24: step 1 of the [order of work](#order-of-work) is built. The
rest is the plan.

## Three rules

1. **Missing evidence never means "local".** It means "unknown".
2. **Looking never changes anything.** Passive detection doesn't write to the
   terminal. No layer changes a setting of tmux, Rex or the terminal, or starts
   a server that isn't running.
3. **What the user types is theirs.** Every byte that isn't a reply to one of our
   questions goes back to the program, in order.

## How it looks in an editor

```rust
use detty::{Detector, Overall, Support};
use std::time::Duration;

let detector = Detector::new();

// Environment, process tree, and asking tmux or Rex. Writes nothing to the terminal.
let mut report = detector.detect();

// Questions to the terminal, before the event loop starts. One deadline for all.
let typed = detector.ask_terminal(&mut report, Duration::from_millis(100))?;
editor.handle_input(&typed); // whatever the user typed meanwhile

let clipboard = match report.locality.value() {
    Some(Overall::Local) => Clipboard::Native,
    _ => Clipboard::ThroughTheTerminal, // remote, mixed or unknown
};
let kitty_images = report.capabilities.kitty_graphics.value() == Some(&Support::Yes);

// Later, on focus, resize or resume:
if let Some(newer) = detector.detect_again(&report) {
    report = newer; // other people are looking now, or from somewhere else
}
```

An editor that already reads its own input feeds the probe instead:

```rust
let mut probe = detector.probe(&report);
tty.write_all(probe.questions())?;

// In the event loop, for as long as the probe wants bytes:
let typed = probe.feed(&bytes);
editor.handle_input(&typed);
if probe.is_complete() || deadline.has_passed() {
    editor.handle_input(&probe.finish(&mut report));
}
```

The names may still change until the first release.

## Facts: value, certainty, evidence

Every answer is a `Fact<T>`:

```rust
pub enum Answer<T> {
    Known { value: T, certainty: Certainty },
    Unknown { why: String },   // we looked, and can't say
    NotAsked { why: String },  // we didn't look: turned off, no terminal, not built
}

pub enum Certainty { Hint, Likely, Certain }
```

- **Certain:** the thing itself said so, or the kernel did: a reply from the
  terminal, the process table, tmux's list of clients. An explicit override is
  also certain, because the user decided.
- **Likely:** strong, with known ways to be wrong. `TERM=xterm-kitty` is one.
- **Hint:** could be old or inherited. Most environment variables.

The three are words instead of percentages because nobody could say what 70%
rests on.

"Unsupported" is a *known* answer: a capability is a `Fact<Support>`, and
`Support` is `Yes` or `No`. So unsupported, unknown and not asked can't be
mixed up, and the compiler makes the reader choose.

Each piece of `Evidence` says which layer it came from (`Source`), what was
observed, and whether it speaks for or against the answer.

**Deciding:** the most certain claim wins. If equally certain claims disagree,
the answer is unknown, and says that the signals disagree. Losing claims stay in
the evidence, marked as against.

## Layers

| # | Layer | Best certainty | Writes to the terminal |
|---|---|---|---|
| 1 | Overrides: `Detector` options, `DETTY_*` variables | Certain | no |
| 2 | Environment | Likely | no |
| 3 | Process tree and operating system | Certain | no |
| 4 | Asking tmux and Rex who is attached | Certain | no |
| 5 | Questions to the terminal | Certain | **yes** |
| 6 | Table of known quirks, per terminal and version | Likely | no |

Layer 4 starts a process (`tmux` or `rex`), so it can be turned off and has its
own short time limit. The quirks table corrects a reply that is known to
mislead: for example, WezTerm accepts the Kitty image query, but has no Unicode
placeholders.

## The chain

A program has one path outwards, until a multiplexer. From there, each attached
client has its own:

```text
program ── tmux 3.7 ─┬─ Ghostty 1.3                      local
                     └─ ssh from 192.0.2.7 ─ (unknown)   remote
```

```rust
pub struct Report {
    pub host: Host,                     // system, container, machine, name
    pub inside: Vec<Multiplexer>,       // innermost first, shared by all screens
    pub screens: Fact<Vec<Screen>>,     // one for each attached client
    pub locality: Fact<Overall>,        // Local, Remote or Mixed
    pub capabilities: Capabilities,     // what this program can use here
}

pub struct Screen {
    pub path: Vec<Layer>,               // from the multiplexer out to the terminal
    pub locality: Fact<Locality>,       // Local or Remote
    pub shares_files: Fact<bool>,
}

pub enum Layer { Multiplexer(Multiplexer), Connection(Connection), Terminal(Terminal) }
```

- **Without a multiplexer** there is exactly one screen.
- **Behind ssh** there can be another multiplexer with several clients. This end
  sees one connection, so it counts one screen. `TERM` crosses ssh and can at least
  hint at the multiplexer.
- **No client attached** is a known, empty list. A multiplexer that doesn't say
  who is attached (Zellij, screen, herdr) gives an unknown list.
- **Nested multiplexers:** each client of the inner one is followed to the next
  server, and that server is asked again, up to a fixed depth.

### Walking the process tree

The walk goes from a process to its parents and stops at the first ancestor that
says something:

| Found | Meaning |
|---|---|
| Multiplexer server | Stop. Its parents only say who *started* it. Ask it for clients, and walk from each client's process. |
| `sshd`, `mosh-server`, `tailscaled`, … | A connection. The screen is remote. |
| Terminal emulator | The screen is local, unless a remote-access server is further up: then it may be drawn elsewhere (X11 forwarding), so unknown. |
| Process 1, the edge of a container, an unreadable process | Unknown. |

**The environment stays below this.** A new terminal window opened from inside
tmux inherits `TMUX`, and panes keep `SSH_CONNECTION` from a login that ended
days ago. When the tree disagrees with a variable, the tree wins, and the
variable is listed as evidence against.

An ssh peer on the loopback address may be this machine or the end of a tunnel,
so that is unknown, not local.

### Two kinds of "remote"

- `locality`: is the terminal on another machine?
- `shares_files`: would a path written by this program open the same file for the
  terminal? This decides whether images can be sent as file names.

A container on a laptop doesn't share files, although the screen is on the same
desk. A network mount can share files across machines. VNC, RDP and browser
terminals can still show a "local" terminal somewhere else; detty says so in its
documentation instead of pretending to know.

### Hops

This end only sees its last peer. Earlier hops are listed as unknown, never left
out silently. A variable that travels along (`LC_…`, with one entry per hop)
could tell the whole path, but it needs cooperation on every machine, so it isn't
in the first version.

## Asking multiplexers

**tmux.** `list-panes -a` finds the sessions that contain `TMUX_PANE`, and
`list-clients` gives each client's process, terminal name, version
(`client_termtype`), features and cell size. tmux has already asked each terminal,
so no passthrough is needed. We call the executable of the running server, since
another version from `PATH` may not speak the same protocol, and fall back to
`PATH`. The answers for "current client" (`display-message -p`) are guesses when
several are attached, so we don't use them.

**Rex.** `rex client ls --json --autostart=false` for the session, and
`rex block inspect --json` with `rex whoami --json` to learn whether the block
sees the server's files. Rex has no local/remote flag. A `unix` peer is likely
local, because the socket could be forwarded. `tailscale` and `tcp` are likely
remote, because the same machine can also connect that way.

**Zellij, screen, herdr.** Recognised, but they don't tell who is attached.

**Cell size from a multiplexer** is only a hint: a detached tmux reports 16x32
pixels, its own default, through the kernel as if it had been measured.

## Questions to the terminal

- One write with all questions, and DA1 last. When DA1 answers, a silent question
  is unsupported or unknown depending on what its protocol defines. When the
  deadline passes first, everything still open is unknown.
- **The engine has no input, output or clock.** It gives the bytes to write and
  takes the bytes read. `ask_terminal` is a small loop around it.
- **Only awaited replies are taken out.** Everything else passes through in order,
  including incomplete sequences when the probe finishes. Pasted text is never
  searched for replies.
- **Late replies:** after the deadline, an application can keep feeding the probe
  so that a slow reply over ssh doesn't arrive as keystrokes.
- **Strict parser:** exact shapes, length limits, and only printable text kept
  from names and versions. Replies can be written by an attacker.
- Nothing is sent when `TERM` is `dumb` or missing, or when there is no terminal.
- Entering raw mode uses `TCSADRAIN`, never `TCSAFLUSH`, which discards what the
  user typed.
- **Through tmux** a second round can ask the outer terminal, only if the user has
  already set `allow-passthrough`. We never turn it on.
- **Shared memory** (Kitty `t=s`) proves that the terminal shares this machine's
  memory. It is off unless asked for, because it creates an object on the system.

First set of questions: XTVERSION, Kitty images, Kitty keyboard, cell size
(`CSI 16 t`), modes 2026 and 2031, colors, and DA1 (which also announces Sixel).

## Detecting again

A report is a snapshot. `detect_again(&report)` asks the multiplexer for its
clients, compares them with the report, and only detects everything again if
something changed. It returns `None` when nothing did, so it is cheap enough to
call often.

detty installs no signal handlers and starts no threads. The program calls it
when it gains focus, is resized or resumes, and with a slow timer if it cares
about a client that attaches with the same size. The program's own environment
never changes after it starts, so it is not read as news.

## Private data

Host names, addresses, user and device names are `Private<T>`: printing one,
also with `{:?}`, gives `<hidden>`, and `reveal()` gives the value. Evidence text
never contains them. The `detty` command hides them too, because people paste
its output into bug reports, and `--show-private` shows them.

## Testing

Detection reads the world through one trait, `System`: variables, processes,
files and commands. `FakeSystem` is public, so programs that use detty can test
their own decisions. The probe is tested with recorded replies: split at every
byte, reordered, late, missing, repeated, and mixed with keys and pastes. Names
and addresses in tests are invented; addresses come from the documentation ranges.

## What `red` needs

Read from its sources; nothing there was changed.

| Today | With detty |
|---|---|
| Images: about 15 variables, then a query that always waits its full 60 ms and discards keys typed meanwhile | `capabilities`, ends at DA1, gives the keys back |
| In tmux, *all* questions, also DA1, go through passthrough. With passthrough off nothing answers. | tmux answers for itself; passthrough only where it is on |
| Cell size falls back to 10×20 | Unknown stays visible; the editor chooses its own fallback |
| Clipboard: any `SSH_*` variable means remote, and tmux always means OSC 52 | `locality`, for the clients attached now |
| Keyboard: asks through crossterm, else guesses from `TERM` | `capabilities.keyboard` |

`red` can run detached, with frontends that attach. Detection therefore belongs in
the **frontend**, and the report must be plain data that can be sent to the
owner. Its only input reader is crossterm, which doesn't hand out raw bytes, so
`red` would ask before its event loop starts, or teach its own copy of crossterm
to feed the probe.

## Compared with qwertty

[qwertty](https://github.com/joshka/qwertty) (MIT or Apache-2.0; version 0.1.6
read on 2026-12-24) is the closest library, and a careful one. It has findings
with evidence, one query bundle that ends with DA1, input returned byte for byte,
a blocking and a Tokio version, and a good collection of recorded replies.

| | qwertty | detty |
|---|---|---|
| Purpose | Own the terminal session: input, output, restore | Answer questions; own nothing |
| Environment | yes | yes |
| Process tree, tmux and Rex clients | no | yes |
| Local or remote, per client | no | yes |
| Conflicting evidence | one source for each finding | all kept |
| Probe inside a foreign event loop | the matching engine is internal | public, the main interface |
| Unsupported | reported as unknown | its own answer |
| Detecting again | left to the caller | part of the interface |

**Would using or contributing to it be better?**

- For layer 5 alone, yes: its engine already does most of what we need. But it is
  not public, and it comes with a session type that wants to own the terminal,
  which an editor with crossterm can't give it.
- Layers 3 and 4 are the reason detty exists, and don't fit qwertty's purpose: a
  terminal library shouldn't have to read process tables and call `tmux`.

So: a separate library, with a small probe of its own. Two things are worth
raising with its author once detty is public, and both wait for the owner of this
project: making its matching engine public, so that detty could drop its own
probe, and sharing recorded replies, whose format we should stay close to.

Ideas taken, with thanks and without copying code: findings with evidence and
"unknown is not unsupported" (qwertty), rules with priorities and separate
entries for terminals and multiplexers (chafa), walking parent processes
(fastfetch), DA1 as the end marker (kitty), and quirks per terminal
(terminal-colorsaurus, ratatui-image).

## Dependencies

| Crate | Licence | Why |
|---|---|---|
| `libc` | MIT or Apache-2.0 | Process table on macOS, window size, terminal modes |
| `serde_json` | MIT or Apache-2.0 | `--json`, and reading Rex's answers |

Both are small and common. `unsafe` code stays in one module, `system`. The JSON
output is written by hand from the report, so renaming a Rust field can't change
the format by accident. It carries a `schema` number.

## Left out of the first version

- Windows. The types leave room for it.
- Asking Zellij, screen and herdr for clients: they don't offer it.
- Names of hops before the last one.
- utmp and systemd-logind as further signs of a login. The process tree already
  covers `sudo` and `su`, and both go stale behind a multiplexer.
- iTerm2's `ReportVariable` (asks the user for permission).
- Drawing, encoding images, or choosing for the program. detty says what is
  possible.
- `NO_COLOR` and `FORCE_COLOR`: they are wishes, not facts about the terminal.
- OSC 52 (clipboard) as a capability. `red` would use it, so it is first in line
  afterwards.

## Order of work

Each step is one pull request, and usable by itself.

1. **Passive part** (built): facts and evidence, host, environment, process tree,
   overrides, `FakeSystem`, the `detty` command with `--json`.
2. **Asking multiplexers:** tmux, then Rex, with nested servers and the walk from
   each client.
3. **Detecting again.**
4. **The probe engine** and its recorded replies, then `ask_terminal`.
5. **Quirks** and combining all layers into `capabilities`.
6. **Live tests on Linux:** tmux and screen on private sockets, inside CI.
7. **Trying it in `red`**, in its own repository, when its owner says so.

CI is one small Linux job. The macOS part is tested by hand until macOS jobs are
approved. The oldest supported Rust version is 1.88.
