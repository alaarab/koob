"""The line that each script here prints first, and that stands under every published table."""
import datetime, os, pathlib, platform, shutil, subprocess, sys

# What tells its version, for each language that a script compares with.
VERSIONS = {"Rust": ["rustc", "--version"], "Go": ["go", "version"], "Node": ["node", "--version"], "clang": ["clang", "--version"]}


def first_line(*cmd, cwd=None):
    if not shutil.which(cmd[0]):
        return ""
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    return r.stdout.strip().split("\n")[0] if r.returncode == 0 else ""


def computer():
    if sys.platform == "darwin":
        return first_line("sysctl", "-n", "machdep.cpu.brand_string")
    try:
        return next(line.split(":")[1].strip() for line in open("/proc/cpuinfo") if line.startswith("model name"))
    except (OSError, StopIteration):
        return platform.processor() or platform.machine()


def show(cores, compiler=None):
    """Prints the computer, the day, the commit, the versions, how many cores each language may use, and the command.

    `cores` is a number for each language, such as {"Koob": 1, "Rust": 1}."""
    at = pathlib.Path(compiler).resolve().parent if compiler else pathlib.Path(__file__).resolve().parent
    commit = first_line("git", "rev-parse", "--short", "HEAD", cwd=at) or "unknown"
    if first_line("git", "status", "--porcelain", "--untracked-files=no", cwd=at):
        commit += " with changes"
    versions = [v for name, cmd in VERSIONS.items() if name in cores or name == "clang" if (v := first_line(*cmd))]
    command = " ".join(["python3", os.path.relpath(sys.argv[0]), *sys.argv[1:]])
    load = f"load at the start {os.getloadavg()[0]:.2f}" if hasattr(os, "getloadavg") else "load unknown"
    print("; ".join([computer(), f"{os.cpu_count()} threads", str(datetime.date.today()), load, f"Koob {commit}", *versions,
                     "cores: " + ", ".join(f"{name} {n}" for name, n in cores.items()), f"`{command}`"]), flush=True)
