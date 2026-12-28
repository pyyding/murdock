#!/usr/bin/env -S python3 -I
"""End every process that has PAGE_CHECK_MARK=MARK… in its environment: what a run of page-check.sh left.

By the process and not by its number, which goes to another once a process has ended: it is held first, then
looked at, and then told.

  scripts/page-end.py MARK
"""

import os
import signal
import sys
import time

MARK = f"PAGE_CHECK_MARK={sys.argv[1]}".encode()


def marked():
    for pid in map(int, filter(str.isdigit, os.listdir("/proc"))):
        if pid == os.getpid():
            continue
        try:
            held = os.pidfd_open(pid)
        except OSError:
            continue
        try:
            with open(f"/proc/{pid}/environ", "rb") as env:
                if any(name.startswith(MARK) for name in env.read().split(b"\0")):
                    yield held
        except OSError:
            pass
        finally:
            os.close(held)


for how in [signal.SIGTERM] * 20 + [signal.SIGKILL] * 20:
    left = 0
    for held in marked():
        left += 1
        try:
            signal.pidfd_send_signal(held, how)
        except ProcessLookupError:
            pass
    if not left:
        break
    time.sleep(0.1)
