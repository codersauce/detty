"""Live check with a real tmux: detached, one client, two clients, and nested.

Uses private sockets and an empty configuration, so your own tmux isn't touched.
Run it from the terminal or multiplexer that you want to see at the end of the path:

    python3 scripts/live_tmux.py target/debug/detty
"""

import json
import os
import pty
import subprocess
import sys
import tempfile
import threading
import time

DETTY = os.path.abspath(sys.argv[1])
RESULTS = tempfile.mkdtemp(prefix="detty-live-")
OUTER = f"detty-live-{os.getpid()}-outer"
INNER = f"detty-live-{os.getpid()}-inner"
ENVIRONMENT = {k: v for k, v in os.environ.items() if k not in ("TMUX", "TMUX_PANE")}

# With "on", it only depends on the terminal, unless this runs in a multiplexer.
CLIPBOARD_BEYOND = None if "REX_BLOCK" in os.environ or "TMUX" in os.environ else True

CAPABILITIES = ["kitty_graphics", "kitty_placeholders", "kitty_through_tmux",
                "kitty_keyboard", "cell", "sixel", "synchronized_output",
                "clipboard", "hyperlinks"]


def tmux(server, *arguments):
    command = ["tmux", "-L", server, "-f", "/dev/null", *arguments]
    subprocess.run(command, env=ENVIRONMENT, capture_output=True, timeout=10)


def attach(server):
    """Attaches a client in a new pseudo-terminal, and throws away what it draws."""
    process, terminal = pty.fork()
    if process == 0:
        environment = {**ENVIRONMENT, "TERM": "xterm-256color"}
        os.execvpe("tmux", ["tmux", "-L", server, "attach", "-t", "main"], environment)

    def drain():
        try:
            while os.read(terminal, 65536):
                pass
        except OSError:
            pass

    threading.Thread(target=drain, daemon=True).start()
    time.sleep(1)


def run_detty(server, label):
    """Runs detty in a pane and returns its report."""
    result = f"{RESULTS}/{label.replace(' ', '-')}.json"
    command = f"{DETTY} --json > {result}.part; mv {result}.part {result}"
    tmux(server, "send-keys", "-t", "main", command, "Enter")
    deadline = time.time() + 15
    while not os.path.exists(result) and time.time() < deadline:
        time.sleep(0.1)
    with open(result) as file:
        return json.load(file)


def say(fact):
    if "value" in fact:
        return f"{fact['value']} ({fact['certainty']})"
    return f"{fact['answer']}: {fact['why']}"


def check(server, label, expected_screens, clipboard):
    report = run_detty(server, label)
    tmux_layer = report["inside"][0]
    print(f"[{label}] {say(tmux_layer['kind'])}, version {say(tmux_layer['version'])}")
    print(f"   passthrough: {say(tmux_layer['passthrough'])}")
    print(f"   all screens: {say(report['locality'])}")
    for name in CAPABILITIES:
        print(f"   {name}: {say(report['capabilities'][name])}")
    screens = report["screens"].get("value")
    for screen in screens or []:
        path = [say(layer.get("kind") or layer["transport"]) for layer in screen["path"]]
        print(f"   screen: {', '.join(path)} | {say(screen['locality'])}")
    if screens is None or len(screens) != expected_screens:
        sys.exit(f"[{label}] WRONG: expected {expected_screens} screens")
    if report["capabilities"]["clipboard"].get("value") != clipboard:
        sys.exit(f"[{label}] WRONG: expected {clipboard} for the clipboard")


def main():
    tmux(OUTER, "new-session", "-d", "-s", "main", "sh")
    # By default, tmux ignores the clipboard sequence of programs.
    check(OUTER, "detached", 0, clipboard=False)
    attach(OUTER)
    check(OUTER, "one client", 1, clipboard=False)
    attach(OUTER)
    # Only on this private server.
    tmux(OUTER, "set", "-g", "allow-passthrough", "on")
    tmux(OUTER, "set", "-s", "set-clipboard", "on")
    check(OUTER, "two clients", 2, clipboard=CLIPBOARD_BEYOND)

    tmux(INNER, "new-session", "-d", "-s", "main", "sh")
    tmux(OUTER, "send-keys", "-t", "main", f"TMUX= tmux -L {INNER} attach -t main", "Enter")
    time.sleep(1)
    # The inner tmux passes it on, but the outer one has a say too.
    tmux(INNER, "set", "-s", "set-clipboard", "on")
    check(INNER, "nested", 2, clipboard=None)


try:
    main()
finally:
    for name in (INNER, OUTER):
        tmux(name, "kill-server")
        socket = f"/tmp/tmux-{os.getuid()}/{name}"
        if os.path.exists(socket):
            os.remove(socket)
