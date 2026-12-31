#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/matrix/basics.py <<'END_OF_FILE'
def _size(a):
    if not a or not a[0] or any(len(row) != len(a[0]) for row in a):
        raise ValueError("not a matrix")
    return len(a), len(a[0])


def multiply(a, b):
    if _size(a)[1] != _size(b)[0]:
        raise ValueError("the sizes don't fit")
    columns = list(zip(*b))
    return [[sum(x * y for x, y in zip(row, column)) for column in columns] for row in a]


def transpose(a):
    _size(a)
    return [list(column) for column in zip(*a)]


def add(a, b):
    if _size(a) != _size(b):
        raise ValueError("the sizes don't fit")
    return [[x + y for x, y in zip(one, two)] for one, two in zip(a, b)]


def identity(size):
    if size < 1:
        raise ValueError("no such size")
    return [[int(x == y) for x in range(size)] for y in range(size)]


def power(a, n):
    rows, columns = _size(a)
    if rows != columns or n < 0:
        raise ValueError("no such power")
    result = identity(rows)
    while n:
        if n & 1:
            result = multiply(result, a)
        n >>= 1
        if n:
            a = multiply(a, a)
    return result


def turn(a, times=1):
    _size(a)
    a = [list(row) for row in a]
    for _ in range(times % 4):
        a = [list(column) for column in zip(*a[::-1])]
    return a


def spiral(a):
    _size(a)
    a, out = [list(row) for row in a], []
    while a:
        out += a.pop(0)
        a = [list(column) for column in zip(*a)][::-1]
    return out
END_OF_FILE
cat > /app/matrix/solving.py <<'END_OF_FILE'
from fractions import Fraction


def _checked(a, square=True):
    if not a or not a[0] or any(len(row) != len(a[0]) for row in a) or square and len(a) != len(a[0]):
        raise ValueError("the sizes don't fit")
    return [[Fraction(value) for value in row] for row in a]


def _reduce(rows, columns):
    """Clears column after column. Gives how many had something to clear with, and the factor."""
    at, factor = 0, Fraction(1)
    for column in range(columns):
        best = next((row for row in range(at, len(rows)) if rows[row][column]), None)
        if best is None:
            factor = Fraction(0)
            continue
        if best != at:
            rows[at], rows[best], factor = rows[best], rows[at], -factor
        lead = rows[at][column]
        factor *= lead
        rows[at] = [value / lead for value in rows[at]]
        for row in range(len(rows)):
            if row != at and rows[row][column]:
                times = rows[row][column]
                rows[row] = [value - times * own for value, own in zip(rows[row], rows[at])]
        at += 1
        if at == len(rows):
            break
    return at, factor


def solve(a, b):
    rows = _checked(a)
    if len(b) != len(rows):
        raise ValueError("the sizes don't fit")
    rows = [[*row, Fraction(value)] for row, value in zip(rows, b)]
    if _reduce(rows, len(a))[0] < len(a):
        raise ValueError("there is no single answer")
    return [row[-1] for row in rows]


def determinant(a):
    rows = _checked(a)
    found, factor = _reduce(rows, len(a))
    result = factor if found == len(a) else Fraction(0)
    return result.numerator if result.denominator == 1 else result


def inverse(a):
    size = len(a)
    rows = [row + [Fraction(int(x == y)) for x in range(size)] for y, row in enumerate(_checked(a))]
    if _reduce(rows, size)[0] < size:
        raise ValueError("there is no inverse")
    return [row[size:] for row in rows]


def rank(a):
    return _reduce(_checked(a, square=False), len(a[0]))[0]
END_OF_FILE
cat > /app/matrix/grids.py <<'END_OF_FILE'
def _checked(grid):
    if not grid or not grid[0] or any(len(row) != len(grid[0]) for row in grid):
        raise ValueError("not a grid")
    return len(grid), len(grid[0])


def _around(grid, start, fits):
    rows, columns = _checked(grid)
    seen, waiting = {start: 0}, [start]
    for row, column in waiting:
        for place in ((row - 1, column), (row + 1, column), (row, column - 1), (row, column + 1)):
            if 0 <= place[0] < rows and 0 <= place[1] < columns and place not in seen:
                if fits(grid[place[0]][place[1]]):
                    seen[place] = seen[row, column] + 1
                    waiting.append(place)
    return seen


def islands(grid, land="#"):
    rows, columns = _checked(grid)
    seen, sizes = set(), []
    for place in ((row, column) for row in range(rows) for column in range(columns)):
        if place not in seen and grid[place[0]][place[1]] == land:
            piece = _around(grid, place, lambda sign: sign == land)
            seen.update(piece)
            sizes.append(len(piece))
    return sorted(sizes, reverse=True)


