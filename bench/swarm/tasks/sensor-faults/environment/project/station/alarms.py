class Alarm:
    def __init__(self, limit, margin, silence):
        self._limit, self._margin, self._silence = limit, margin, silence
        self._is_on = self._is_lost = False
        self._last = None

    def see(self, time, value):
        if value is None:
            if self._last is None:
                return None
            if not self._is_lost and time - self._last > self._silence:
                self._is_lost = True
                return "lost"
            return None
        was_lost, self._is_lost, self._last = self._is_lost, False, time
        if not self._is_on and value < self._limit:
            self._is_on = True
            return "on"
        if self._is_on and value >= self._limit:
            self._is_on = False
            return "off"
        return "back" if was_lost else None
