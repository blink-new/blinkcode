class Heating:
    def __init__(self, plan, low=7.0, swing=0.5):
        self._steps = sorted((day * 1440 + minute, degrees) for day, some in plan.items() for minute, degrees in some)
        if any(not 0 <= minute < 1440 for some in plan.values() for minute, _ in some) or set(plan) - set(range(7)):
            raise ValueError("no such time")
        self._low, self._swing = low, swing
        self._boost, self._away = None, None
        self._is_on, self._last = False, None

    def wanted(self, weekday, minute):
        if not self._steps:
            return self._low
        now = weekday * 1440 + minute
        before = [degrees for at, degrees in self._steps if at <= now]
        return before[-1] if before else self._steps[-1][1]

    def boost(self, degrees, now, seconds):
        if seconds <= 0:
            raise ValueError("a boost takes some time")
        self._boost = (degrees, now + seconds)

    def away(self, until):
        self._away = until

    def _target(self, now, weekday, minute):
        if self._away is not None and now < self._away:
            return self._low
        if self._boost and now < self._boost[1]:
            return self._boost[0]
        return self.wanted(weekday, minute)

    def update(self, now, weekday, minute, measured):
        target = self._target(now, weekday, minute)
        if measured is None:
            if self._last is None or now - self._last[0] >= 600:
                self._is_on = self._last is not None and self._last[1] < self._low < target
            return self._is_on
        self._last = (now, measured)
        if measured < self._low or measured < target - self._swing:
            self._is_on = True
        elif measured >= target + self._swing:
            self._is_on = False
        return self._is_on
