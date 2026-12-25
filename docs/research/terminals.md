# How terminals are detected today

Reviewed on 2026-12-24, before detty was written, by reading sources ([the design](../DESIGN.md) says what came of it); none of these tools were run for this report. "Inference" marks reasoning, "unconfirmed" marks gaps. Links go to branch heads, so details may drift.

## 1. Techniques and failures

**End marker**
- Send the queries, then DA1. If DA1 arrives first, the feature is absent ([kitty](https://sw.kovidgoyal.net/kitty/graphics-protocol/)). A deadline is still needed for ssh latency or terminals without DA1 ([colorsaurus](https://github.com/tautropfli/terminal-colorsaurus/blob/main/doc/feature-detection.md)).
- Ordering can break. GNU Screen forwards OSC 11 but answers DA1 itself ([quirks.rs](https://github.com/tautropfli/terminal-colorsaurus/blob/main/crates/terminal-colorsaurus/src/quirks.rs)). timg reports Alacritty answering OSC 11 out of order with DSR 5 ([timg](https://github.com/hzeller/timg/blob/main/src/term-query.cc)).

**Identity**
- XTVERSION is the strongest signal, but it names the innermost layer: tmux answers `tmux <version>` ([input.c](https://github.com/tmux/tmux/blob/master/input.c)).
- notcurses adds DA3 (VTE, foot), DA2 (Alacritty's version) and XTGETTCAP `TN` (kitty, mlterm) ([TERMINALS.md](https://github.com/dankamongmen/notcurses/blob/master/TERMINALS.md)).
- DA2/DA3 are weak: Windows Terminal returns fixed `>0;10;1` and zeros ([source](https://github.com/microsoft/terminal/blob/main/src/terminal/adapter/adaptDispatch.cpp)).
- mosh answers DA1 as `?62c` and DA2 as `>1;10;0` ([source](https://github.com/mobile-shell/mosh/blob/master/src/terminal/terminalfunctions.cc)). That is a hint, not proof.

**Features**
- DECRQM works for any private mode; values 0 and 4 mean unsupported ([2026](https://github.com/contour-terminal/vt-extensions/blob/master/synchronized-output.md), [2048](https://gist.github.com/rockorager/e695fb2924d36b2bcf1fff4a3704bd83)). tmux master answers for 2026 and 2031 itself, and replies 0 to modes it doesn't know ([input.c](https://github.com/tmux/tmux/blob/master/input.c)).
- Keyboard: `CSI ? u`, then DA1 ([kitty](https://sw.kovidgoyal.net/kitty/keyboard-protocol/)).
- A kitty graphics "OK" is not enough. ratatui-image rejects it for WezTerm, Konsole, iTerm2, contour and Zellij, which lack Unicode placeholders ([picker.rs](https://github.com/ratatui/ratatui-image/blob/master/src/picker.rs)).
- iTerm2 may answer `CSI 16 t` in points, not pixels (same file). xterm can disable window operations ([ctlseqs](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html)).

**Environment**
- tmux sets `TERM_PROGRAM=tmux` and `COLORTERM=truecolor` in panes ([environ.c](https://github.com/tmux/tmux/blob/master/environ.c)), so `COLORTERM` there says nothing about the outer terminal.
- On attach, tmux refreshes only listed variables, including `SSH_CONNECTION` but not `SSH_TTY` ([options-table.c](https://github.com/tmux/tmux/blob/master/options-table.c)). Running processes keep their old values (inference).
- sudo resets the environment by default ([sudoers](https://www.sudo.ws/docs/man/sudoers.man/)).

**Outer terminal through tmux**
- tmux probes each client itself and stores its XTVERSION as `client_termtype` ([tty-keys.c](https://github.com/tmux/tmux/blob/master/tty-keys.c)). `client_termname`, `client_termfeatures`, `client_pid`, `client_tty` and cell size are also exposed ([tmux.1](https://github.com/tmux/tmux/blob/master/tmux.1)).
- Prefer this to passthrough: it changes no settings. Use `list-clients`; with several clients, `display-message -p` only guesses the current one.
- `allow-passthrough` is `on` (visible panes only), `all` or `off` (tmux.1). yazi and ratatui-image both switch it on for the pane; a library should not do so silently.

**Re-attachment**
- Useful tmux hooks: `client-attached`, `client-session-changed`, `client-focus-in` (tmux.1).
- Proposal (untested): on SIGWINCH, focus-in, SIGCONT or mode 2031 events, cheaply compare the client list, and re-probe only if it changed. SIGWINCH alone misses a same-size re-attach (inference).

**Safety**
- Replies can carry attacker-influenced text; see the "echoback" CVEs ([dgl.cx](https://dgl.cx/term)). Use a strict parser, length caps and no raw display.
- Typed keys mix with replies (timg, above). Return unmatched bytes to the application. Avoid `TCSAFLUSH`, which [fastfetch](https://github.com/fastfetch-cli/fastfetch/blob/dev/src/common/impl/io_unix.c) uses and which discards pending input.

## 2. Existing work

- **[qwertty](https://github.com/joshka/qwertty/blob/main/docs/reference/capability-model.md)** is closest to this plan: evidence per finding, a `mux_stack`, a DA1 fence and [recorded replies](https://github.com/joshka/qwertty/blob/main/db/captures/FORMAT.md). Gaps: the stack comes only from `TMUX`, `STY` and `ZELLIJ`, and re-probing is left to the caller. Consider contributing or reusing its data. *Corrected after reading version 0.1.6:* it also has a blocking probe that doesn't need Tokio.
- **[yazi](https://github.com/sxyazi/yazi/tree/main/yazi-emulator/src)**: env guess, then XTVERSION/kitty/DA1, then a second round through tmux. Drivers are chosen by brand, with probes deciding for unknown brands. Gaps: one tmux layer, and the image driver is chosen once per process. It checks `WT_Session`, which probably misses `WT_SESSION` on case-sensitive systems (inference).
- **[fastfetch](https://github.com/fastfetch-cli/fastfetch/blob/dev/src/detection/terminalshell/terminalshell_linux.c)**: walks parent processes past shells and wrappers, then falls back to env. It stops at tmux, screen or sshd.
- **[chafa](https://github.com/hpjansson/chafa/blob/master/chafa/chafa-term-db.c)**: best data model. Prioritised env rules with version thresholds and exclusions, `TERM` split on dots, and terminal and mux entries matched separately, then chained. Its [probe](https://github.com/hpjansson/chafa/blob/master/chafa/chafa-term.c) covers colours, sizes and DA1, not XTVERSION.
- **[termwiz](https://github.com/wezterm/wezterm/blob/main/termwiz/src/caps/probed.rs)**: inner and outer XTVERSION, tmux only.
- **[Charm colorprofile](https://github.com/charmbracelet/colorprofile/blob/main/env.go)**: env, terminfo and `tmux info`; colour only.
- **[termprofile](https://github.com/aschey/termprofile)**: colour and styling, optional query; says it cannot detect Screen truecolor.
- **[supports-hyperlinks](https://github.com/zkat/supports-hyperlinks/blob/main/src/lib.rs)**: env only.
- **[crossterm](https://github.com/crossterm-rs/crossterm/blob/master/src/terminal/sys/unix.rs)**: keyboard query.
- **[term-detect](https://gitlab.com/fnrir/term-detect)**: finds a terminal to launch, not the current one.
- **[Textual](https://github.com/Textualize/textual/blob/main/src/textual/drivers/linux_driver.py)**: queries 2026 and 2048.
- **[terminfo.dev](https://terminfo.dev/)**: tested support tables, useful as seed data.
- **[termprobe](https://crates.io/crates/termprobe)**: overlaps by description; source not read.
- Metadata only: supports-color, termini. viuer and termbg skimmed. Not covered: vtebench.

## 3. herdr and Rex

- **herdr** sets `TERM_PROGRAM=herdr`, `TERM_PROGRAM_VERSION`, `HERDR_ENV=1` and `HERDR_PANE_ID`, with `TERM=xterm-256color` ([docs](https://github.com/herdrdev/herdr/blob/HEAD/docs/next/website/src/content/docs/cli-reference.mdx)). It **removes** `TMUX`, `STY`, `ZELLIJ` and host-terminal variables ([pane.rs](https://github.com/herdrdev/herdr/blob/HEAD/src/pane.rs)), so env alone cannot reveal an outer tmux. Its XTVERSION reply: unconfirmed.
- **herdr-core** (`hc`) sets `HC_TERMINAL_ID` and `HC_TERMINAL_SOCKET`, with `TERM=xterm-256color` and `TERM_PROGRAM=ghostty` ([run.rs](https://github.com/herdrdev/herdr-core/blob/b7a5ad1/crates/herdr-core/src/api/run.rs)). When it runs as a service, it [drops `SSH_*`](https://github.com/herdrdev/herdr-core/blob/b7a5ad1/crates/herdr-core/src/platform/systemd.rs). The installer links `hc` to `herdr-core` ([install.sh](https://github.com/herdrdev/herdr-core/blob/b7a5ad1/distribution/install.sh)). XTVERSION, tried with 0.1.23: `ghostty 1.3.2-dev`.
- **Rex** documents `REX_BLOCK`, `REX_SERVER` and `REX_BIN_DIR` ([CLI](https://www.superlogical.com/rex/docs/automate/cli)). `TERM` is `xterm-rex` once set up, otherwise `xterm-256color` ([reference](https://www.superlogical.com/rex/docs/reference/cli)). `TERM_PROGRAM=rex` and an XTVERSION starting `rex ` come from [yazi](https://github.com/sxyazi/yazi/blob/main/yazi-emulator/src/brand.rs), not Rex's docs.
- **Others:** `ZELLIJ=0` ([docs](https://zellij.dev/documentation/integration.html)), `ABDUCO_SESSION` ([source](https://github.com/martanne/abduco/blob/master/abduco.c)), `BYOBU_BACKEND` ([source](https://github.com/dustinkirkland/byobu/blob/master/usr/bin/byobu.in)). I found no variable set by [dtach](https://github.com/crigler/dtach), so use the process tree.

## 4. Suggested design

1. `Fact<T>`: value, confidence, evidence list, layer and time. Keep unknown, unsupported and not asked distinct, and keep conflicting evidence.
2. Layers: overrides; passive env and OS data; process tree; multiplexer control commands; active probe; versioned quirks table. Passive must never write to the tty.
3. Chain, inner to outer: identify the innermost layer, ask its server for clients, then repeat from each `client_pid`. Allow several outer terminals. Report features per layer plus the usable result.
4. A sans-I/O probe engine, so applications with their own event loop can feed it bytes. Skip `TERM=dumb`; use one overall deadline.
5. Tests: recorded replies, including split, reordered, late, missing, duplicated and key-mixed ones; injected env and process tables; live tmux, Screen and Zellij in CI.
