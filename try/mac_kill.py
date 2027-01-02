"""A profiled program was ended with signal 9 once on a Mac of GitHub. This runs it until that happens again, alone and beside
the other tests, and then asks the system who did it. Usage: mac_kill.py COMPILER MINUTES"""
import collections, glob, json, os, pathlib, re, subprocess, sys, tempfile, threading, time

compiler, minutes = pathlib.Path(sys.argv[1]).resolve(), float(sys.argv[2])
SOURCE = """function fib(n: int): int { return n < 2 ? n : fib(n - 1) + fib(n - 2) }
function main() uses Console { console.log(fib(parseInt(args()[0]))) }
"""


def ask(*cmd):
    try:
        return subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", timeout=100).stdout
    except Exception as e:
        return f"{cmd[0]}: {e}"


memory = collections.deque(maxlen=30)


def watch():
    """Once a second: what is free, the pressure, and who has the most."""
    while True:
        free = re.search(r"Pages free: +(\d+)", ask("vm_stat"))
        level = ask("sysctl", "-n", "kern.memorystatus_vm_pressure_level", "kern.memorystatus_level", "vm.swapusage").split("\n")
        rows = sorted((l.split(None, 2) for l in ask("ps", "-axo", "rss=,pid=,comm=").splitlines() if l.split()[0].isdigit()), key=lambda r: -int(r[0]))[:5]
        memory.append(f"{time.strftime('%H:%M:%S')} free pages {free[1] if free else '?'}, {' '.join(level)} | " + ", ".join(f"{int(r[0]) >> 10} MB {r[2].rsplit('/', 1)[-1]} {r[1]}" for r in rows))
        time.sleep(1)


def why(pid):
    """What the system says about a program that it ended."""
    print("memory until then:\n" + "\n".join(memory))
    time.sleep(8)
    print(ask("vm_stat"), ask("sysctl", "hw.memsize", "vm.swapusage", "kern.memorystatus_vm_pressure_level"))
    log = ask("sudo", "-n", "log", "show", "--last", "1m", "--style", "compact", "--predicate", 'process == "kernel" OR process == "ReportCrash" OR process == "syspolicyd" OR process == "amfid"')
    words = re.compile(rf"{compiler.name}|\b{pid}\b|memorystatus|jetsam|killing|sigreturn|CODE ?SIGN|cs_invalid|low swap", re.I)
    print("\n".join([l[:400] for l in log.splitlines() if words.search(l)][-80:]) or "the log has nothing about it")
    for folder in ("~/Library/Logs/DiagnosticReports", "/Library/Logs/DiagnosticReports"):
        for f in sorted(glob.glob(os.path.expanduser(folder) + "/*"), key=os.path.getmtime)[-4:]:
            print("==", f, "\n" + ask("sudo", "-n", "head", "-c", "900", f))
            if f.endswith(".ips"):
                frames(f)


def frames(report):
    """The stack of the thread that broke."""
    try:
        d = json.loads(pathlib.Path(report).read_text().split("\n", 1)[1])
        t = d["threads"][d["faultingThread"]]
        names = [i.get("name", "?") for i in d["usedImages"]]
        print("THREAD", d["faultingThread"], *(f"\n  {names[f['imageIndex']]} {f.get('symbol', hex(f['imageOffset']))} + {f.get('symbolLocation', 0)}" for f in t["frames"]))
    except Exception as e:
        print("no stack:", repr(e))


def once(folder, what, how, *args):
    p = subprocess.Popen([compiler, "run", *args], cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env={**os.environ, "CHECK_PROFILE": "1"})
    start = time.time()
    out, err = p.communicate(timeout=120)
    ends[what, how, p.returncode] += 1
    if m := re.search(r"(\d+\.\d+) s, ([\d,]+) samples", err):
        seen[how].append((float(m[1]), int(m[2].replace(",", ""))))
    if p.returncode:
        print(f"!!! {time.strftime('%H:%M:%S')} {what}, {how}: pid {p.pid} ended with {p.returncode} after {time.time() - start:.2f} s\n{out[-300:]}{err[-800:]}", flush=True)
        if p.returncode == -9:
            why(p.pid)
        sys.stdout.flush()


threading.Thread(target=watch, daemon=True).start()
ends, seen = collections.Counter(), collections.defaultdict(list)
with tempfile.TemporaryDirectory() as folder:
    (pathlib.Path(folder) / f"main.{compiler.stem}").write_text(SOURCE)
    end = time.time() + 60 * minutes
    while time.time() < end and sum(n for k, n in ends.items() if k[2]) < 3 and sum(n for k, n in ends.items() if k[1] != "plain 44") < 440:
        for n in ("36", "40", "44", "44"):
            once(folder, "alone", f"profiled {n}", "--profile", ".", n)
print("memory at the end:\n" + "\n".join(list(memory)[-3:]))
for k, n in sorted(ends.items(), key=str):
    print(n, *k)
for how, v in seen.items():
    print(how, "samples a second:", sorted(round(c / max(t, 0.01)) for t, c in v)[:: max(1, len(v) // 8)], "samples:", sorted(c for _, c in v)[:: max(1, len(v) // 8)])
if os.path.exists("beside.txt"):
    print("".join(l for l in open("beside.txt") if re.match(r"FAIL|HANGS|\d+ passed", l))[:3000])
profiled, bad = sum(ends.values()), sum(n for k, n in ends.items() if k[2])
print(f"RESULT: {profiled} profiled runs, {bad} ended badly")
sys.exit(bad > 0 or profiled < 300)
