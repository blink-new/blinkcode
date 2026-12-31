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
