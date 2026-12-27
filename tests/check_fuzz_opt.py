"""An optimized run stopping early must fail the comparison in fuzz_opt.py."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

with tempfile.TemporaryDirectory() as folder:
    compiler = Path(folder, "koob")
    compiler.write_text("""#!/bin/sh
if [ "$1" = build ]; then
    printf '#!/bin/sh\\necho first\\n' > "$4"
    chmod +x "$4"
    exit 0
fi
echo first
if [ -z "$SKIP_OPTIMIZER" ]; then
    echo 'ran out of memory. A program may use 1 GB here.' >&2
    exit 1
fi
""")
    compiler.chmod(0o755)
    result = subprocess.run([sys.executable, Path(__file__).with_name("fuzz_opt.py"), compiler, "1", "0"],
                            text=True, capture_output=True, timeout=30, env={**os.environ, "TMPDIR": folder})
    assert result.returncode != 0 and "optimized differs" in result.stderr, result
