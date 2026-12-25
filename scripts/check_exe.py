#!/usr/bin/env python3
"""Checks that detty.exe starts on a clean Windows: check_exe.py FILE

GitHub's machines have the Visual C++ runtime, so starting it there proves nothing. A
program names the libraries that it needs in plain text.
"""

import pathlib
import re
import sys

NAMES = re.compile(rb"[A-Za-z0-9_.-]+\.dll\0", re.IGNORECASE)
# These come with a separate installer, not with Windows.
MISSING = ("vcruntime", "msvcp", "msvcr")

file = pathlib.Path(sys.argv[1]).read_bytes()
needed = sorted({name[:-1].decode().lower() for name in NAMES.findall(file)})
print("\n".join(needed))
if "kernel32.dll" not in needed:
    sys.exit("no list of libraries was found, so this check doesn't work any more")
if extra := [name for name in needed if name.startswith(MISSING)]:
    sys.exit(f"a clean Windows doesn't have {', '.join(extra)}")
