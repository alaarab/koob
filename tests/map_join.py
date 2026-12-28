"""Two clean branches can pick the same tag, id or name in different files."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
ext = compiler.stem

with tempfile.TemporaryDirectory() as folder:
    repo = Path(folder)
    root = repo / "one project"
    root.mkdir()

    def git(*args):
        return subprocess.check_output(["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                                        "-c", "commit.gpgSign=false", *args], cwd=repo, text=True).strip()

    def commit():
        git("add", ".")
        git("commit", "-qm", "fixture")

    def join(left, right, ok, *expected):
        run = subprocess.run([compiler, "map", root, "--join", left, right],
                             text=True, capture_output=True, timeout=10)
        out = run.stdout + run.stderr
        assert (run.returncode == 0) == ok and all(s in out for s in expected), out

    git("init", "-q", "-b", "base")
    common = root / f"common.{ext}"
    cases = ["A", "B", "C", "D", "E", "F", "G", "H"]
    def write_cases(before, after):
        values = ",\n".join(before + cases + after)
        common.write_text(f"type Row = {{ id: string }}\nenum State {{\n{values}\n}}\n")
    write_cases([], [])
    for name in ["a", "b"]:
        (root / f"{name}.{ext}").write_text(f"const {name}_TAG = {1 if name == 'a' else 2}\n")
    commit()
    for branch, name in [("left", "a"), ("right", "b")]:
        git("checkout", "-qb", branch, "base")
        # The same enum case at opposite ends of the declaration.
        write_cases(["Extra"] if name == "a" else [], ["Extra"] if name == "b" else [])
        (root / f"{name}.{ext}").write_text(f"""const {name}_TAG = 17
function row(): Row {{
  return {{ id: "desk" }}
}}
""")
        commit()
    join("left", "right", False, "case State.Extra", "tag 17", 'id "desk"', "name row",
         f"a.{ext}:1", f"b.{ext}:1", f"a.{ext}:2", f"b.{ext}:2", f"a.{ext}:3", f"b.{ext}:3")
    join("base", "right", True, "no collisions")
    # Different constant tables can assign the same id, even inside a list.
    for branch, name in [("first", "a"), ("second", "b")]:
        git("checkout", "-qb", branch, "base")
        (root / f"{name}.{ext}").write_text(f"""const {name}_ROWS: Row[] = [
  {{ id: "seat" }}
]
""")
        commit()
    join("first", "second", False, 'id "seat"', f"a.{ext}:2 (a_ROWS)", f"b.{ext}:2 (b_ROWS)")
    join("first", "left", True, "no collisions")
    git("checkout", "-qb", "other", "base")
    write_cases([], ["Different"])
    (root / f"b.{ext}").write_text("""const b_TAG = 19
// const other_TAG = 17
function other(): Row { return { id: "chair" } }
""")
    (repo / f"outside.{ext}").write_text("const OUT_TAG = 17\n")
    commit()
    # Local edits and pre-existing cases shared by both tips do not count.
    (root / f"broken.{ext}").write_text("/*")
    join("left", "other", True, "no collisions")
    join("left", "--help", False, "revision")
    commit()
    join("left", "other", False, f"broken.{ext}:1")
    assert git("status", "--porcelain") == ""
    assert git("branch", "--show-current") == "other"
