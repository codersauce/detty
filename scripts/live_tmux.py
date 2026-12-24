"""Live check with a real tmux: detached, one client, two clients, and nested.

Uses private sockets and an empty configuration, so your own tmux isn't touched.
Run it from the terminal or multiplexer that you want to see at the end of the path:

    python3 scripts/live_tmux.py target/debug/detty
"""
import json, os, pty, subprocess, sys, tempfile, threading, time

B = os.path.abspath(sys.argv[1])
T = tempfile.mkdtemp(prefix="detty-live-")
tag=f"detty-live-{os.getpid()}"
clean={k:v for k,v in os.environ.items() if k not in("TMUX","TMUX_PANE")}
def tmux(name,*a,**k): return subprocess.run(["tmux","-L",name,"-f","/dev/null",*a],env=clean,capture_output=True,text=True,timeout=10,**k)
def attach(cmd):
    pid,fd=pty.fork()
    if pid==0:
        os.execvpe(cmd[0],cmd,{**clean,"TERM":"xterm-256color"})
    def drain():
        try:
            while os.read(fd,65536): pass
        except OSError: pass
    threading.Thread(target=drain,daemon=True).start()
    return pid
def ask(name,label):
    out=f"{T}/{label}.json"
    if os.path.exists(out): os.remove(out)
    tmux(name,"send-keys","-t","main",f"{B} --json > {out}.part; mv {out}.part {out}","Enter")
    for _ in range(100):
        if os.path.exists(out): break
        time.sleep(.1)
    r=json.load(open(out)); s=r["screens"]
    v=lambda f:f.get("value",f["answer"]+": "+f.get("why",""))
    print(f"[{label}] inside",[v(m["kind"])+" "+v(m["version"]) for m in r["inside"]],"| overall",v(r["locality"]))
    can = r["capabilities"]
    print("   tmux says:", {k: v(can[k]) for k in ("kitty_graphics", "kitty_keyboard", "cell", "sixel", "synchronized_output")})
    if "value" not in s: print("   screens",v(s)); return
    print("   screens",len(s["value"]))
    for x in s["value"]:
        print("   -",[v(l.get("kind") or l["transport"]) for l in x["path"]],"|",v(x["locality"]),x["locality"].get("certainty"),"| files",v(x["shares_files"]))
a,b=tag+"a",tag+"b"
try:
    tmux(a,"new-session","-d","-s","main","sh")
    ask(a,"detached")
    attach(["tmux","-L",a,"attach","-t","main"]); time.sleep(1)
    ask(a,"one-client")
    attach(["tmux","-L",a,"attach","-t","main"]); time.sleep(1)
    ask(a,"two-clients")
    # an inner tmux, attached from a pane of the first one
    tmux(b,"new-session","-d","-s","main","sh")
    tmux(a,"send-keys","-t","main",f"TMUX= tmux -L {b} attach -t main","Enter"); time.sleep(1)
    ask(b,"nested")
finally:
    for n in(b,a):
        tmux(n,"kill-server")
        p=f"/tmp/tmux-{os.getuid()}/{n}"
        if os.path.exists(p): os.remove(p)
