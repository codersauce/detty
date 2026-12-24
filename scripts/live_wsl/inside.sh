#!/bin/sh
# Runs in WSL, in the terminal that is tested: inside.sh NAME FOLDER [tmux]
#
# Writes what detty says to FOLDER/NAME.json and .txt. Next to it goes what is needed to
# understand a wrong answer: some variables, the processes, and the terminal's raw replies.
name=$1 folder=$2

if [ "${3:-}" = tmux ]; then
    # The same again, but in tmux. The outer run waits until it ends.
    tmux -L "$name" -f /dev/null new-session "sh $0 $name $folder"
    exit
fi

{
    echo "kernel: $(uname -r)"
    echo "tty: $(tty)"
    env | grep -E '^(TERM|TERM_PROGRAM|TERM_PROGRAM_VERSION|COLORTERM|WT_SESSION|WT_PROFILE_ID|WSLENV|WSL_INTEROP|TMUX)=' | sort
    ps -o pid,ppid,tty,args
} > "$folder/$name.around.txt" 2>&1

detty --json > "$folder/$name.json" 2> "$folder/$name.errors.txt"
detty > "$folder/$name.txt" 2>> "$folder/$name.errors.txt"

if [ -t 0 ]; then
    # Every question alone, so that it is clear which reply belongs to it.
    before=$(stty -g)
    stty raw -echo min 0 time 5
    ask() {
        printf '%s: ' "$1"
        printf "$2" > /dev/tty
        cat | od -An -c | tr -d '\n'
        echo
    }
    {
        ask "name" '\033[>0q'
        ask "attributes" '\033[c'
        ask "second attributes" '\033[>c'
        ask "Kitty keyboard" '\033[?u'
        ask "cell size" '\033[16t'
        ask "synchronized output" '\033[?2026$p'
        ask "24-bit color" '\033P+q524742;5463\033\\'
        ask "Kitty images" '\033_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\033\\'
    } > "$folder/$name.replies.txt" 2>&1
    stty "$before"
fi
touch "$folder/$name.done"
