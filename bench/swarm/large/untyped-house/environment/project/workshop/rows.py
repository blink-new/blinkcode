class Rows:
    def __init__(self, width, height, wanted, drops=False):
        if min(width, height, wanted) < 1:
            raise ValueError("no such game")
        self._width, self._height, self._wanted, self._drops = width, height, wanted, drops
        self._cells, self._moves, self._is_over = {}, [], False

    @property
    def turn(self):
        return None if self._is_over else "XO"[len(self._moves) % 2]

    def _target(self, column, row):
        if self._drops:
            if row is not None or not 0 <= column < self._width:
                raise ValueError("no such place")
            row = next((y for y in range(self._height - 1, -1, -1) if (column, y) not in self._cells), -1)
        if row is None or not (0 <= column < self._width and 0 <= row < self._height):
            raise ValueError("no such place")
        if (column, row) in self._cells:
            raise ValueError("the place is taken")
        return column, row

    def _wins(self, place, sign):
        def count(dx, dy):
            (x, y), found = place, 0
            while self._cells.get((x + dx, y + dy)) == sign:
                x, y, found = x + dx, y + dy, found + 1
            return found

        return any(
            count(dx, dy) + count(-dx, -dy) + 1 >= self._wanted for dx, dy in ((1, 0), (0, 1), (1, 1), (1, -1))
        )

    def play(self, column, row=None):
        if self._is_over:
            raise ValueError("the game is over")
        place, sign = self._target(column, row), self.turn
        self._cells[place] = sign
        self._moves.append(place)
        won = self._wins(place, sign)
        self._is_over = won or len(self._moves) == self._width * self._height
        return "won" if won else "draw" if self._is_over else None

    def undo(self):
        if not self._moves:
            raise ValueError("there is nothing to take back")
        del self._cells[self._moves.pop()]
        self._is_over = False

    def board(self):
        return ["".join(self._cells.get((x, y), ".") for x in range(self._width)) for y in range(self._height)]

    def winning_moves(self):
        if self._is_over:
            return []
        found = []
        for x in range(self._width):
            for y in [None] if self._drops else range(self._height):
                try:
                    place = self._target(x, y)
                except ValueError:
                    continue
                if self._wins(place, self.turn):
                    found.append(place)
        return sorted(found)
