"""Whether this machine is fit to measure on now, and what else ran meanwhile.

Usage: ready.py
  Prints the machine's state as JSON, then each thing in the way of a fair
  measurement. Exits 1 if there is any.

bench.py and library.py ask it before they start and refuse to run otherwise. With BENCH_ANYWAY=1 they run, and their results carry what was in
the way. Checked:
  - every CPU on the "performance" governor, with no lowered top clock
  - power-profiles-daemon, where there is one, on "performance"
  - the CPU no hotter than HOT, as a hot one lowers its clock
  - programs other than the benchmark using no more than OTHERS of one CPU
  - the GPU no busier than GPU_BUSY
  - at least FREE_GB of memory free
What the machine does not tell (a virtual machine has no governor) is null
in the state and is not held against it. Linux only.
"""
import ctypes, glob, json, os, subprocess, sys, time

HOT = 75.0
OTHERS = 0.5
GPU_BUSY = 10
FREE_GB = 8.0
TICKS = os.sysconf("SC_CLK_TCK")


def read(path):
    try:
        # A process name cut at 15 bytes can end inside a character.
        with open(path, errors="replace") as f:
            return f.read().strip()
    except OSError:
        return None


def busy(proc="/proc"):
    """CPU seconds the whole machine has used since it started."""
    user, nice, system, _idle, _iowait, irq, softirq, steal = map(int, read(f"{proc}/stat").split()[1:9])
    return (user + nice + system + irq + softirq + steal) / TICKS


def processes(proc="/proc"):
    """Every process: (pid, start time) -> (parent's pid, name, CPU seconds it
    used, CPU seconds its ended children used). The start time tells a process
    id used again from one whose process took another name."""
    out = {}
    for pid in os.listdir(proc):
        stat = pid.isdigit() and read(f"{proc}/{pid}/stat")
        if not stat:
            continue
        # The name may hold spaces and brackets of its own.
        head, fields = stat.rsplit(")", 1)
        f = fields.split()
        out[int(pid), int(f[19])] = (int(f[1]), head.split("(", 1)[1], (int(f[11]) + int(f[12])) / TICKS,
                                     (int(f[13]) + int(f[14])) / TICKS)
    return out


def tree(procs, me):
    """The keys in `procs` of process `me` and all it started."""
    parents = {pid: parent for (pid, _), (parent, *_) in procs.items()}

    def mine(pid):
        seen = set()
        while pid in parents and pid not in seen:
            if pid == me:
                return True
            seen.add(pid)
            pid = parents[pid]
        return False

    return {key for key in procs if mine(key[0])}


def own(procs, me):
    """CPU seconds `me` and all it started have used, those ended counted
    through the parents that waited for them."""
    return sum(procs[key][2] + procs[key][3] for key in tree(procs, me))


def largest(before, after, me):
    """The programs `me` did not start that used the most CPU between two
    `processes()`, to name them."""
    mine = tree(after, me)
    used = [(p[2] - before[key][2] if key in before else p[2], p[1]) for key, p in after.items() if key not in mine]
    return [name for spent, name in sorted(used, reverse=True) if spent > 0]


class Load:
    """The CPU other programs use from here on: what the machine used less
    what this process and those it started did, so that programs that come
    and go in between count too."""

    def __init__(self):
        self.t0, self.busy, self.procs = time.monotonic(), busy(), processes()

    def cpus(self):
        """Other programs' CPUs so far, and the names of the largest."""
        took, used, procs = time.monotonic() - self.t0, busy() - self.busy, processes()
        others = used - (own(procs, os.getpid()) - own(self.procs, os.getpid()))
        return round(max(0.0, others) / max(took, 0.001), 2), largest(self.procs, procs, os.getpid())[:3]


def reap(group, wait=2.0):
    """Waits for the killed processes of `group` that came to be this
    process's own (see `require`), so none stays as a zombie."""
    until = time.monotonic() + wait
    while time.monotonic() < until:
        try:
            if os.waitpid(-group, os.WNOHANG)[0] == 0:
                time.sleep(0.01)
        except ChildProcessError:
            return


