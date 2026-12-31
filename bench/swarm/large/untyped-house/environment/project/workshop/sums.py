def _checked(a):
    if not a or not a[0] or any(len(row) != len(a[0]) for row in a):
        raise ValueError("not a matrix")
    return len(a), len(a[0])


class Sums:
    def __init__(self, a):
        self._rows, self._columns = _checked(a)
        self._sums = [[0] * (self._columns + 1)]
        for row in a:
            above, line, now = self._sums[-1], [0], 0
            for at, value in enumerate(row, 1):
                now += value
                line.append(above[at] + now)
            self._sums.append(line)

    def total(self, top, left, bottom, right):
        if not (0 <= top <= bottom < self._rows and 0 <= left <= right < self._columns):
            raise IndexError("no such rectangle")
        s = self._sums
        return s[bottom + 1][right + 1] - s[top][right + 1] - s[bottom + 1][left] + s[top][left]


def largest(a):
    rows, columns = _checked(a)
    best = None
    for top in range(rows):
        line = [0] * columns
        for bottom in range(top, rows):
            line = [value + more for value, more in zip(line, a[bottom])]
            now, left = 0, 0
            for right, value in enumerate(line):
                # A start with a sum of 0 behind it is kept, so that the smallest corner wins.
                if now < 0 or right == 0:
                    now, left = value, right
                else:
                    now += value
                found = (-now, (top, left, bottom, right))
                if best is None or found < best:
                    best = found
    return -best[0], best[1]


def row_with_most(a):
    _checked(a)
    sums = [sum(row) for row in a]
    return sums.index(max(sums))
