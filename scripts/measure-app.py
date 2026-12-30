#!/usr/bin/env python3
"""Measures the release desktop app on a private Xvfb display, with an empty configuration
folder: warm start to the first window, idle memory and idle CPU. Linux only.

Needs Xvfb, libX11 and a Vulkan driver (mesa-vulkan-drivers has a software one).
Prints a Markdown table. Exit status 1 means a number is over the limit given for it.
"""

import argparse
import contextlib
import ctypes
import os
import select
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

# The MVP's targets (README, "Performance").
START_TARGET_MS = 300
MEMORY_TARGET_MB = 150
CPU_TARGET_PERCENT = 0.5

WINDOW_TIMEOUT_S = 60
IDLE_AFTER_S = 30
CPU_SAMPLE_S = 30


def main():
    args = arguments()
    if not args.app.is_file():
        sys.exit(f"{args.app} is missing: cargo build --release -p df-app")
    with xvfb(args.display) as display:
        # The first run fills the disk and shader caches, so it does not count.
        with running(args.app, display) as (_, warm_up_ms):
            pass
        starts = []
        for _ in range(args.runs):
            with running(args.app, display) as (_, start_ms):
                starts.append(start_ms)
        with running(args.app, display) as (app, _):
            memory_mb, cpu_percent = idle(app)

    rows = [
        ("Warm start to first window", statistics.median(starts), "ms",
         START_TARGET_MS, args.max_start_ms),
        ("Idle memory (PSS)", memory_mb, "MB", MEMORY_TARGET_MB, args.max_memory_mb),
        ("Idle CPU", cpu_percent, "% of a core", CPU_TARGET_PERCENT, args.max_cpu_percent),
    ]
    print("| Metric | Measured | Target | Fails above |")
    print("|---|---|---|---|")
    for name, value, unit, target, limit in rows:
        allowed = f"{limit:g} {unit}" if limit is not None else ""
        print(f"| {name} | {value:.4g} {unit} | under {target:g} {unit} | {allowed} |")
    runs = ", ".join(f"{ms:.0f}" for ms in starts)
    print(f"\nStart-up runs: {runs} ms (discarded first run: {warm_up_ms:.0f} ms). "
          f"Load average: {os.getloadavg()[0]:.1f} on {os.cpu_count()} CPUs.")

    over = [name for name, value, _, _, limit in rows if limit is not None and value > limit]
    if over:
        sys.exit(f"over the limit: {', '.join(over)}")


def arguments():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
    parser.add_argument("--app", type=Path, default=target_dir / "release" / "dataforge")
    parser.add_argument("--display", type=int, help="X display number; default: a free one")
    parser.add_argument("--runs", type=int, default=5, help="start-up runs the median is of")
    parser.add_argument("--max-start-ms", type=float)
    parser.add_argument("--max-memory-mb", type=float)
    parser.add_argument("--max-cpu-percent", type=float)
    return parser.parse_args()


@contextlib.contextmanager
def process(command, **options):
    child = subprocess.Popen(command, **options)
    try:
        yield child
    finally:
        child.terminate()
        try:
            child.wait(timeout=10)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()


@contextlib.contextmanager
def xvfb(number):
    """A display of our own, so no window ever opens on the user's desktop."""
    read, write = os.pipe()
    command = ["Xvfb", "-screen", "0", "1920x1080x24", "-nolisten", "tcp",
               "-displayfd", str(write)]
    if number is not None:
        command.insert(1, f":{number}")
    with process(command, pass_fds=[write], stderr=subprocess.DEVNULL):
        os.close(write)
        # Xvfb writes the number once it accepts clients.
        with os.fdopen(read) as ready:
            chosen = ready.readline().strip()
        if not chosen:
            sys.exit("Xvfb did not start")
        yield f":{chosen}"


