# detty: design

detty ("detect tty") tells a program where it runs, what shows it, whether the
person looking at it is on this machine, and what their terminal can do. Every
answer comes with its evidence and with how certain it is.

The background is in [`research/`](research/): [terminals](research/terminals.md),
[local or remote](research/remote.md) and [Rex](research/rex.md).

Status on 2026-12-24: all steps but the 5th of the [order of work](#order-of-work) are
built. The rest is the plan.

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
let typed = detector.ask_terminal(&mut report, Duration::from_millis(500)).typed;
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
let mut probe = Probe::new(&report);
tty.write_all(&probe.questions())?;

// In the event loop, for as long as the probe wants bytes:
let typed = probe.feed(&bytes);
editor.handle_input(&typed);
if probe.is_complete() || deadline.has_passed() {
    editor.handle_input(&probe.finish(&mut report).typed);
}
```

The names may still change before 1.0.

## Facts: value, certainty, evidence

Every answer is a `Fact<T>`:

```rust
pub enum Answer<T> {
    Known { value: T, certainty: Certainty },
    Unknown { why: String },   // we looked, and can't say
    NotInTime { why: String }, // we asked, but it took too long: worth asking again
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
own short time limit. The table of known terminals corrects a reply that is known to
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
  who is attached (Zellij, screen, herdr, herdr-core) gives an unknown list.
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

If the walk reaches process 1 and finds nothing, `SSH_CONNECTION` still means remote
(likely): the server of VS Code, for one, leaves the login that started it. With a display
on this machine (`DISPLAY`, `WAYLAND_DISPLAY`) it is rather a window of a terminal that detty
doesn't know, opened from an ssh login. Then the variable doesn't count, and the answer is
unknown.

An ssh login whose two ends have the same address comes from this machine, or
through a tunnel that ends here. `SSH_CONNECTION` has the port of the other end, so
detty looks for the process with that socket, and goes on from its parents if it is
a direct ssh client: detty, sshd, ssh, Rex, Rex app. An `ssh` process alone proves
nothing, because the client that holds a reverse tunnel (`ssh -R`) has such a socket
too, while the person is elsewhere. A tunnel gives itself away: it has a second TCP
connection, or a child process (`ProxyCommand`), or no terminal above it when it
runs in the background. In all these cases, for other programs, and for sockets that
can't be read, the answer stays unknown and says why. It is never more than "likely",
because ssh clients in different terminals can share a connection (`ControlMaster`).
In a container on the same computer the addresses differ, so this doesn't apply.

### Two kinds of "remote"

- `locality`: is the terminal on another machine?
- `shares_files`: would a path written by this program open the same file for the
  terminal? This decides whether images can be sent as file names.

A container on a laptop doesn't share files, although the screen is on the same
desk. A network mount can share files across machines. VNC, RDP and browser
terminals can still show a "local" terminal somewhere else; detty says so in its
documentation instead of pretending to know. A terminal that runs inside the same container does share them, but that is rare, and
a wrong "no" costs less than a wrong "yes".

### Hops

This end only sees its last peer. Earlier hops are listed as unknown, never left
out silently. A variable that travels along (`LC_…`, with one entry per hop)
could tell the whole path, but it needs cooperation on every machine, so it isn't
in the first version.

## Asking multiplexers

All commands of one program share one time limit, one second by default and five for
the `detty` command. A tmux or Rex that hangs costs that once, however many clients
there are. The answer is then "not in time", which is not "unknown": it can change.

detty itself needs about a millisecond, or some more to find such an ssh client. The
rest is starting `rex`, about 50 to 70 ms each on a busy Mac, so its three commands
run at the same time. `detect_quickly()` asks nobody: an editor starts with that,
and gets the full report from a thread.

**tmux.** One command lists all panes and clients. The pane is found through its
first process, which is among our parents; `TMUX_PANE` is only used when the
parents can't be seen. Each client is a process, so the walk goes on from there,
and tmux also tells what the terminal called itself (`client_termtype`). No
passthrough is needed. Details that matter:

- We call the executable of the running server, since another version from `PATH`
  may not speak the same protocol, and fall back to `PATH`.
- `TMUX` is often missing: people nest with `TMUX= tmux attach`, and `sudo` removes
  it. Then the socket comes from the command line of the server. macOS hides the
  environment of system programs such as `/bin/zsh`, so asking the parents for
  their variables isn't enough.
- The answer has the server's process ID, and another server's answer is refused.
- A client without a terminal is a script, not a screen.
- The process with the client's ID must really be tmux. In a container, the same ID
  can belong to something else.
- The answers for the "current client" (`display-message -p`) are guesses when
  several are attached, so we don't use them.

**Rex.** When the server and block are known, detty asks for the block, the
clients of its session, and the server. Every call uses `--autostart=false`.

After loopback SSH, macOS can hide `REX_SERVER` and `REX_BLOCK` on the
client side. If either is missing, detty verifies that a local Unix socket
leads to the Rex process in the ancestry. It looks for exactly one local
terminal block whose child is the next process down that chain, often
`login`. This identifies the block. Its viewers still determine locality.
An incomplete or ambiguous search gives no answer. The search shares the
Rex time limit and stops above 32 sessions or 128 terminal blocks.

- One app can have two connections with the same process, and only one describes
  itself. They count once.
- Clients of kind `cli` or `agent`, tagged Tailscale devices, and clients that lost
  their connection aren't screens.
- Rex has no local/remote flag. For a client on a socket, its process decides: the
  Rex app on this machine is local, an ssh server that forwards the socket is
  remote. Over the network it is likely remote, since the same machine can come that
  way too.
- `host_id` says whether the block belongs to the server's machine *and account*.
  If it doesn't, files aren't shared, and we can't conclude anything about the
  screen from how it reached the server: unknown.

**Zellij, screen, herdr, herdr-core.** Recognised, but they don't tell who is attached.

herdr-core (`hc`) also hides behind another name: it is built with Ghostty's engine, so it
answers `ghostty 1.3.2-dev` and sets `TERM_PROGRAM=ghostty`. Its process or `HC_TERMINAL_ID`
tells, and then the answer doesn't name the terminal.

At the other end of an ssh login neither can be seen, but the version in the answer is a hint.
herdr-core takes it from
[the source of the engine](https://github.com/herdrdev/herdr-core/blob/b7a5ad1/crates/ghostty-vt/build.rs),
where it ends in `-dev`. Ghostty itself is a release without that, or
[adds its commit](https://github.com/ghostty-org/ghostty/blob/main/src/build/Config.zig):
`1.3.2-main+e3ebb1d1b`, or `1.3.2-dev+0000000` without git. If herdr-core ever uses the engine
of a release, it looks like Ghostty again.

**Cell size from a multiplexer** is only a hint. tmux uses 16x32 pixels when no terminal
has told it a size ([source](https://github.com/tmux/tmux/blob/3.7c/window.c#L419)), and
passes that on through the kernel and in its own answer, as if it had been measured. So
16x32 in tmux means unknown, also for the size of the window in pixels.

## Questions to the terminal

- One write with all questions, and DA1 last. Terminals answer in order, so the
  reply to DA1 ends the wait. It only takes the whole limit if the terminal is
  silent. Research names one possible exception, Alacritty: a reply that comes after
  DA1 would be missed and look like typed text. Alacritty 0.15 answered in order when
  we tried it.
- **Four reactions:** confirmed, refused (both certain), silent although it answered
  later questions ("no", likely), and outstanding ("not in time"). Silence about
  synchronized output is "unknown": newer versions of
  [Konsole](https://github.com/KDE/konsole/blob/master/src/Vt102Emulation.cpp) can do
  it, and don't answer.
- **The engine has no input, output or clock** (`Probe`). `ask_terminal` is a small
  loop around it, and the way for programs like `red`.
- **Only exact replies to our questions are taken out.** Everything else passes
  through in order, including incomplete sequences at the end. Pasted text is never
  searched for replies. A second reply to the same question is removed, and the
  first counts.
- **Late replies:** `Asked::outstanding` lists what can still arrive.
- **Failures cost no typed byte:** `Asked::failure` stands next to `Asked::typed`,
  and doesn't replace it.
- **Strict parser:** exact shapes, length limits, and only printable text kept from
  names and versions. Replies can be written by an attacker. But strict about what
  real terminals send: kitty ends DA1 with an empty number (`?62;c`).
- **A multiplexer answers for itself.** tmux says that it draws Sixel whenever it was
  built with it, so that is only a hint there. Rex answers even while nobody is
  attached.
- 24-bit color is asked with XTGETTCAP (`RGB`, `Tc`). Only "yes" counts.
- Nothing is sent when `TERM` is `dumb` or missing, without a terminal, from the
  background, or to Apple Terminal and the Linux console, which may show some of the
  questions as text (to be checked live).
- Line editing and echo are turned off with `TCSADRAIN`, never `TCSAFLUSH`, which
  discards what the user typed, and put back afterwards. Already raw stays raw.
  Ctrl+C still works, but a program that dies from it meanwhile can't put them back.
- `select`, not `poll`: macOS doesn't support `poll` on `/dev/tty`.
- **The clipboard** (OSC 52) is number 52 in the reply to DA1, for example from
  Ghostty, foot and tmux. Its absence says nothing, so that is unknown.
- **Shared memory** (Kitty `t=s`, not built yet) proves that the terminal shares this
  machine's memory. It will be off unless asked for, because it creates an object on
  the system.

Colors of the theme and mode 2031 aren't asked yet.

### Known terminals

Some things can't be asked, and some answers mislead. Then a small table helps
(`src/quirks.rs`), never with more than "likely". The terminal's own answer counts
more, and a terminal that isn't in the table is unknown.

| What | Entries | Source, read on 2026-12-24 |
|---|---|---|
| Unicode placeholders: yes | kitty from 0.28, Ghostty | [kitty](https://sw.kovidgoyal.net/kitty/graphics-protocol/), [Ghostty](https://github.com/ghostty-org/ghostty/blob/main/src/terminal/kitty/graphics_unicode.zig) |
| Unicode placeholders: no, although Kitty images are accepted | WezTerm, Konsole, contour, iTerm2, Zellij | [ratatui-image](https://github.com/ratatui/ratatui-image/blob/master/src/picker.rs) |
| iTerm2 images: yes | iTerm2, WezTerm, mintty | [iTerm2](https://iterm2.com/documentation-images.html), [WezTerm](https://wezterm.org/imgcat.html), [mintty](https://github.com/mintty/mintty/wiki/CtrlSeqs) |
| Links: yes | Alacritty, foot, Ghostty, GNOME Terminal, Hyper, iTerm2, kitty, mintty, Orca, Rio, VS Code, WezTerm, Windows Terminal, Xfce Terminal | [OSC 8 adoption](https://github.com/Alhadis/OSC8-Adoption), [tmux](https://github.com/tmux/tmux/blob/master/tty-features.c) for Rio, and [Orca](https://github.com/stablyai/orca/blob/HEAD/docs/site/content/docs/terminal.mdx) |
| Built with VTE, and says only that when asked | GNOME Terminal, Xfce Terminal | [VTE](https://github.com/GNOME/vte/blob/master/src/vteseq.cc) |
| The cell size can be in points | iTerm2 | [ratatui-image](https://github.com/ratatui/ratatui-image/blob/master/src/picker.rs) |

**VTE** is an engine, and not a terminal. Its name (`VTE(7600)`, `VTE_VERSION`) is the answer
only if nothing names a terminal that is built with it. It never disputes such a name, and
its version isn't the version of that terminal. Links are unknown for it, because each
terminal has to turn them on.

**Orca** is known only by `TERM_PROGRAM`, and not among the parents: it can show its sessions
on another machine, so its process doesn't tell where the screen is. The screen reader of
GNOME is called `orca`, too.

VS Code draws images only after the user turns it on, and Konsole shows links only
then, so they aren't in those rows.

**Placeholders can be asked for since kitty 0.50** (November 2026), with a feature
query (`a=q,e=T,U=1`). Older terminals answer it like a normal query or not at all,
and then the table decides.

### Images through tmux

tmux answers the image questions for itself, so `kitty_graphics` is about sequences
that aren't wrapped. A program can wrap Kitty and iTerm2 images for the terminal
around tmux: `ESC P tmux;`, the sequence with every `ESC` doubled, then `ESC \`.
Sixel isn't wrapped, since tmux handles it. This only works with `allow-passthrough`,
which tmux tells for the pane, together with its clients. We never turn it on.
`kitty_through_tmux` is yes if it is on and every attached terminal has
placeholders, because all of them get the same bytes.

The terminal around tmux isn't asked: with several clients all of them would answer,
and tmux keeps the reply to DA1, so nothing would mark the end.

### Clipboard and links through tmux

By default (`set-clipboard external`), tmux ignores OSC 52 from programs: only tmux
itself sets the clipboard. With `on` it accepts them and passes them on. detty reads
the option in the same call as the clients, so the default is a certain "no".

tmux sends links only to terminals that it knows to have them, and tells that list
for each client (`client_termfeatures`). That can be less than the terminal can do:
tmux 3.7c sends no links to Ghostty, which shows them. With another multiplexer around
tmux, both are unknown, because that one decides too.

## Detecting again

A report is a snapshot. `detect_again(&report)` looks again, and returns a new report
only if somebody came or left, or if the multiplexer passes on sequences in another
way. The order of the clients doesn't matter, and neither do the terminal's own
answers. Not in time isn't news: then the old report stays.

It costs as much as the first time, about 80 ms in Rex, nearly all of it for starting
`rex`. Comparing the list of clients first would need the same call. So an event loop
calls it from a thread.

**The terminal's answers move on to the new report** if they are still true: the report
keeps the replies, and the new one weighs them again with what it found itself.

| Nearest layer | Kept |
|---|---|
| a terminal | everything: the program can't move to another one |
| tmux | everything but the size of a cell, which depends on who is attached |
| another multiplexer | nothing: it can hand on the answer of whoever was attached |

So a program can ask the terminal about a quick report, before it draws, and get the full
report from `detect_again` in a thread. A round that broke off doesn't replace a full one.

detty installs no signal handlers and starts no threads of its own. The program calls
it when it gains focus, is resized or resumes, and with a slow timer if it cares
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

## What an editor needs

[red](https://github.com/codersauce/red) is the first program that will use detty.
Read from its sources on 2026-12-24:

| Today | With detty |
|---|---|
| Images: about 15 variables, then a query that always waits its full 60 ms and discards keys typed meanwhile | `capabilities`, ends at DA1, gives the keys back |
| In tmux, *all* questions, also DA1, go through passthrough. With passthrough off nothing answers. | tmux answers for itself; passthrough only where it is on |
| Cell size falls back to 10×20 | Unknown stays visible; the editor chooses its own fallback |
| Clipboard: any `SSH_*` variable means remote, and tmux always means OSC 52 | `locality`, for the clients attached now, and `capabilities.clipboard`: by default, tmux ignores OSC 52 |
| Keyboard: asks through crossterm, else guesses from `TERM` | `capabilities.kitty_keyboard` |

`red` can run detached, with frontends that attach. Detection therefore belongs in
the **frontend**, and the report must be plain data that can be sent to the
owner. Its only input reader is crossterm, which doesn't hand out raw bytes, so
`red` would ask before its event loop starts, or teach its own copy of crossterm
to feed the probe.

What its support for images needs, most important first:

1. Kitty images, answered by the terminal. Confirmed, refused and no answer must be
   three different results, because `red` uses the environment only after no answer.
2. Cell size in pixels, once at the start.
3. Inside tmux: whether passthrough works, and which sequences need wrapping.
4. Unicode placeholders, separate from Kitty images.
5. Sixel. 6. iTerm2 images.

And about the call itself:

- One answer for "here" is enough. One blocking call after raw mode is on and before
  crossterm reads. Feeding from an event loop must stay optional.
- It returns when the last expected reply is in, with a limit the caller sets.
- Typed bytes come back raw and in order, also an incomplete sequence at the end.
- After it returns, either no reply can arrive any more, or the result says that one
  is still outstanding. crossterm would show a late one as typed text.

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

So: a separate library, with a small probe of its own. Two things could bring them
closer: a public matching engine in qwertty, so that detty could drop its own probe,
and shared recorded replies, for which detty should stay close to its format.

Ideas taken, with thanks and without copying code: findings with evidence and
"unknown is not unsupported" (qwertty), rules with priorities and separate
entries for terminals and multiplexers (chafa), walking parent processes
(fastfetch), DA1 as the end marker (kitty), and quirks per terminal
(terminal-colorsaurus, ratatui-image).

## Dependencies

| Crate | Licence | Why |
|---|---|---|
| `libc`, not on Windows | MIT or Apache-2.0 | Process table on macOS, window size, terminal modes |
| `windows-sys`, only on Windows | MIT or Apache-2.0 | Window size, host name, and the modes and keys of the console |
| `serde_json` | MIT or Apache-2.0 | `--json`, and reading Rex's answers |

All are common, and small with the few features that detty takes from `windows-sys`. `unsafe` code stays in one module, `system`. The JSON
output is written by hand from the report, so renaming a Rust field can't change
the format by accident. It carries a `schema` number and the version of detty.

## Left out of the first version

- Windows. See [the plan](#windows).
- Asking Zellij, screen, herdr and herdr-core for clients: they don't offer it.
- Names of hops before the last one.
- utmp and systemd-logind as further signs of a login. The process tree already
  covers `sudo` and `su`, and both go stale behind a multiplexer.
- iTerm2's `ReportVariable` (asks the user for permission).
- Drawing, encoding images, or choosing for the program. detty says what is
  possible.
- `NO_COLOR` and `FORCE_COLOR`: they are wishes, not facts about the terminal.

## Windows

For 0.2.0, in two steps: first it compiles and is honest about what it doesn't know, then
it asks the terminal through the console. What each method of `System` does:

| Method | On Windows in 0.2.0 |
|---|---|
| `platform`, `variable`, `process_id` | as everywhere |
| `read_file`, `read_link`, `path_exists` | as everywhere; nothing uses them there yet |
| `run` | the same, but another thread reads, because a pipe has no time limit here. A program without a console doesn't show one for a moment |
| `window_size` | `GetConsoleScreenBufferInfo` of the output, the error output, or the console of the input. No pixels: ConPTY can make up a font size |
| `host_name` | `GetComputerNameExW` |
| `user_id` | nothing. Users have a security identifier (SID), not a number |
| `process`, `process_variable`, `process_arguments`, `own_processes` | nothing. The answers that need them say "not asked" |
| `tcp_connections` | nothing, as above |
| `kernel_reports_virtual_machine` | nothing. "Not asked", as for containers |

So variables decide alone: `SSH_CONNECTION` means remote (likely), and without it the
place of the screen is "not asked". `WT_SESSION` is a hint for Windows Terminal, but a
program that is started from it in another window has the variable, too.

**The user.** `user_id` is only used for tmux's folder, `tmux-1000`, so it has no meaning
on Windows. When detty lists the processes of the user there, the comparison of SIDs
belongs inside `own_processes`, and no new public type is needed.

**The console sits between the program and the terminal** (ConPTY), also over Windows' own
ssh server. A test program that is itself the terminal, once silent and once with marked
answers, showed on 2026-12-25 who answers. It ran on GitHub's machines with Windows Server
2022 and 2025 and Windows 11:

| Question | Windows' own ConPTY |
|---|---|
| Name, Kitty keyboard, size of a cell, size of the window in pixels | the terminal answers |
| Features (DA1) | **ConPTY answers itself, before the terminal's replies arrive** |
| Synchronized output | ConPTY says "not recognized"; on Server 2022 the terminal answers |
| Kitty images, placeholders, 24-bit color (XTGETTCAP) | dropped, nobody answers |

So DA1 can't be the end there, and its list isn't the terminal's. It shows who spoke:

| DA1 list | Who |
|---|---|
| starts with `61;6;7` | ConPTY, also that of Windows Terminal 1.21 |
| `1;0` | Windows 10 and Server 2022, as ConPTY and as a window |
| `61;1;6;…` | the old console as a window: it is the terminal, and this is how detty names it |
| `61;4;6;7;14;…` | Windows Terminal 1.22 and 1.23, for itself and in order |

- After a list of ConPTY, the round ends with the size of the window in pixels, which is
  asked last before DA1. A terminal that doesn't know it costs the whole limit.
- ConPTY drops Kitty and Sixel images, so they are "no" behind it. It passes on images of
  iTerm2, links, the clipboard and 24-bit color.
- An image of iTerm2 gets through ConPTY, but not always to the right place. In Git Bash, red
  drew one at the right edge, and the screen scrolled (seen once, on 2026-12-25). Probably
  ConPTY passes the image on at once, and moves the cursor later. A program that uses the
  whole screen shouldn't rely on it there.
- The replies can cross an ssh connection, so this counts on every system.
- A console that is a window has a font with a width, and ConPTY has one without. This
  tells the two meanings of `1;0` apart, but only on Windows itself.
- **Git Bash without ConPTY** (`MSYS=disable_pcon`) gives pipes to a program, and a hidden
  console that answers all by itself. So the console is only asked if the input or the
  output leads to it.
- Replies and keys come as key events (`ReadConsoleInputW`). Reading text would block when
  only the mouse has moved. What isn't a key, such as a new window size, is put back.
- Keys that were pressed before detty asks are still in the queue as keys, and not as
  sequences. detty translates them into what a terminal would send (`system/keys.rs`): an
  arrow into `ESC [ A`, Alt with x into `ESC x`. The console marks text that is already
  translated with the key code 0. Each key counts as a read of its own.
- `TERM` is missing on Windows, which doesn't mean "dumb" there. Whether the console takes
  `ENABLE_VIRTUAL_TERMINAL_PROCESSING` decides.

The program is in the branch `windows-answers`.

**Not in 0.2.0:** parent processes, TCP connections, and Windows Terminal as the default
terminal, where the shell isn't its child. A parent's ID can belong to a newer process, so
the times when both started have to be compared.

## Order of work

Each step is one pull request, and usable by itself.

1. **Passive part** (built): facts and evidence, host, environment, process tree,
   overrides, `FakeSystem`, the `detty` command with `--json`.
2. **Asking multiplexers** (built): tmux and Rex, inside each other too.
3. **The probe engine** and `ask_terminal` (built).
4. **Known terminals** and images through tmux (built).
5. **Trying it in `red`.**
6. **Detecting again** (built). `red` allows one client at a time and asks once per
   attach, so it doesn't need it yet.
7. **Live tests on Linux** (built): tmux on private sockets, and ssh in a container,
   in CI.

**What red found when it tried detty.** With detty it lost none of 59 keys that were typed
while it asked; before, it lost 7 to 12. Of what it lacked, 0.2.0 has the answers in a newer
report (`detect_again`), the nearest layer (`Report::nearest`), the ends of reads
(`Asked::read_ends`) and Windows. Still open, and possible without breaking anybody:

- iTerm2 images in VS Code. They are off by default there
  (`terminal.integrated.enableImages`), so the name isn't enough. The same addon draws
  Kitty, Sixel and iTerm2 images, so a "yes" to one of the first two tells about the
  third. To be tried live before.
- Filtering late replies after the limit. red reads its keys through crossterm, which
  doesn't hand out bytes, so a filter wouldn't help it.

CI tests Linux, macOS, Alpine (musl), and Debian 11 with the oldest supported Rust
version, 1.88.

## Checking a change

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
python3 scripts/live_tmux.py target/debug/detty   # a real tmux on private sockets
docker run --rm -v "$PWD":/src:ro -v "$TARGET":/target -w /src \
    -e CARGO_TARGET_DIR=/target rust:1.99 sh -c 'cargo test && cargo build'
docker build -t detty-ssh-test scripts/live_ssh   # a real sshd, only in a container
docker run --rm --init -v "$TARGET/debug/detty":/detty:ro \
    -v "$PWD/scripts/live_ssh.sh":/live.sh:ro detty-ssh-test bash /live.sh
docker build -t detty-terminals scripts/live_terminals   # eight real terminals, too
docker run --rm --init --cpus 4 --shm-size 256m -v "$TARGET/debug/detty":/detty:ro \
    -v "$PWD/scripts":/scripts:ro detty-terminals bash /scripts/live_terminals.sh
```

`$TARGET` is any folder for the Linux build.

**Every night** `.github/workflows/terminals.yml` does this, and the same with real
terminals on macOS and Windows, with and without WSL, and over Windows' own ssh server. It
can be started by hand, too. It isn't part of pull requests, because windows of real programs sometimes fail for their own reasons.
`scripts/check_reports.py` has the right answers. A terminal that didn't start is "not
tested", and that fails, too. The reports of each run are its artifacts.

**Recorded cases.** `tests/recorded` has reports from real machines, which every pull
request plays back without the machine. For a new one, copy a file there and fill in
what the report shows: the variables, the processes from this program up, the files, the
answers of the multiplexer, the terminal's raw replies, and the right answers, which can
differ from what detty said. Replace names, addresses and IDs with invented ones.

Invented machines accept what we imagine. The live runs found what we didn't: made-up
cell sizes, renamed client processes, missing variables, and an option of `rex` in
the wrong place. So each step gets a live run before it is merged, and what it finds
becomes a test. Not tried live yet: ssh from another computer, a block on another
machine's Rex server.
