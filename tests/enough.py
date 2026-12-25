"""How long a random test goes on: until its time is over and it has done enough to say something."""
import sys, time

# A busy computer gets this many seconds more to reach the least.
LONGER = 240


class Enough:
    def __init__(self, seconds, **least):
        self.end, self.least = time.time() + seconds, least

    def more(self, **done):
        """The keys are those of the least."""
        now, missing = time.time(), [f"{done[k]} {k.replace('_', ' ')} of at least {n}" for k, n in self.least.items() if done[k] < n]
        if now > self.end + LONGER and missing:
            sys.exit("this tested too little: " + ", ".join(missing))
        return now < self.end or bool(missing)

    def __str__(self):
        return "(at least " + ", ".join(f"{n} {k.replace('_', ' ')}" for k, n in self.least.items()) + ")"
