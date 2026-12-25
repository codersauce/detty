#!/bin/sh
# The same as inside.cmd, for Git Bash: inside.sh NAME FOLDER DETTY
name=$1 folder=$2 detty=$3
env | grep -E '^(TERM|TERM_PROGRAM|TERM_PROGRAM_VERSION|COLORTERM|MSYS|MSYSTEM)=' | sort > "$folder/$name.around.txt"
"$detty" --json > "$folder/$name.json" 2> "$folder/$name.errors.txt"
"$detty" > "$folder/$name.txt" 2>> "$folder/$name.errors.txt"
touch "$folder/$name.done"
