import re


class Fleet:
    def __init__(self, size, ships):
        if not 1 <= size <= 26:
            raise ValueError("no such board")
        self._size, self._ships, self._shots = size, {}, set()
        taken = set()
        for name, (first, length, way) in ships.items():
            x, y = self._place(first)
            if length < 1 or way not in ("right", "down"):
                raise ValueError(f"{name} can't be placed")
            cells = {(x + at, y) if way == "right" else (x, y + at) for at in range(length)}
            around = {(a + dx, b + dy) for a, b in cells for dx in (-1, 0, 1) for dy in (-1, 0, 1)}
            if around & taken or max(max(cell) for cell in cells) >= size:
                raise ValueError(f"{name} can't be placed")
            taken |= cells
            self._ships[name] = cells

    def _place(self, square):
        found = re.fullmatch(r"([A-Z])([1-9][0-9]?)", square)
        if not found:
            raise ValueError(f"there is no square {square!r}")
        x, y = ord(found[1]) - 65, int(found[2]) - 1
        if x >= self._size or y >= self._size:
            raise ValueError(f"{square} is outside")
        return x, y

    def _is_over(self):
        return all(cells <= self._shots for cells in self._ships.values())

    def shoot(self, square):
        cell = self._place(square)
        if cell in self._shots or self._is_over():
            raise ValueError(f"no shot at {square} now")
        self._shots.add(cell)
        for name, cells in self._ships.items():
            if cell in cells:
                if not cells <= self._shots:
                    return "hit"
                return "won" if self._is_over() else f"sunk {name}"
        return "miss"

    def sea(self, hidden=True):
        signs = {cell: "o" for cell in self._shots}
        for cells in self._ships.values():
            is_sunk = cells <= self._shots
            for cell in cells:
                if cell in self._shots:
                    signs[cell] = "#" if is_sunk else "x"
                elif not hidden:
                    signs[cell] = "S"
        return ["".join(signs.get((x, y), ".") for x in range(self._size)) for y in range(self._size)]
