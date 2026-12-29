"""Find Python checks with no path from the runner or a workflow."""
import ast
import pathlib

tests = pathlib.Path(__file__).resolve().parent
files = {p.name for p in tests.glob("*.py")}
workflows = (tests.parent / ".github/workflows").glob("*.yml")
commands = "\n".join(path.read_text(encoding="utf-8") for path in workflows)
pending = {"run.py"} | {name for name in files if f"tests/{name}" in commands}
seen = set()

while pending:
    name = pending.pop()
    seen.add(name)
    code = ast.parse((tests / name).read_text(encoding="utf-8"))
    used = set()
    for node in ast.walk(code):
        if isinstance(node, ast.Import):
            used.update(f"{item.name}.py" for item in node.names)
        if isinstance(node, ast.ImportFrom):
            used.add(f"{node.module}.py")
        if isinstance(node, ast.Constant) and isinstance(node.value, str) and node.value.endswith(".py"):
            used.add(pathlib.PurePosixPath(node.value).name)
        if (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
                and node.func.attr == "glob" and node.args and isinstance(node.args[0], ast.Constant)):
            pattern = node.args[0].value
            if isinstance(pattern, str) and pattern.endswith(".py"):
                used.update(p.name for p in tests.glob(pattern))
    pending.update((used & files) - seen)

# Comparing two revisions requires a second compiler supplied by the caller.
missing = files - seen - {"impact_compare.py"}
assert not missing, f"No test runner calls {', '.join(sorted(missing))}"
print(f"{len(seen)} Python files reachable from the runner or workflows")
