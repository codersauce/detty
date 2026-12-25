#!/bin/bash
# Live check in real terminals on a Mac: live_macs.sh DETTY FOLDER
#
# Only for a machine in CI, because it writes settings of the terminals so that they
# start with a command and without a question. Each one runs detty directly and in tmux,
# which write their reports to FOLDER. It doesn't need to read the window.
set -u
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "only for CI: it changes settings"; exit 1; }
detty=$(realpath "$1") && mkdir -p "$2" && out=$(realpath "$2")
tmux=$(command -v tmux) || { echo "no tmux"; exit 1; }
commands=$(mktemp -d)

# The command that runs in terminal NAME.
command_for() {
    local file="$commands/$1.command"
    cat > "$file" <<INSIDE
#!/bin/sh
cd "$out"
env | cut -d= -f1 | sort > "$1.variables.txt"
ps -o pid,ppid,tty,comm > "$1.processes.txt"
"$detty" --json > "$1.json" 2> "$1.errors.txt"
"$detty" > "$1.txt" 2>> "$1.errors.txt"
"$tmux" -L "$1" -f /dev/null new-session "'$detty' --json > '$1-tmux.json'; '$detty' > '$1-tmux.txt'"
touch "$1.done"
INSIDE
    chmod +x "$file"
    echo "$file"
}

# Apps are named by their path: macOS can need a while to find new ones by their name.
start_terminal() { open -a "$app" "$1"; }

start_iterm2() {
    local profiles="$HOME/Library/Application Support/iTerm2/DynamicProfiles"
    mkdir -p "$profiles"
    cat > "$profiles/detty.json" <<PROFILE
{"Profiles": [{"Name": "detty", "Guid": "detty", "Custom Command": "Yes", "Command": "$1"}]}
PROFILE
    defaults write com.googlecode.iterm2 "Default Bookmark Guid" detty
    defaults write com.googlecode.iterm2 SUEnableAutomaticChecks -bool false
    open "$app"
}

start_ghostty() {
    mkdir -p "$HOME/.config/ghostty"
    printf 'command = %s\nauto-update = off\n' "$1" > "$HOME/.config/ghostty/config"
    open "$app"
}

start_wezterm() { open -n "$app" --args --config check_for_updates=false start -- "$1"; }

# Ghostty is first, because it opens its window only in front, and iTerm2 is last, because
# macOS shows a question of its own there. kitty needs OpenGL 3.3, which these machines
# don't have.
for one in ghostty:Ghostty terminal:Utilities/Terminal wezterm:WezTerm iterm2:iTerm; do
    name=${one%%:*} app=/Applications/${one#*:}.app
    [ "$name" = terminal ] && app=/System$app
    echo "== $name"
    defaults read "$app/Contents/Info" CFBundleShortVersionString > "$out/$name.version"
    [ "$name" = wezterm ] && "$app/Contents/MacOS/wezterm" --version > "$out/$name.version"
    # Without the mark of a download, macOS doesn't ask before the first start.
    [ "$name" = terminal ] || xattr -dr com.apple.quarantine "$app"
    # In the background, because `open` can wait for a window that never comes.
    "start_$name" "$(command_for "$name")" > "$out/$name.log" 2>&1 &
    for _ in $(seq 40); do [ -e "$out/$name.done" ] && break; sleep 1; done
    if [ ! -e "$out/$name.done" ]; then
        echo "no report"
        cat "$out/$name.log"
        find "$HOME/Library/Logs/DiagnosticReports" -iname "*$name*" -exec head -c 3000 {} +
        ps -axo pid,etime,comm | grep -i -e "$app" | grep -v grep
        screencapture -x "$out/$name.png"
    fi
done
