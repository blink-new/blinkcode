from collections import deque


class Bucket:
    def __init__(self, rate, size, clock):
        if rate <= 0 or size < 1:
            raise ValueError("rate and size must be above zero")
        self._rate, self._size, self._clock = rate, size, clock
        self._left, self._last = size, clock()

    def _fill(self):
        now = self._clock()
        self._left = min(self._size, self._left + max(0, now - self._last) * self._rate)
        self._last = max(now, self._last)

    def take(self, count=1):
        self._fill()
        if self._left + 1e-9 < count:
            return False
        self._left -= count
        return True

    def wait(self, count=1):
        self._fill()
        if count > self._size:
            return None
        return max(0, (count - self._left) / self._rate)


class Window:
    def __init__(self, limit, seconds, clock):
        self._limit, self._seconds, self._clock, self._calls = limit, seconds, clock, deque()

    def take(self):
        now = self._clock()
        while self._calls and self._calls[0] <= now - self._seconds:
            self._calls.popleft()
        if len(self._calls) >= self._limit:
            return False
        self._calls.append(now)
        return True


def backoff(attempt, base=1, most=60, random=None):
    if attempt < 1:
        raise ValueError("tries count from 1")
    wait = base
    for _ in range(attempt - 1):
        if wait >= most or wait == 0:
            break
        wait *= 2
    wait = min(wait, most)
    return wait * random() if random else wait
