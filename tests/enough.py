"""How long a random test goes on: until its time is over and it has done enough to say something."""
import atexit, itertools, os, shutil, sys, tempfile, time

# A busy computer gets this many seconds more to reach the least.
LONGER = 240


class Enough:
    def __init__(self, seconds, *, env=os.environ, **least):
        self.end, self.least = time.time() + seconds, least
        self.env = env
        # Cut two out of three programs into pieces, as for large ones. The same seed does the same.
        self.pieces = itertools.cycle([None, "1", "30"])
        # What is kept of them must not fill the folder of who runs this.
        env["XDG_CACHE_HOME"] = tempfile.mkdtemp()
        atexit.register(shutil.rmtree, env["XDG_CACHE_HOME"], ignore_errors=True)

    def more(self, **done):
        """The keys are those of the least."""
        self.env.pop("PIECE", None)
        if size := next(self.pieces):
            self.env["PIECE"] = size
        now, missing = time.time(), [f"{done[k]} {k.replace('_', ' ')} of at least {n}" for k, n in self.least.items() if done[k] < n]
        if now > self.end + LONGER and missing:
            sys.exit("this tested too little: " + ", ".join(missing))
        return now < self.end or bool(missing)

    def __str__(self):
        return "(at least " + ", ".join(f"{n} {k.replace('_', ' ')}" for k, n in self.least.items()) + ")"
