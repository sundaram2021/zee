"""Sample one Zee process tree on Linux. The UI driver sets the phase file."""
from pathlib import Path
import os
import sys
import time

pid, path = sys.argv[1:]
proc = Path("/proc")
clock = os.sysconf("SC_CLK_TCK")
phase_file = Path(path)


def usage(pid):
    fields = (proc / pid / "stat").read_text().rsplit(")", 1)[1].split()
    # Exclude child CPU until wait() has charged it to the parent.
    status = (proc / pid / "status").read_text().splitlines()
    rss = next((int(line.split()[1]) for line in status if line.startswith("VmRSS:")), 0)
    return (rss * 1024, int(fields[11]) + int(fields[12]),
            int(fields[13]) + int(fields[14]))


def children_rss(parent):
    # /proc/.../task/*/children is absent on some container kernels.
    # Build a tree of PIDs using only the parent field. Never read argv.
    children = {}
    # glob("*/stat") can stat a vanished PID before entering the try block.
    for entry in proc.iterdir():
        if not entry.name.isdecimal():
            continue
        try:
            ppid = (entry / "stat").read_bytes().rsplit(b")", 1)[1].split()[1].decode()
        except (FileNotFoundError, ProcessLookupError):
            continue
        children.setdefault(ppid, []).append(entry.name)
    todo = children.get(parent, []).copy()
    total = 0
    while todo:
        child = todo.pop()
        todo.extend(children.get(child, []))
        try:
            total += usage(child)[0]
        except (FileNotFoundError, ProcessLookupError):
            pass
    return total


last = None
while True:
    phase = phase_file.read_text().strip() or last
    rss, cpu, reaped = usage(pid)
    now = time.monotonic()
    if phase != last:
        if last:
            elapsed = now - start
            factor = 100 / (elapsed * clock)
            print(f"{last} {elapsed:.2f}s | Zee peak RSS {peak / 2**20:.2f} MiB, "
                  f"average CPU {(cpu - initial) * factor:.2f}% | "
                  f"tree sampled peak RSS {tree / 2**20:.2f} MiB, "
                  f"reaped child CPU {(reaped - prior) * factor:.2f}%", flush=True)
        if phase == "end":
            break
        last, start, initial, prior = phase, now, cpu, reaped
        peak = tree = 0
    peak = max(peak, rss)
    tree = max(tree, rss + children_rss(pid))
    time.sleep(0.02)
