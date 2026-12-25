#!/usr/bin/env python3
"""Checks what detty said in real terminals: check_reports.py SYSTEM FOLDER

FOLDER has NAME.json, and NAME-tmux.json for the same terminal with tmux in it.
NAME.version is the version of the terminal, if the script knows it. A terminal without a
report is "not tested". That fails too, because it must not look like a success.
"""

import json
import os
import pathlib
import sys

ASKED = ["kitty_graphics", "kitty_keyboard", "sixel", "synchronized_output"]

# The kind, where the screen is, and then what is ASKED. None is unknown.
EXPECTED = {
    "linux": {
        "alacritty": ("Alacritty", "local", False, True, False, True),
        "foot": ("foot", "local", False, True, True, True),
        "kitty": ("kitty", "local", True, True, False, True),
        "xterm": ("xterm", "local", False, False, False, False),
        "gnome": ("GNOME Terminal", "local", False, False, False, False),
        "konsole": ("Konsole", "local", True, False, True, None),
        "urxvt": ("rxvt-unicode", "local", False, False, False, False),
        "xfce": ("Xfce Terminal", "local", False, False, False, False),
    },
    "macos": {
        # It can show questions as text, so detty doesn't ask it.
        "terminal": ("Apple Terminal", "local", None, None, None, None),
        "iterm2": ("iTerm2", "local", True, True, True, True),
        "ghostty": ("Ghostty", "local", True, True, False, True),
        "wezterm": ("WezTerm", "local", True, False, True, True),
    },
    "wsl": {
        "windows-terminal": ("Windows Terminal", "local", False, False, True, True),
        "console": ("Windows console", None, False, False, False, False),
    },
    # On Windows itself, detty doesn't look yet where the screen is. ConPTY keeps images
    # away from Git Bash, and its "no" about synchronized output isn't that of mintty.
    "windows-2025": {
        "windows-terminal": ("Windows Terminal", None, False, False, True, True),
        "console": ("Windows console", None, False, False, False, False),
        "git-bash": ("mintty", None, False, False, False, None),
        "git-bash-pipes": ("mintty", None, None, None, None, None),
        # The old console says nothing about the keyboard, and then detty waits in vain.
        "ssh-from-console": (None, None, False, None, False, None),
        "ssh-from-git-bash": ("mintty", None, False, False, False, None),
    },
    "windows-2022": {
        "console": ("Windows console", None, False, False, False, None),
        # This ConPTY lets mintty say itself that it can't.
        "git-bash": ("mintty", None, False, False, False, False),
        "git-bash-pipes": ("mintty", None, None, None, None, None),
        "ssh-from-console": (None, None, False, None, False, None),
        "ssh-from-git-bash": (None, None, False, False, False, False),
    },
}
EXPECTED["windows-11-arm"] = EXPECTED["windows-2025"]
# Windows Terminal knows Kitty's keyboard since this version. GitHub's machines have
# different ones, and update them without a word.
WITH_KITTY_KEYBOARD = (1, 25, 2733)
# These can't start on the machines in CI. They are listed, so that nobody takes them for
# tested, but don't fail the run every night.
CANT_START = {
    "macos": {"kitty": "GitHub's Macs have no OpenGL 3.3"},
}
# Where tmux isn't tried.
WITHOUT_TMUX = {"wsl": ["console"]}
WITHOUT_TMUX |= {name: cases for name, cases in EXPECTED.items() if name.startswith("windows")}


def read(path):
    """The kind of the only terminal, where it is, and what it can do."""
    report = json.loads(path.read_text())
    [screen] = report["screens"]["value"]
    can = [report["capabilities"][what].get("value") for what in ASKED]
    return screen["path"][-1]["kind"].get("value"), report["locality"].get("value"), *can


def check(system, folder, name, expected):
    """What to say about one terminal, and why."""
    wrong = []
    direct = folder / f"{name}.json"
    if not direct.exists() or not direct.stat().st_size:
        return "not tested", "no report"
    if (said := read(direct)) != expected:
        wrong.append(f"{said}, not {expected}")
    if name not in WITHOUT_TMUX.get(system, []):
        in_tmux = folder / f"{name}-tmux.json"
        if not in_tmux.exists() or not in_tmux.stat().st_size:
            return "not tested", "; ".join([*wrong, "no report from tmux"])
        # tmux answers the questions itself, so only the terminal is compared.
        if (said := read(in_tmux)[:2]) != expected[:2]:
            wrong.append(f"in tmux {said}, not {expected[:2]}")
    return ("wrong", "; ".join(wrong)) if wrong else ("right", "")


def for_version(name, version, expected):
    """What is expected of this version."""
    if name != "windows-terminal" or not version[:1].isdigit():
        return expected
    knows_it = tuple(map(int, version.split(".")[:3])) >= WITH_KITTY_KEYBOARD
    return (*expected[:3], knows_it, *expected[4:])


def main():
    system, folder = sys.argv[1], pathlib.Path(sys.argv[2])
    rows = []
    for name, expected in EXPECTED[system].items():
        version = folder / f"{name}.version"
        version = version.read_text().strip() if version.exists() else "?"
        try:
            result, why = check(system, folder, name, for_version(name, version, expected))
        except (KeyError, TypeError, ValueError) as error:
            result, why = "wrong", f"a report that can't be used: {error!r}"
        rows.append((name, version, result, why))
        print(f"{result:<11}{name} {version}  {why}")
        if result != "right" and "GITHUB_ACTIONS" in os.environ:
            print(f"::error::{name} on {system}: {result}. {why}")
    failed = any(result != "right" for _, _, result, _ in rows)
    for name, why in CANT_START.get(system, {}).items():
        rows.append((name, "", "not tested", why))
        print(f"{'not tested':<11}{name}  {why}")
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a") as file:
            print(f"### {system}\n\n| Terminal | Version | detty | |\n|---|---|---|---|", file=file)
            for row in rows:
                print("|", " | ".join(row), "|", file=file)
    sys.exit(failed)


main()
