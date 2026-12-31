_VALUES = {
    letter: value
    for value, letters in {1: "AEILNORSTU", 2: "DG", 3: "BCMP", 4: "FHVWY", 5: "K", 8: "JX", 10: "QZ"}.items()
    for letter in letters
}


class Board:
    def __init__(self, words):
        self._words = {word.upper() for word in words}
        self._cells = {}

    def play(self, word, x, y, way):
        word = word.upper()
        if way not in ("right", "down") or word not in self._words or len(word) < 2:
            raise ValueError(f"{word} can't be laid")
        dx, dy = (1, 0) if way == "right" else (0, 1)
        laid = {(x + at * dx, y + at * dy): letter for at, letter in enumerate(word)}
        new = {place for place in laid if place not in self._cells}
        if any(self._cells[place] != laid[place] for place in laid if place not in new):
            raise ValueError("another letter lies there")
        if not new or self._cells and len(new) == len(laid):
            raise ValueError("it must use a letter that lies there, and lay one")
        cells = self._cells | laid
        made = [self._row(cells, x, y, dx, dy)]
        made += [self._row(cells, *place, dy, dx) for place in sorted(new)]
        if made[0] != word or any(len(row) > 1 and row not in self._words for row in made):
            raise ValueError("a row is no word")
        self._cells = cells
        points = sum(_VALUES[letter] for row in made if len(row) > 1 for letter in row)
        return points + (50 if len(new) >= 7 else 0)

    @staticmethod
    def _row(cells, x, y, dx, dy):
        while (x - dx, y - dy) in cells:
            x, y = x - dx, y - dy
        row = ""
        while (x, y) in cells:
            row, x, y = row + cells[x, y], x + dx, y + dy
        return row

    def rows(self):
        if not self._cells:
            return []
        xs, ys = [x for x, _ in self._cells], [y for _, y in self._cells]
        return [
            "".join(self._cells.get((x, y), ".") for x in range(min(xs), max(xs) + 1))
            for y in range(min(ys), max(ys) + 1)
        ]
