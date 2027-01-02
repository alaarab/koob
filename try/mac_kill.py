"""A profiled program was ended with signal 9 once on a Mac of GitHub. This runs it until that happens again, alone and beside
the other tests, and then asks the system who did it. Usage: mac_kill.py COMPILER MINUTES"""
import collections, glob, os, pathlib, re, subprocess, sys, tempfile, time

compiler, minutes = pathlib.Path(sys.argv[1]).resolve(), float(sys.argv[2])
SOURCE = """function fib(n: int): int { return n < 2 ? n : fib(n - 1) + fib(n - 2) }
function main() uses Console { console.log(fib(parseInt(args()[0]))) }
"""


def ask(*cmd):
    try:
        return subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", timeout=100).stdout
    except Exception as e:
        return f"{cmd[0]}: {e}"


def why(pid):
    """What the system says about a program that it ended."""
    time.sleep(8)
    print(ask("vm_stat"), ask("sysctl", "hw.memsize", "vm.swapusage", "kern.memorystatus_vm_pressure_level"))
    log = ask("sudo", "-n", "log", "show", "--last", "1m", "--style", "compact", "--predicate", 'process == "kernel" OR process == "ReportCrash" OR process == "syspolicyd" OR process == "amfid"')
    words = re.compile(rf"{compiler.name}|\b{pid}\b|memorystatus|jetsam|killing|sigreturn|CODE ?SIGN|cs_invalid|low swap", re.I)
    print("\n".join([l[:400] for l in log.splitlines() if words.search(l)][-80:]) or "the log has nothing about it")
    for folder in ("~/Library/Logs/DiagnosticReports", "/Library/Logs/DiagnosticReports"):
        for f in sorted(glob.glob(os.path.expanduser(folder) + "/*"), key=os.path.getmtime)[-4:]:
            print("==", f, "\n" + ask("sudo", "-n", "head", "-c", "5000", f))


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


ends, seen = collections.Counter(), collections.defaultdict(list)
with tempfile.TemporaryDirectory() as folder:
    (pathlib.Path(folder) / f"main.{compiler.stem}").write_text(SOURCE)
    for what in ("alone", "beside the tests"):
        other = subprocess.Popen([sys.executable, "tests/run.py", "3", ""], stdout=open("beside.txt", "w"), stderr=subprocess.STDOUT) if what != "alone" else None
        end = time.time() + 60 * minutes * (0.35 if other is None else 0.65)
        while time.time() < end and sum(n for k, n in ends.items() if k[2] == -9) < 3:
            for n in ("36", "40", "44", "44"):
                once(folder, what, f"profiled {n}", "--profile", ".", n)
            once(folder, what, "plain 44", ".", "44")
        if other:
            other.kill()
for k, n in sorted(ends.items(), key=str):
    print(n, *k)
for how, v in seen.items():
    print(how, "samples a second:", sorted(round(c / max(t, 0.01)) for t, c in v)[:: max(1, len(v) // 8)], "samples:", sorted(c for _, c in v)[:: max(1, len(v) // 8)])
if os.path.exists("beside.txt"):
    print("".join(l for l in open("beside.txt") if re.match(r"FAIL|HANGS|\d+ passed", l))[:3000])
