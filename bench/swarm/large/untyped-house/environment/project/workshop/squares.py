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
