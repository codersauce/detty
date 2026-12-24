#!/bin/bash
# Live check in real Linux terminals, on displays that nobody sees. Each runs detty
# directly and in tmux.
#
#     docker build -t detty-terminals scripts/live_terminals
#     docker run --rm --init --cpus 4 --shm-size 256m \
#         -v "$TARGET/debug/detty":/detty:ro \
#         -v "$PWD/scripts/live_terminals.sh:/live.sh:ro" detty-terminals bash /live.sh
#
# With `-e SHOW=1` it prints everything that detty says.
set -u
[ -f /.dockerenv ] || { echo "only for a container"; exit 1; }
export LANG=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1 HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/run
mkdir -p "$HOME" "$XDG_RUNTIME_DIR" /out && chmod 700 "$XDG_RUNTIME_DIR"

cat > /inside.sh <<'INSIDE'
#!/bin/sh
/detty --json > "/out/$1.json"
/detty > "/out/$1.txt"
tmux -L "$1" -f /dev/null new-session "/detty --json > /out/$1-tmux.json"
touch "/out/$1.done"
INSIDE
# foot needs Wayland, so it gets a compositor in the display.
cat > /with_wayland.sh <<'WAYLAND'
#!/bin/sh
weston --backend=x11 --renderer=pixman --socket=detty-test --idle-time=0 &
sleep 3
WAYLAND_DISPLAY=detty-test exec "$@"
WAYLAND
chmod +x /inside.sh /with_wayland.sh

# Starts a terminal on its own display and waits until detty has run in it.
in_display() {
    name=$1 display=$2; shift 2
    Xvfb ":$display" -screen 0 1280x800x24 > /dev/null 2>&1 &
    sleep 1.5
    DISPLAY=":$display" dbus-run-session -- "$@" > "/out/$name.log" 2>&1 &
    for _ in $(seq 25); do [ -e "/out/$name.done" ] && return; sleep 1; done
}

in_display alacritty 11 alacritty -e /inside.sh alacritty & waiting=($!)
in_display foot 12 /with_wayland.sh foot /inside.sh foot & waiting+=($!)
in_display kitty 13 kitty --config NONE /inside.sh kitty & waiting+=($!)
in_display xterm 14 xterm -e /inside.sh xterm & waiting+=($!)
in_display gnome 15 gnome-terminal --wait -- /inside.sh gnome & waiting+=($!)
in_display konsole 16 konsole --nofork -e /inside.sh konsole & waiting+=($!)
in_display urxvt 17 urxvt -e /inside.sh urxvt & waiting+=($!)
in_display xfce 18 xfce4-terminal --disable-server -x /inside.sh xfce & waiting+=($!)
wait "${waiting[@]}"

[ -z "${SHOW:-}" ] || tail -n +1 /out/*.txt
python3 - <<'PYTHON'
import json, sys

# The kind, then Kitty images, Kitty keyboard, Sixel and synchronized output.
# None is unknown.
EXPECTED = {
    "alacritty": ("Alacritty", False, True, False, True),
    "foot": ("foot", False, True, True, True),
    "kitty": ("kitty", True, True, False, True),
    "xterm": ("xterm", False, False, False, False),
    "gnome": ("GNOME Terminal", False, False, False, False),
    "konsole": ("Konsole", True, False, True, None),
    "urxvt": ("rxvt-unicode", False, False, False, False),
    "xfce": ("Xfce Terminal", False, False, False, False),
}
ASKED = ["kitty_graphics", "kitty_keyboard", "sixel", "synchronized_output"]

def seen(name):
    """The kind of the only terminal, and the report."""
    report = json.load(open(f"/out/{name}.json"))
    [screen] = report["screens"]["value"]
    assert report["locality"]["value"] == "local"
    return screen["path"][-1]["kind"]["value"], report

failed = False
for name, (kind, *expected) in EXPECTED.items():
    try:
        found, report = seen(name)
        can = [report["capabilities"][what].get("value") for what in ASKED]
        in_tmux, _ = seen(f"{name}-tmux")
        right = (found, in_tmux, can) == (kind, kind, expected)
        print("ok   " if right else "WRONG", name, found, in_tmux, can)
    except Exception as error:
        right = False
        print("WRONG", name, "no usable answer:", repr(error))
        print(*open(f"/out/{name}.log", errors="replace").readlines()[-5:], sep="    ")
    failed |= not right
sys.exit(failed)
PYTHON
