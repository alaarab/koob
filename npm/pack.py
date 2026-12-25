"""Makes the npm package from the commands that were built for each system.

usage: pack.py COMMANDS OUT
COMMANDS has a folder for each system, such as linux-x64, with the command in it."""
import json, os, pathlib, shutil, subprocess, sys

commands, out = map(pathlib.Path, sys.argv[1:])
here = pathlib.Path(__file__).parent
root = here.parent
about = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--format-version", "1"], cwd=root))
me = next(p for p in about["packages"] if p["id"] == about["resolve"]["root"])
name, repository = me["name"], me["repository"]

systems = sorted(d.name for d in commands.iterdir() if d.is_dir())
for s in systems:
    file = name + (".exe" if s.startswith("win32") else "")
    (out / "bin" / s).mkdir(parents=True)
    shutil.copyfile(commands / s / file, out / "bin" / s / file)
    os.chmod(out / "bin" / s / file, 0o755)
shutil.copyfile(here / "koob.js", out / f"{name}.js")
os.chmod(out / f"{name}.js", 0o755)
(out / "README.md").write_text((here / "README.md").read_text().replace("@REPOSITORY@", repository))
for f in ["LICENSE-MIT", "LICENSE-APACHE", "GUIDE.md"]:
    shutil.copyfile(root / f, out / f)

# The licenses of everything that is part of the command.
nodes = {n["id"]: n for n in about["resolve"]["nodes"]}
todo, used = [me["id"]], set()
while todo:
    n = todo.pop()
    if n not in used:
        used.add(n)
        todo += [d["pkg"] for d in nodes[n]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
notes = [f"{name} contains the font Inter:\n\n" + (root / "src/font-license.txt").read_text()]
for p in sorted((p for p in about["packages"] if p["id"] in used - {me["id"]}), key=lambda p: (p["name"], p["version"])):
    folder = pathlib.Path(p["manifest_path"]).parent
    texts = [f for f in sorted(folder.iterdir()) if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"))]
    notes.append(f"{p['name']} {p['version']}, {p['license']}\n{p['repository'] or ''}\n\n" + "\n\n".join(f.read_text(errors="replace") for f in texts))
(out / "THIRD-PARTY.txt").write_text(("\n\n" + "=" * 80 + "\n\n").join(notes))

package = {
    "name": name,
    "version": me["version"],
    "description": me["description"],
    "keywords": me["keywords"],
    "license": me["license"],
    "repository": {"type": "git", "url": f"git+{repository}.git"},
    "homepage": f"{repository}#readme",
    "bin": {name: f"{name}.js"},
    "engines": {"node": ">=18"},
    "os": sorted({s.split("-")[0] for s in systems}),
    "cpu": sorted({s.split("-")[1] for s in systems}),
}
(out / "package.json").write_text(json.dumps(package, indent=2) + "\n")
print(f"{name} {me['version']} for {', '.join(systems)}")
