# A round on Windows 11, by a person

**Still open:** no person has done this yet. The steps were run once on a virtual desktop, on
2026-12-25: see [what came out](TESTED.md#a-separate-run-on-windows-11).

Ten steps, about 15 minutes. GitHub's machines already try detty in Windows Terminal, the
old console, Git Bash and over ssh every night. This round is for what they can't show: a
desktop that somebody uses, VS Code, WSL next to it, and ssh from and to another computer.

Nothing here changes a setting. **Skip a step if you don't have what it needs**, and say so:
"skipped" is a good result, too.

## Before

1. Install the version to be tested, in PowerShell. It needs Rust and takes a minute or two:

   ```powershell
   cargo install --git https://github.com/codersauce/detty --locked
   ```

   Without Rust, take `detty.exe` from the files called `detty-windows` of the newest run of
   [Real terminals](https://github.com/codersauce/detty/actions/workflows/terminals.yml).

2. Steps 6 and 7 need the same version on a Linux computer or a Mac that you reach with ssh.
   The first command works there, too.

In each step, run `detty` and compare the lines named here. **"In each step" also means:**
it ends within three seconds, and afterwards typing, the arrow keys and Ctrl+C work as
before, without strange characters such as `^[[6;20;10t` at the prompt.

If something differs, keep all of the output. It hides the names of your computers.

## The steps

| | Where | What to expect |
|---|---|---|
| 1 | **Windows Terminal**, PowerShell | `terminal: Windows Terminal`, `colors: 24-bit`, and by its version what [the table below](#versions-of-windows-terminal) says. `locality` says "not asked", because detty doesn't look for it on Windows yet |
| 2 | **Old console**: Windows+R, `conhost.exe powershell` | `terminal: Windows console`, `Kitty images` and `Sixel images: unsupported` |
| 3 | **Git Bash**, its own window | `terminal: mintty (certain)`, `iTerm2 images: supported`. `Kitty images` and `Sixel images` are "unsupported", because the Windows console in between (ConPTY) doesn't pass them on |
| 4 | **Git Bash again**: `MSYS=disable_pcon bash -c detty` | `terminal: mintty (hint)`. Kitty and Sixel images are "not asked: this terminal gives programs a pipe instead of a console" |
| 5 | **VS Code**, its own terminal | `terminal: VS Code` |
| 6 | **ssh from Windows Terminal** to the other computer, and `detty` there | `connection: ssh`, `locality: remote`, and the same as in step 1 for Sixel images and the keyboard |
| 7 | **ssh from Git Bash** with Windows' own program: `/c/Windows/System32/OpenSSH/ssh.exe NAME`, and `detty` there | `terminal: mintty`, `locality: remote`, and nothing like `^[P>\|mintty` at the prompt afterwards. Version 0.1.1 fails here |
| 8 | **WSL** in Windows Terminal, after the same installation in it | `machine: WSL`, `terminal: Windows Terminal`, `locality: local` |
| 9 | **tmux in WSL**: `tmux`, then `detty` | `multiplexer: tmux`, one screen with `Windows Terminal`, `locality: local` |
| 10 | **ssh to this Windows computer** from another one, only if its ssh server already runs | `connection: ssh`, `locality: remote` |

### Versions of Windows Terminal

| Version | `Sixel images` | `Kitty keyboard` |
|---|---|---|
| 1.21 and older | "unsupported", because its ConPTY drops them | "not in time", after the whole two seconds |
| 1.22 to 1.24 | "supported" | "unsupported" |
| 1.25.2733 and newer | "supported" | "supported" |

## What to send

- The Windows version (`winver`), and the version of Windows Terminal (in its menu, "About").
- For each step: right, wrong or skipped.
- For each wrong one the output of `detty`, for example in
  [a report](https://github.com/codersauce/detty/issues/new?template=wrong-detection.yml).