def path_length(grid, wall="#"):
    _checked(grid)
    ends = []
    for wanted in "SE":
        places = [(at, row.index(wanted)) for at, row in enumerate(grid) if wanted in row]
        if len(places) != 1 or grid[places[0][0]].count(wanted) != 1:
            raise ValueError(f"there must be one {wanted}")
        ends += places
    return _around(grid, ends[0], lambda sign: sign != wall).get(ends[1])


def life(grid, rounds=1):
    rows, columns = _checked(grid)
    for _ in range(rounds):
        alive = {(y, x) for y in range(rows) for x in range(columns) if grid[y][x] == "#"}

        def next_sign(y, x):
            near = sum((y + dy, x + dx) in alive for dy in (-1, 0, 1) for dx in (-1, 0, 1) if dy or dx)
            return "#" if near == 3 or near == 2 and (y, x) in alive else "."

        grid = ["".join(next_sign(y, x) for x in range(columns)) for y in range(rows)]
    return list(grid)


def fill(grid, row, column, sign):
    rows, columns = _checked(grid)
    if not (0 <= row < rows and 0 <= column < columns):
        raise IndexError("outside the grid")
    old = grid[row][column]
    piece = _around(grid, (row, column), lambda other: other == old)
    return ["".join(sign if (y, x) in piece else grid[y][x] for x in range(columns)) for y in range(rows)]
END_OF_FILE
cat > /app/matrix/sums.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/matrix/squares.py <<'END_OF_FILE'
def is_magic(a):
    size = len(a)
    if any(len(row) != size for row in a) or sorted(x for row in a for x in row) != list(range(1, size * size + 1)):
        return False
    lines = [*a, *zip(*a), [a[at][at] for at in range(size)], [a[at][-1 - at] for at in range(size)]]
    return size > 0 and len({sum(line) for line in lines}) == 1


def _odd(size):
    a, row, column = [[0] * size for _ in range(size)], 0, size // 2
    for number in range(1, size * size + 1):
        a[row][column] = number
        up, right = (row - 1) % size, (column + 1) % size
        row, column = (up, right) if not a[up][right] else ((row + 1) % size, column)
    return a


def magic(size):
    if size < 1 or size == 2:
        raise ValueError("there is none of this size")
    if size % 2:
        return _odd(size)
    if size % 4 == 0:
        most = size * size + 1
        return [
            [
                most - (y * size + x + 1) if (y % 4 in (0, 3)) == (x % 4 in (0, 3)) else y * size + x + 1
                for x in range(size)
            ]
            for y in range(size)
        ]
    half = size // 2
    small, step, quarter = _odd(half), half * half, (size - 2) // 4
    a = [[0] * size for _ in range(size)]
    for y in range(half):
        for x in range(half):
            a[y][x], a[y + half][x + half] = small[y][x], small[y][x] + step
            a[y][x + half], a[y + half][x] = small[y][x] + 2 * step, small[y][x] + 3 * step
    for y in range(half):
        left = range(1, quarter + 1) if y == half // 2 else range(quarter)
        for x in [*left, *range(size - quarter + 1, size)]:
            a[y][x], a[y + half][x] = a[y + half][x], a[y][x]
    return a


def is_latin(a):
    size = len(a)
    if not size or any(len(row) != size for row in a):
        return False
    wanted = set(a[0])
    return len(wanted) == size and all(set(line) == wanted for line in [*a, *zip(*a)])


def solve_sudoku(rows):
    if len(rows) != 9 or any(len(row) != 9 or set(row) - set("0123456789.") for row in rows):
        raise ValueError("not a sudoku")
    cells = [[0 if sign in "0." else int(sign) for sign in row] for row in rows]
    used = {(kind, at): set() for kind in "rcb" for at in range(9)}

    def groups(y, x):
        return used["r", y], used["c", x], used["b", y // 3 * 3 + x // 3]

    for y in range(9):
        for x in range(9):
            if cells[y][x]:
                if any(cells[y][x] in group for group in groups(y, x)):
                    return None
                for group in groups(y, x):
                    group.add(cells[y][x])

    def go():
        best = None
        for y in range(9):
            for x in range(9):
                if not cells[y][x]:
                    fits = set(range(1, 10)).difference(*groups(y, x))
                    if best is None or len(fits) < len(best[2]):
                        best = (y, x, fits)
        if best is None:
            return True
        y, x, fits = best
        for digit in fits:
            cells[y][x] = digit
            for group in groups(y, x):
                group.add(digit)
            if go():
                return True
            for group in groups(y, x):
                group.discard(digit)
        cells[y][x] = 0
        return False

    return ["".join(map(str, row)) for row in cells] if go() else None
END_OF_FILE
