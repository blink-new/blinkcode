class Bowling:
    def __init__(self):
        self._rolls = []

    def _starts(self, rolls):
        """Where each frame begins, and the pins that stand for the next ball (None: it is over)."""
        starts, at = [], 0
        for frame in range(1, 11):
            starts.append(at)
            if at >= len(rolls):
                return starts, 10
            first = rolls[at]
            if frame < 10:
                if first == 10:
                    at += 1
                    continue
                if at + 1 >= len(rolls):
                    return starts, 10 - first
                at += 2
                continue
            last = rolls[at:]
            if len(last) == 1:
                return starts, 10 if first == 10 else 10 - first
            if len(last) == 2 and sum(last) >= 10:
                return starts, 10 if sum(last) in (10, 20) and (first < 10 or last[1] == 10) else 10 - last[1]
        return starts, None

    @property
    def is_over(self):
        return self._starts(self._rolls)[1] is None

    @property
    def frame(self):
        starts, standing = self._starts(self._rolls)
        return None if standing is None else len(starts)

    def roll(self, pins):
        standing = self._starts(self._rolls)[1]
        if standing is None or type(pins) is not int or not 0 <= pins <= standing:
            raise ValueError(f"{pins} pins can't fall now")
        self._rolls.append(pins)

    def frames(self):
        return self._sums(self._rolls)

    def _sums(self, rolls):
        sums, total = [], 0
        for at in self._starts(rolls)[0]:
            size = 3 if sum(rolls[at:at + 2]) >= 10 else 2
            balls = rolls[at:at + size]
            if len(balls) < size:
                break
            total += sum(balls)
            sums.append(total)
        return sums

    def score(self):
        return (self.frames() or [0])[-1]

    def best_possible(self):
        rolls = list(self._rolls)
        while (standing := self._starts(rolls)[1]) is not None:
            rolls.append(standing)
        return self._sums(rolls)[-1]
