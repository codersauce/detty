#!/bin/bash
# Live check of ssh logins from the same machine, against a real sshd.
#
# It starts sshd and makes keys, so it only runs in a throwaway container:
#
#     docker build -t detty-ssh-test scripts/live_ssh
#     docker run --rm --init -v "$TARGET/debug/detty":/detty:ro \
#         -v "$PWD/scripts/live_ssh.sh:/live.sh:ro" detty-ssh-test bash /live.sh
set -u
[ -f /.dockerenv ] || { echo "only for a container"; exit 1; }
/usr/sbin/sshd
failed=0

# Compares the locality and the layers with what they should be.
check() {
    name=$1 expected=$2; shift 2
    found=$("$@" | python3 -c '
import json, sys
report = json.load(sys.stdin)
locality = report["locality"]
print(locality.get("value", locality["answer"]), end="")
for screen in report["screens"].get("value", []):
    print("", *(layer["layer"] for layer in screen["path"]), end="")
')
    if [ "$found" = "$expected" ]; then result=ok; else result=WRONG failed=1; fi
    echo "$result  $name: $found"
}

# A parent that detty knows as a terminal.
cp /bin/bash /usr/local/bin/ghostty
in_terminal() { ghostty -c "$1; true"; }

check "direct" "local connection terminal" \
    in_terminal "ssh localhost /detty --json"
check "ssh inside ssh" "local connection connection terminal" \
    in_terminal "ssh localhost ssh localhost /detty --json"
check "without a terminal" "unknown connection terminal" \
    ssh localhost /detty --json

ssh -f -N -R 2222:localhost:22 127.0.0.1; sleep 1
check "reverse tunnel in the background" "unknown connection terminal" \
    in_terminal "ssh -p 2222 127.0.0.1 /detty --json"
pkill -x ssh; sleep 0.5

in_terminal "ssh -N -R 2223:localhost:22 127.0.0.1" & sleep 1
check "reverse tunnel in a terminal" "unknown connection terminal" \
    in_terminal "ssh -p 2223 127.0.0.1 /detty --json"
pkill -x ssh; sleep 0.5

in_terminal "ssh -N -o 'ProxyCommand=ssh -W %h:%p 127.0.0.1' -R 2224:localhost:22 127.0.0.1" & sleep 1
check "reverse tunnel with a proxy command" "unknown connection terminal" \
    in_terminal "ssh -p 2224 127.0.0.1 /detty --json"
pkill -x ssh; sleep 0.5

ssh -f -N -M -S /tmp/master 127.0.0.1; sleep 0.5
check "shared connection" "unknown connection terminal" \
    in_terminal "ssh -S /tmp/master 127.0.0.1 /detty --json"
exit $failed