@contextlib.contextmanager
def running(app, display):
    """Starts the app and yields it with the milliseconds its first window took to map."""
    environment = dict(os.environ, DISPLAY=display, XDG_SESSION_TYPE="x11")
    environment.pop("WAYLAND_DISPLAY", None)
    with (
        tempfile.TemporaryDirectory() as config,
        tempfile.TemporaryFile() as errors,
        watched(display) as wait_for_window,
    ):
        environment["XDG_CONFIG_HOME"] = config
        started = time.monotonic()
        with process([app.resolve()], env=environment, stdout=errors, stderr=errors) as child:
            try:
                wait_for_window(child)
                yield child, (time.monotonic() - started) * 1000
            except SystemExit:
                # The graphics stack warns on every start, so its output shows on failure only.
                errors.seek(0)
                sys.stderr.write(errors.read()[-4000:].decode(errors="replace"))
                raise


@contextlib.contextmanager
def watched(display):
    """Yields a wait for the next window mapped on `display`. The X server reports it, so
    nothing polls the window list."""
    x11 = ctypes.CDLL("libX11.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
    x11.XDefaultRootWindow.restype = ctypes.c_ulong
    x11.XSelectInput.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_long]
    x11.XNextEvent.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    for call in (x11.XSync, x11.XPending, x11.XConnectionNumber, x11.XCloseDisplay):
        call.argtypes = [ctypes.c_void_p] + ([ctypes.c_int] if call is x11.XSync else [])
    connection = x11.XOpenDisplay(display.encode())
    if not connection:
        sys.exit(f"cannot open display {display}")
    substructure_notify_mask, map_notify = 1 << 19, 19
    x11.XSelectInput(connection, x11.XDefaultRootWindow(connection), substructure_notify_mask)
    x11.XSync(connection, 0)
    # An XEvent is a union padded to 24 longs; it starts with its type.
    event = (ctypes.c_long * 24)()

    def wait_for_window(app):
        deadline = time.monotonic() + WINDOW_TIMEOUT_S
        while True:
            while x11.XPending(connection):
                x11.XNextEvent(connection, event)
                if ctypes.cast(event, ctypes.POINTER(ctypes.c_int))[0] == map_notify:
                    return
            if app.poll() is not None:
                sys.exit(f"the app exited with {app.returncode} before its window")
            if time.monotonic() > deadline:
                sys.exit(f"no window within {WINDOW_TIMEOUT_S} s")
            select.select([x11.XConnectionNumber(connection)], [], [], 0.1)

    try:
        yield wait_for_window
    finally:
        x11.XCloseDisplay(connection)


def idle(app):
    """PSS in MB `IDLE_AFTER_S` after the start, and the CPU used over the time after it."""
    time.sleep(IDLE_AFTER_S)
    memory_kb = sum(pss_kb(pid) for pid in tree(app.pid))
    before = cpu_seconds(app.pid)
    time.sleep(CPU_SAMPLE_S)
    used = cpu_seconds(app.pid) - before
    if app.poll() is not None:
        sys.exit(f"the app exited with {app.returncode} while idle")
    return memory_kb / 1024, used / CPU_SAMPLE_S * 100


def tree(pid):
    """`pid` and every process it started."""
    children = []
    for listing in Path(f"/proc/{pid}/task").glob("*/children"):
        children += listing.read_text().split()
    return [pid] + [each for child in children for each in tree(int(child))]


def pss_kb(pid):
    for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
        if line.startswith("Pss:"):
            return int(line.split()[1])
    sys.exit(f"no PSS for process {pid}")


def cpu_seconds(pid):
    """User and system time of the process tree."""
    ticks = 0
    for each in tree(pid):
        # The command name, in parentheses, may hold spaces; the fields follow it.
        fields = Path(f"/proc/{each}/stat").read_text().rpartition(")")[2].split()
        ticks += int(fields[11]) + int(fields[12])
    return ticks / os.sysconf("SC_CLK_TCK")


if __name__ == "__main__":
    main()
