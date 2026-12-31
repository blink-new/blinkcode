#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/games/poker.py <<'END_OF_FILE'
from collections import Counter
from itertools import combinations

_RANKS = "23456789TJQKA"
_NAMES = [
    "high card", "pair", "two pairs", "three of a kind", "straight", "flush", "full house",
    "four of a kind", "straight flush",
]


def _check(cards, least=5, most=7):
    cards = list(cards)
    if not least <= len(cards) <= most or len(set(cards)) != len(cards):
        raise ValueError("wrong number of cards, or one of them twice")
    for card in cards:
        if len(card) != 2 or card[0] not in _RANKS or card[1] not in "CDHS":
            raise ValueError(f"there is no card {card!r}")
    return cards


def _value(hand):
    counts = Counter(_RANKS.index(card[0]) for card in hand)
    ranks = sorted(counts, key=lambda rank: (-counts[rank], -rank))
    shape = tuple(counts[rank] for rank in ranks)
    is_flush = len({card[1] for card in hand}) == 1
    is_straight = len(ranks) == 5 and ranks[0] - ranks[4] == 4
    if ranks == [12, 3, 2, 1, 0]:
        is_straight, ranks = True, [3, 2, 1, 0, -1]
    if is_straight or is_flush:
        kind = 8 if is_straight and is_flush else 5 if is_flush else 4
    else:
        kind = {(4, 1): 7, (3, 2): 6, (3, 1, 1): 3, (2, 2, 1): 2, (2, 1, 1, 1): 1}.get(shape, 0)
    return kind, ranks


def name(hand):
    return _NAMES[_value(_check(hand, most=5))[0]]


def best(cards):
    return list(max(combinations(_check(cards), 5), key=_value))


def winners(hands):
    every = [card for cards in hands.values() for card in cards]
    if not hands or len(set(every)) != len(every):
        raise ValueError("no hands, or a card is there twice")
    values = {person: _value(best(cards)) for person, cards in hands.items()}
    highest = max(values.values())
    return sorted(person for person, value in values.items() if value == highest)
END_OF_FILE
cat > /app/games/bowling.py <<'END_OF_FILE'
class Bowling:
    def __init__(self):
        self._rolls = []

    def _starts(self, rolls):
        """Where each frame begins, and the pins that stand for the next ball (None: it is over)."""
        starts, at = [], 0
        for frame in range(1, 11):
            starts.append(at)
            if at >= len(rolls):
                return starts, 10
            first = rolls[at]
            if frame < 10:
                if first == 10:
                    at += 1
                    continue
                if at + 1 >= len(rolls):
                    return starts, 10 - first
                at += 2
                continue
            last = rolls[at:]
            if len(last) == 1:
                return starts, 10 if first == 10 else 10 - first
            if len(last) == 2 and sum(last) >= 10:
                return starts, 10 if sum(last) in (10, 20) and (first < 10 or last[1] == 10) else 10 - last[1]
        return starts, None

    @property
    def is_over(self):
        return self._starts(self._rolls)[1] is None

    @property
    def frame(self):
        starts, standing = self._starts(self._rolls)
        return None if standing is None else len(starts)

    def roll(self, pins):
        standing = self._starts(self._rolls)[1]
        if standing is None or type(pins) is not int or not 0 <= pins <= standing:
            raise ValueError(f"{pins} pins can't fall now")
        self._rolls.append(pins)

    def frames(self):
        return self._sums(self._rolls)

    def _sums(self, rolls):
        sums, total = [], 0
        for at in self._starts(rolls)[0]:
            size = 3 if sum(rolls[at:at + 2]) >= 10 else 2
            balls = rolls[at:at + size]
            if len(balls) < size:
                break
            total += sum(balls)
            sums.append(total)
        return sums

    def score(self):
        return (self.frames() or [0])[-1]

    def best_possible(self):
        rolls = list(self._rolls)
        while (standing := self._starts(rolls)[1]) is not None:
            rolls.append(standing)
        return self._sums(rolls)[-1]
END_OF_FILE
cat > /app/games/fleet.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/games/rows.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/games/words.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/games/codes.py <<'END_OF_FILE'
from collections import Counter
from itertools import product


def judge(secret, guess):
    if len(secret) != len(guess):
        raise ValueError("the lengths differ")
    right = sum(a == b for a, b in zip(secret, guess))
    return right, sum((Counter(secret) & Counter(guess)).values()) - right


def possible(colors, length, guesses):
    codes = ("".join(code) for code in product(sorted(colors), repeat=length))
    return [code for code in codes if all(judge(code, guess) == answer for guess, answer in guesses)]


def next_guess(colors, length, guesses):
    codes = possible(colors, length, guesses)
    if not codes:
        raise ValueError("no code fits")
    return min(codes, key=lambda guess: max(Counter(judge(code, guess) for code in codes).values()))


def play(colors, secret):
    if not set(secret) <= set(colors) or not secret:
        raise ValueError("the secret has other colors")
    size = len(secret)
    first, second = (sorted(colors) * 2)[:2] if len(colors) > 1 else (colors, colors)
    guess, guesses = first * (size // 2) + second * (size - size // 2), []
    while True:
        guesses.append((guess, judge(secret, guess)))
        if guess == secret:
            return [guess for guess, _ in guesses]
        guess = next_guess(colors, size, guesses)
END_OF_FILE