def state(root="/sys"):
    """What the machine says of its clocks, heat, GPU and memory."""
    cpus = glob.glob(f"{root}/devices/system/cpu/cpu[0-9]*/cpufreq")
    governors = sorted({g for c in cpus if (g := read(f"{c}/scaling_governor"))})
    clocks = [(read(f"{c}/scaling_max_freq"), read(f"{c}/cpuinfo_max_freq")) for c in cpus]
    capped = [int(now) < int(top) for now, top in clocks if now and top]
    heat = []
    for chip in glob.glob(f"{root}/class/hwmon/hwmon*"):
        if read(f"{chip}/name") in ("k10temp", "coretemp", "zenpower"):
            heat += [int(t) / 1000 for f in glob.glob(f"{chip}/temp*_input") if (t := read(f))]
    gpus = [int(b) for f in glob.glob(f"{root}/class/drm/card*/device/gpu_busy_percent") if (b := read(f))]
    return {
        "governors": governors or None,
        "clock_capped": any(capped) if capped else None,
        "cpu_celsius": max(heat, default=None),
        "gpu_busy_percent": max(gpus, default=None),
    }


def power_profile():
    try:
        return subprocess.run(["powerprofilesctl", "get"], capture_output=True, text=True, timeout=5).stdout.strip() or None
    except (OSError, subprocess.TimeoutExpired):
        return None


def free_gb():
    for line in (read("/proc/meminfo") or "").splitlines():
        if line.startswith("MemAvailable:"):
            return round(int(line.split()[1]) / (1 << 20), 1)
    return None


def problems(s):
    """What in state `s` is in the way of a fair measurement."""
    out = []
    if s["governors"] and s["governors"] != ["performance"]:
        out.append(f"CPU governor is {', '.join(s['governors'])}, not performance")
    if s["clock_capped"]:
        out.append("the top CPU clock is set lower than the CPU's own")
    if s["power_profile"] not in (None, "performance"):
        out.append(f"power profile is {s['power_profile']}, not performance")
    if s["cpu_celsius"] is not None and s["cpu_celsius"] > HOT:
        out.append(f"the CPU is at {s['cpu_celsius']:.0f} C, over {HOT:.0f}")
    if s["other_cpus"] > OTHERS:
        out.append(f"other programs use {s['other_cpus']:.1f} CPUs ({', '.join(s['busiest'])})")
    if s["gpu_busy_percent"] is not None and s["gpu_busy_percent"] > GPU_BUSY:
        out.append(f"the GPU is {s['gpu_busy_percent']}% busy")
    if s["free_gb"] is not None and s["free_gb"] < FREE_GB:
        out.append(f"{s['free_gb']} GB of memory free, under {FREE_GB:.0f}")
    return out


def look(seconds=3.0):
    """The machine's state, its other programs watched for `seconds`."""
    load, t0 = Load(), time.monotonic()
    # The GPU's figure is of a moment: the most of several is taken.
    seen = [state()]
    while time.monotonic() - t0 < seconds:
        time.sleep(0.25)
        seen.append(state())
    other_cpus, busiest = load.cpus()
    s = seen[-1]
    s["gpu_busy_percent"] = max((x["gpu_busy_percent"] for x in seen if x["gpu_busy_percent"] is not None), default=None)
    s.update(power_profile=power_profile(), free_gb=free_gb(), other_cpus=other_cpus,
             busiest=busiest)
    return s


def anyway():
    return bool(os.environ.get("BENCH_ANYWAY"))


def require():
    """The machine's state to keep with the results. Leaves the program if
    the machine is not fit to measure on, unless BENCH_ANYWAY is set."""
    # What a viewer starts and leaves behind stays this process's own
    # (PR_SET_CHILD_SUBREAPER), so it is not taken for another program.
    ctypes.CDLL(None).prctl(36, 1, 0, 0, 0)
    s = look()
    wrong = problems(s)
    # The names are for the person at the machine, not for the results.
    s.pop("busiest")
    s["problems"] = [w.split(" (")[0] for w in wrong]
    if wrong and not anyway():
        sys.exit("Not measured:\n" + "\n".join(f"  - {w}" for w in wrong) + "\nBENCH_ANYWAY=1 measures all the same.")
    return s


class Watch:
    """The CPUs other programs used while a run went on, as `cpus` once the
    `with` block is over."""

    def __enter__(self):
        self.cpus, self.load = 0.0, Load()
        return self

    def __exit__(self, *_):
        self.cpus, _ = self.load.cpus()

    @property
    def disturbed(self):
        return self.cpus > OTHERS and not anyway()


if __name__ == "__main__":
    s = look()
    print(json.dumps(s, indent=1))
    wrong = problems(s)
    print("\n".join(f"- {w}" for w in wrong) or "fit to measure on")
    sys.exit(bool(wrong))
