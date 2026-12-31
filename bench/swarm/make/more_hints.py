"""The hints of forty-eight more modules for the job `untyped-house`, in the form that `untyped.py` explains."""

from __future__ import annotations

ITERABLE = "from collections.abc import Iterable"
MAPPING = "from collections.abc import Mapping"
BOTH = "from collections.abc import Iterable, Mapping"

#: The folder that a small job keeps its modules in, where it isn't named like the job, and the modules.
FROM = {
    "calendar": ("dates", ("sheets", "spans", "feasts", "workdays")),
    "encoders": ("encoders", ("prefix", "ciphers", "numbers", "dumps", "runs", "bases")),
    "games": ("games", ("bowling", "fleet", "codes", "poker", "words", "rows")),
    "machines": ("machines", ("elevator", "vending", "heating", "alarmsystem")),
    "money": ("money", ("splitting", "writing", "loans", "taxes", "ledger")),
    "notebook": ("notebook", ("texts", "rendering")),
    "readers": ("readers", ("ini", "durations", "versions")),
    "text-tools": ("texttools", ("slugs", "wrapping", "distance", "roman", "tables")),
    "validators": ("validators", ("cards", "books", "accounts", "addresses", "passwords", "names")),
    "planning": ("planning", ("limits",)),
    "logs": ("logtools", ("joining",)),
    "shop-faults": ("shop", ("coupons", "stock", "shipping", "reviews", "invoices")),
}

#: What is written about modules whose small job only tells what is broken in them.
WORDS = {
    "coupons": "`Coupons(coupons)` knows codes and who used them. A coupon is `(\"percent\", 10)` or `(\"cents\", 500)`. "
    "`discount(person, total, codes)` gives the cents that the codes take off, one after the other, and marks them as "
    "used by this person. `CouponError` when one is unknown, or used already; then none is marked.",
    "stock": "`Stock(counts)` knows how many there are of each thing. `free(sku, but=None)` gives how many nobody has set "
    "aside, not counting what the order `but` holds. `reserve(order, items)` sets aside, or raises `OutOfStock`; "
    "`release(order)` gives back; `ship(order)` takes them out for good.",
    "shipping": "`price(zone, grams, total=0)` gives the cents that a parcel costs in an order over `total` cents. Zones "
    "are `home`, `islands` and `world`.",
    "reviews": "`rate(product, person, stars)` keeps the last stars of a person, from 1 to 5. `average(product)` gives the "
    "average with one digit, or nothing when nobody has rated it. `best(count)` gives the best products first.",
    "invoices": "`create(day, lines)` makes an invoice and gives its number, such as `2024-00001`. `listing(year)` gives "
    "the numbers of a year, `total(number)` the cents with tax.",
}

#: Where the text of the small job says something else than the kinds of things here.
CORRECTED = {
    "vending": ("`[name, price, count]`", "`(name, price, count)`"),
    "tables": ("`rows` is a list of lists; every cell", "`rows` are rows of cells; every cell"),
}

HINTS: dict[str, tuple[str, str, str, list[tuple[str, str]], str, str]] = {
    "sheets": (
        "A day is a `date`, everything else is a whole number or a text.",
        "",
        """
def month_sheet(year: int, month: int, first: int = 0) -> str:
def week_number(day: date) -> tuple[int, int]:
def week_days(year: int, week: int) -> list[date]:
def quarter(day: date, first_month: int = 1) -> tuple[int, int]:
""",
        [("    return tuple(day.isocalendar()[:2])\n", "    year, week, _ = day.isocalendar()\n    return year, week\n")],
        """
from datetime import date
sheet: str = month_sheet(2024, 2, first=6)
year, week = week_number(date(2024, 1, 1))
monday: date = week_days(year, week)[0]
ends, part = quarter(monday, 4)
total: int = year + week + ends + part
""",
        """
month_sheet(2024)
week_number("2024-01-01")
days: list[str] = week_days(2024, 1)
quarter(date(2024, 1, 1)).year
""",
    ),
    "spans": (
        "A day is a `date`, a count of months or years a whole number.",
        "",
        """
def age(born: date, today: date) -> int:
def add_months(day: date, months: int) -> date:
def months_between(a: date, b: date) -> int:
def describe(a: date, b: date) -> str:
""",
        [],
        """
from datetime import date
years: int = age(date(2000, 1, 1), date(2024, 5, 5)) + months_between(date(2024, 1, 1), date(2024, 3, 1))
later: date = add_months(date(2024, 1, 31), -1)
words: str = describe(later, date(2024, 1, 1))
""",
        """
age(date(2000, 1, 1))
add_months("2024-01-01", 1)
text: str = months_between(date(2024, 1, 1), date(2024, 2, 1))
describe(date(2024, 1, 1), date(2024, 2, 1)).days
""",
    ),
    "feasts": (
        "A day that comes back is a `date`, everything that is given is a whole number.",
        "",
        """
def easter(year: int) -> date:
def nth_weekday(year: int, month: int, weekday: int, nth: int) -> date:
def us_holidays(year: int) -> dict[date, str]:
""",
        [
            (
                "    for name, (month, day) in fixed.items():\n        days[date(year, month, day)] = name\n",
                "    for name, (month, at) in fixed.items():\n        days[date(year, month, at)] = name\n",
            ),
        ],
        """
from datetime import date
sunday: date = easter(2024)
last: date = nth_weekday(2024, 1, 0, -1)
name: str = us_holidays(2024)[date(2024, 7, 4)]
""",
        """
easter("2024")
nth_weekday(2024, 1, 0)
us_holidays(2024)["Christmas Day"]
count: int = us_holidays(2024)[date(2024, 7, 4)]
""",
    ),
    "workdays": (
        "A day is a `date`. Holidays can be anything that can be gone through once.",
        ITERABLE,
        """
def is_workday(day: date, holidays: Iterable[date] = ()) -> bool:
def add_workdays(day: date, count: int, holidays: Iterable[date] = ()) -> date:
def workdays_between(start: date, end: date, holidays: Iterable[date] = ()) -> int:
""",
        [("from datetime import timedelta\n", "from datetime import date, timedelta\n")],
        """
from datetime import date
day = date(2024, 1, 1)
fine: bool = is_workday(day, {day: "New Year"})
later: date = add_workdays(day, 5, (date(2024, 1, at) for at in (2, 3)))
count: int = workdays_between(day, later, [day])
""",
        """
is_workday("monday")
add_workdays(date(2024, 1, 1), 2, [1])
workdays_between(date(2024, 1, 1))
flag: str = is_workday(date(2024, 1, 1))
""",
    ),
    "prefix": (
        "A symbol is a text of one sign, a count and a length are whole numbers, and bits are a text of `0` and `1`. "
        "Counts and lengths are only read.",
        MAPPING,
        """
def lengths(counts: Mapping[str, int]) -> dict[str, int]:
def codes(lengths: Mapping[str, int]) -> dict[str, str]:
def encode(text: str) -> tuple[dict[str, int], str]:
def decode(lengths: Mapping[str, int], bits: str) -> str:
""",
        [
            ("    made, code, before = {}, 0, 0\n", "    made: dict[str, str] = {}\n    code, before = 0, 0\n"),
            (
                "    longest, out, code = max(lengths.values(), default=0), [], \"\"\n",
                "    longest, code = max(lengths.values(), default=0), \"\"\n    out: list[str] = []\n",
            ),
        ],
        """
from collections import Counter
from types import MappingProxyType
sizes: dict[str, int] = lengths(Counter("hello"))
one: str = codes(MappingProxyType({"a": 1, "b": 1}))["a"]
found, bits = encode("hello")
back: str = decode(found, bits) + bits + one
""",
        """
lengths(["a"])
codes({"a": "1"})
encode(b"abc")
decode({"a": 1}, 101)
encode("abc").bits
""",
    ),
    "ciphers": (
        "Everything is a text or a whole number, and `back` is yes or no.",
        "",
        """
def _move(letter: str, by: int) -> str:
def shift(text: str, by: int) -> str:
def vigenere(text: str, key: str, back: bool = False) -> str:
def _places(size: int, count: int) -> list[int]:
def rail(text: str, count: int) -> str:
def unrail(text: str, count: int) -> str:
def morse(text: str) -> str:
def unmorse(text: str) -> str:
""",
        [],
        """
secret: str = vigenere("abc", "key", back=True) + shift("a", 3) + rail("abc", 2)
plain: str = unmorse(morse("sos")) + unrail("abc", 2)
""",
        """
shift("abc", "3")
rail("abc")
morse(b"sos")
number: int = unmorse("...")
vigenere("abc", 5)
""",
    ),
    "numbers": (
        "Data are `bytes`. Reading gives the number and the place after it. Numbers to pack can be anything that can be "
        "gone through once.",
        ITERABLE,
        """
def write_uint(number: int) -> bytes:
def read_uint(data: bytes, at: int = 0) -> tuple[int, int]:
def write_int(number: int) -> bytes:
def read_int(data: bytes, at: int = 0) -> tuple[int, int]:
def pack_list(numbers: Iterable[int]) -> bytes:
def unpack_list(data: bytes) -> list[int]:
""",
        [
            (
                "    numbers = list(numbers)\n    out = write_uint(len(numbers))\n    if numbers:\n"
                "        out += write_int(numbers[0])\n    for before, after in zip(numbers, numbers[1:]):\n",
                "    every = list(numbers)\n    out = write_uint(len(every))\n    if every:\n"
                "        out += write_int(every[0])\n    for before, after in zip(every, every[1:]):\n",
            ),
            ("    numbers = []\n", "    numbers: list[int] = []\n"),
        ],
        """
data: bytes = pack_list(n * 2 for n in range(3)) + write_int(-5) + write_uint(3)
number, at = read_uint(data)
total: int = number + at + sum(unpack_list(data)) + read_int(data, 1)[0]
""",
        """
write_uint("5")
read_uint("5")
unpack_list([1, 2])
read_int(b"5").value
pack_list(5)
""",
    ),
    "dumps": (
        "Data are `bytes`, a dump is a text.",
        "",
        """
def _hex(row: bytes, width: int) -> str:
def dump(data: bytes, width: int = 16) -> str:
def undump(text: str) -> bytes:
""",
        [("    lines, before = [], None\n", "    lines: list[str] = []\n    before: bytes | None = None\n")],
        """
text: str = dump(b"hello", width=8)
back: bytes = undump(text)
""",
        """
dump("hello")
undump(b"00000000")
dump(b"hello", "8")
again: str = undump("")
""",
    ),
    "runs": (
        "`pack` and `unpack` take and give `bytes`, the other two texts.",
        "from collections.abc import Iterator",
        """
def pack(data: bytes) -> bytes:
def flush() -> None:
def unpack(packed: bytes) -> bytes:
def encode_runs(text: str) -> str:
def decode_runs(text: str) -> str:
""",
        [
            (
                "def _runs(items):\n",
                "def _runs[Items: (str, bytes)](items: Items) -> Iterator[tuple[Items, int]]:\n",
            ),
        ],
        """
small: bytes = pack(b"aaab") + unpack(b"0a")
text: str = encode_runs("aaab") + decode_runs("3ab")
""",
        """
pack("aaab")
unpack("0a")
encode_runs(b"aaab")
decode_runs(3)
wide: str = pack(b"aaab")
""",
    ),
    "bases": (
        "Data are `bytes`, what is written in a base is a text.",
        "",
        """
def encode58(data: bytes) -> str:
def decode58(text: str) -> bytes:
def encode32(data: bytes) -> str:
def decode32(text: str) -> bytes:
""",
        [],
        """
word: str = encode58(b"abc") + encode32(b"abc")
data: bytes = decode58(word) + decode32("AB")
""",
        """
encode58("abc")
decode58(b"abc")
encode32([1, 2])
text: str = decode32("AB")
""",
    ),
    "bowling": (
        "Pins, points and frames are whole numbers. There is no frame when the game is over.",
        "",
        """
def __init__(self) -> None:
def _starts(self, rolls: list[int]) -> tuple[list[int], int | None]:
def is_over(self) -> bool:
def frame(self) -> int | None:
def roll(self, pins: int) -> None:
def frames(self) -> list[int]:
def _sums(self, rolls: list[int]) -> list[int]:
def score(self) -> int:
def best_possible(self) -> int:
""",
        [
            ("        self._rolls = []\n", "        self._rolls: list[int] = []\n"),
            ("        starts, at = [], 0\n", "        starts: list[int] = []\n        at = 0\n"),
            ("        sums, total = [], 0\n", "        sums: list[int] = []\n        total = 0\n"),
        ],
        """
game = Bowling()
game.roll(5)
points: int = game.score() + game.best_possible() + sum(game.frames())
now = game.frame
if now is not None:
    later: int = now + 1
done: bool = game.is_over
""",
        """
Bowling(3)
Bowling().roll("5")
Bowling().frame + 1
Bowling().is_over()
name: str = Bowling().score()
""",
    ),
    "fleet": (
        "A square is a text such as `B7`. A ship is a tuple of its first square, its length and its way, and ships are "
        "only read.",
        MAPPING,
        """
def __init__(self, size: int, ships: Mapping[str, tuple[str, int, str]]) -> None:
def _place(self, square: str) -> tuple[int, int]:
def _is_over(self) -> bool:
def shoot(self, square: str) -> str:
def sea(self, hidden: bool = True) -> list[str]:
""",
        [
            (
                "        self._size, self._ships, self._shots = size, {}, set()\n        taken = set()\n",
                "        self._size = size\n        self._ships: dict[str, set[tuple[int, int]]] = {}\n"
                "        self._shots: set[tuple[int, int]] = set()\n        taken: set[tuple[int, int]] = set()\n",
            ),
        ],
        """
from types import MappingProxyType
board = Fleet(10, MappingProxyType({"boat": ("A1", 2, "right")}))
said: str = board.shoot("A1")
first: str = board.sea(hidden=False)[0]
""",
        """
Fleet(10)
Fleet(10, {"boat": ("A1", 2)})
Fleet(10, {}).shoot(1)
Fleet(10, {}).sea().upper()
""",
    ),
    "codes": (
        "Colors are a text with one sign for each, and a code is such a text too. An answer is a tuple of two whole "
        "numbers. Guesses are a sequence of tuples of a code and its answer.",
        "from collections.abc import Sequence\n\nGuess = tuple[str, tuple[int, int]]",
        """
def judge(secret: str, guess: str) -> tuple[int, int]:
def possible(colors: str, length: int, guesses: Sequence[Guess]) -> list[str]:
def next_guess(colors: str, length: int, guesses: Sequence[Guess]) -> str:
def play(colors: str, secret: str) -> list[str]:
""",
        [
            (
                "    guess, guesses = first * (size // 2) + second * (size - size // 2), []\n",
                "    guess = first * (size // 2) + second * (size - size // 2)\n    guesses: list[Guess] = []\n",
            ),
        ],
        """
black, white = judge("abcd", "abdc")
left: list[str] = possible("abc", 2, [("ab", (1, 0))])
more: str = next_guess("abc", 2, (("ab", (1, 0)),)) + play("abc", "ab")[-1]
both: int = black + white
""",
        """
judge("ab")
possible("abc", 2, ["ab"])
play("abc", 12)
number: int = next_guess("abc", 2, [])
""",
    ),
    "poker": (
        "A card is a text of two signs, a person a text. A hand can be anything that can be gone through once; only the "
        "hands of `winners` are sequences.",
        "from collections.abc import Iterable, Mapping, Sequence",
        """
def _check(cards: Iterable[str], least: int = 5, most: int = 7) -> list[str]:
def _value(hand: Sequence[str]) -> tuple[int, list[int]]:
def name(hand: Iterable[str]) -> str:
def best(cards: Iterable[str]) -> list[str]:
def winners(hands: Mapping[str, Sequence[str]]) -> list[str]:
""",
        [
            (
                "    cards = list(cards)\n    if not least <= len(cards) <= most or len(set(cards)) != len(cards):\n",
                "    every = list(cards)\n    if not least <= len(every) <= most or len(set(every)) != len(every):\n",
            ),
            ("    for card in cards:\n", "    for card in every:\n"),
            ("    return cards\n", "    return every\n"),
            (
                "    return list(max(combinations(_check(cards), 5), key=_value))\n",
                "    highest = max(combinations(_check(cards), 5), key=_value)\n    return list(highest)\n",
            ),
        ],
        """
cards = ["2C", "3C", "4C", "5C", "6C"]
kind: str = name(card for card in cards)
hand: list[str] = best(set(cards))
who: str = winners({"ann": cards, "ben": ("2D", "3D", "4D", "5D", "6D")})[0]
""",
        """
name(5)
best([1, 2, 3, 4, 5])
winners([["2C"]])
name(["2C"]).value
""",
    ),
    "words": (
        "A word and `way` are texts, places and points whole numbers. The words of the game can be anything that can be "
        "gone through once.",
        BOTH,
        """
def __init__(self, words: Iterable[str]) -> None:
def play(self, word: str, x: int, y: int, way: str) -> int:
def _row(cells: Mapping[tuple[int, int], str], x: int, y: int, dx: int, dy: int) -> str:
def rows(self) -> list[str]:
""",
        [("        self._cells = {}\n", "        self._cells: dict[tuple[int, int], str] = {}\n")],
        """
board = Board(word for word in ["CAT"])
points: int = board.play("cat", 0, 0, "right")
line: str = board.rows()[0]
""",
        """
Board([1])
Board([]).play("cat", 0, 0)
Board([]).rows().upper()
name: str = Board([]).play("cat", 0, 0, "right")
""",
    ),
    "rows": (
        "Columns, rows and sizes are whole numbers, a sign and what `play` says are texts, or nothing.",
        "",
        """
def __init__(self, width: int, height: int, wanted: int, drops: bool = False) -> None:
def turn(self) -> str | None:
def _target(self, column: int, row: int | None) -> tuple[int, int]:
def _wins(self, place: tuple[int, int], sign: str | None) -> bool:
def count(dx: int, dy: int) -> int:
def play(self, column: int, row: int | None = None) -> str | None:
def undo(self) -> None:
def board(self) -> list[str]:
def winning_moves(self) -> list[tuple[int, int]]:
""",
        [
            (
                "        self._cells, self._moves, self._is_over = {}, [], False\n",
                "        self._cells: dict[tuple[int, int], str] = {}\n        self._moves: list[tuple[int, int]] = []\n"
                "        self._is_over = False\n",
            ),
            (
                "        place, sign = self._target(column, row), self.turn\n",
                "        place, sign = self._target(column, row), \"XO\"[len(self._moves) % 2]\n",
            ),
            (
                "        for x in range(self._width):\n            for y in [None] if self._drops else range(self._height):\n",
                "        rows: list[int | None] = [None] if self._drops else [*range(self._height)]\n"
                "        for x in range(self._width):\n            for y in rows:\n",
            ),
        ],
        """
game = Rows(7, 6, 4, drops=True)
said = game.play(3)
if said is not None:
    word: str = said
who = game.turn
if who is not None:
    sign: str = who
line: str = game.board()[0]
x, y = game.winning_moves()[0]
place: int = x + y
""",
        """
Rows(7, 6)
Rows(3, 3, 3).play("1")
Rows(3, 3, 3).turn.lower()
Rows(3, 3, 3).play(1, 1).upper()
Rows(3, 3, 3).winning_moves()[0].x
""",
    ),
    "elevator": (
        "A floor is a whole number. A way is a text, and there is none while the elevator rests.",
        "",
        """
def __init__(self, floors: int, start: int = 0) -> None:
def _check(self, floor: int) -> None:
def call(self, floor: int, way: str) -> None:
def go(self, floor: int) -> None:
def _wanted(self) -> set[int]:
def _further(self, way: str) -> bool:
def step(self) -> str:
def _open(self, goes_on: bool) -> str:
""",
        [
            (
                "        self._floors, self.floor, self.way = floors, start, None\n"
                "        self._inside, self._calls = set(), set()\n",
                "        self._floors, self.floor = floors, start\n        self.way: str | None = None\n"
                "        self._inside: set[int] = set()\n        self._calls: set[tuple[int, str]] = set()\n",
            ),
            (
                "        if not goes_on:\n            self.way = \"down\"",
                "        if not goes_on or self.way is None:\n            self.way = \"down\"",
            ),
        ],
        """
lift = Elevator(5, start=1)
lift.call(2, "up")
lift.go(3)
said: str = lift.step()
at: int = lift.floor
where = lift.way
if where is not None:
    way: str = where.upper()
""",
        """
Elevator()
Elevator(5).call(2)
Elevator(5).go("2")
Elevator(5).way.upper()
Elevator(5).step().floor
""",
    ),
    "vending": (
        "Coins, prices and counts are whole numbers. What is in a slot is a tuple of a name, a price and a count. Slots "
        "and coins are only read.",
        MAPPING,
        """
def __init__(self, slots: Mapping[str, tuple[str, int, int]], coins: Mapping[int, int]) -> None:
def credit(self) -> int:
def insert(self, coin: int) -> None:
def buy(self, slot: str) -> tuple[str, list[int]]:
def cancel(self) -> list[int]:
def refill(self, slot: str, count: int) -> None:
def takings(self) -> int:
def _change(cents: int, coins: Mapping[int, int]) -> list[int] | None:
""",
        [
            ("    def __init__(self, reason):\n", "    def __init__(self, reason: str) -> None:\n"),
            ("        self._slots = {slot: list(about) for slot, about in slots.items()}\n", "        self._slots = dict(slots)\n"),
            ("        self._put = []\n", "        self._put: list[int] = []\n"),
            ("        self._slots[slot][2] -= 1\n", "        self._slots[slot] = name, price, count - 1\n"),
            (
                "        self._slots[slot][2] += count\n",
                "        name, price, left = self._slots[slot]\n        self._slots[slot] = name, price, left + count\n",
            ),
            ("    best = {0: []}\n", "    best: dict[int, list[int]] = {0: []}\n"),
            ("        now = {}\n", "        now: dict[int, list[int]] = {}\n"),
        ],
        """
from types import MappingProxyType
shop = Vending(MappingProxyType({"a1": ("Tea", 120, 3)}), MappingProxyType({10: 5, 100: 2}))
shop.insert(200)
shop.refill("a1", 2)
name, change = shop.buy("a1")
cents: int = sum(change) + sum(shop.cancel()) + shop.credit + shop.takings()
word: str = name.upper()
try:
    shop.buy("x")
except Refused as no:
    why: str = no.reason
""",
        """
Vending({"a1": ("Tea", 120)}, {})
Vending({}, {}).insert("10")
Vending({}, {}).buy("a1").name
Vending({}, {}).credit()
Vending({"a1": ("Tea", 120, 3)})
""",
    ),
    "heating": (
        "Degrees and moments are floats, a weekday and a minute of the day whole numbers. The plan is only read, and has a "
        "sequence of tuples for each weekday. The measured degrees can be missing, and so can the end of being away.",
        "from collections.abc import Mapping, Sequence",
        """
def __init__(self, plan: Mapping[int, Sequence[tuple[int, float]]], low: float = 7.0, swing: float = 0.5) -> None:
def wanted(self, weekday: int, minute: int) -> float:
def boost(self, degrees: float, now: float, seconds: float) -> None:
def away(self, until: float | None) -> None:
def _target(self, now: float, weekday: int, minute: int) -> float:
def update(self, now: float, weekday: int, minute: int, measured: float | None) -> bool:
""",
        [
            (
                "        self._boost, self._away = None, None\n        self._is_on, self._last = False, None\n",
                "        self._boost: tuple[float, float] | None = None\n        self._away: float | None = None\n"
                "        self._is_on = False\n        self._last: tuple[float, float] | None = None\n",
            ),
        ],
        """
plan: dict[int, list[tuple[int, int]]] = {0: [(360, 20)]}
home = Heating(plan, low=5)
home.boost(22, 0, 600)
home.away(100.5)
home.away(None)
on: bool = home.update(0, 0, 360, None) or home.update(1.5, 0, 361, 19.5)
warm: float = home.wanted(0, 400)
""",
        """
Heating()
Heating({0: [360]})
Heating({}).update(0, 0, 360)
Heating({}).wanted("0", 5)
Heating({}).boost(22, 0)
""",
    ),
    "alarmsystem": (
        "A moment is a float, a code, a sensor and a state are texts. Sensors are only read. The log has a tuple of the "
        "moment and the state for each change.",
        MAPPING,
        """
def __init__(self, code: str, sensors: Mapping[str, str], exit_time: float = 30, entry_time: float = 20) -> None:
def _set(self, now: float, state: str) -> None:
def at(self, now: float) -> str:
def _is_right(self, now: float, code: str) -> bool:
def arm(self, now: float, code: str, stay: bool = False) -> bool:
def disarm(self, now: float, code: str) -> bool:
def _kind(self, sensor: str) -> str:
def trigger(self, now: float, sensor: str) -> None:
def close(self, now: float, door: str) -> None:
""",
        [
            (
                "        self._open, self._wrong, self._stay = set(), 0, False\n"
                "        self.state, self._since, self.log = \"off\", 0, []\n",
                "        self._open: set[str] = set()\n        self._wrong, self._stay = 0, False\n"
                "        self.state = \"off\"\n        self._since: float = 0\n"
                "        self.log: list[tuple[float, str]] = []\n",
            ),
        ],
        """
house = AlarmSystem("1234", {"front": "door"}, exit_time=10.5)
fine: bool = house.arm(0, "1234", stay=True) and house.disarm(1.5, "1234")
house.trigger(2, "front")
house.close(3, "front")
now: str = house.at(4) + house.state
when: float = house.log[0][0]
""",
        """
AlarmSystem("1234")
AlarmSystem("1234", {"front": 1})
AlarmSystem("1234", {}).arm("1234")
AlarmSystem("1234", {}).log[0].state
AlarmSystem(1234, {})
""",
    ),
    "splitting": (
        "Cents, counts and weights are whole numbers. Weights can be anything that can be gone through once.",
        ITERABLE,
        """
def split(cents: int, count: int) -> list[int]:
def by_weight(cents: int, weights: Iterable[int]) -> list[int]:
""",
        [
            (
                "    weights = list(weights)\n    total = sum(weights)\n    if total <= 0 or min(weights) < 0:\n",
                "    every = list(weights)\n    total = sum(every)\n    if total <= 0 or min(every) < 0:\n",
            ),
            (
                "    parts = [size * weight // total for weight in weights]\n    rests = [size * weight % total for weight in weights]\n"
                "    order = sorted(range(len(weights)), key=lambda at: -rests[at])\n",
                "    parts = [size * weight // total for weight in every]\n    rests = [size * weight % total for weight in every]\n"
                "    order = sorted(range(len(every)), key=lambda at: -rests[at])\n",
            ),
        ],
        """
three: list[int] = split(100, 3)
some: int = by_weight(100, (weight for weight in (1, 2)))[0]
""",
        """
split(100)
split("100", 3)
by_weight(100, 3)
by_weight(100, [1, 2]).first
""",
    ),
    "writing": (
        "Cents are whole numbers, everything else is a text.",
        "",
        """
def format_money(cents: int, currency: str = "USD", locale: str = "en") -> str:
def parse_money(text: str) -> int:
""",
        [
            (
                "    whole, rest = (size, None) if currency == \"JPY\" else divmod(size, 100)\n",
                "    whole, rest = (size, 0) if currency == \"JPY\" else divmod(size, 100)\n",
            ),
            ("    if rest is not None:\n", "    if currency != \"JPY\":\n"),
            (
                "    whole, fraction = number[1], number[2] or \"\"\n",
                "    assert number\n    whole, fraction = number[1], number[2] or \"\"\n",
            ),
        ],
        """
text: str = format_money(1250, locale="de")
cents: int = parse_money(text)
""",
        """
format_money("12")
parse_money(12.5)
format_money(1, 2)
word: str = parse_money("1")
""",
    ),
    "loans": (
        "Cents and months are whole numbers. A rate is a whole number, a text or a `Decimal`, never a float: whoever gives "
        "one hears of it. A row of the schedule is a dict from a text to whole numbers.",
        "Rate = int | str | Decimal",
        """
def _rate(cents: int, yearly_percent: Rate, months: int) -> Decimal:
def payment(cents: int, yearly_percent: Rate, months: int) -> int:
def schedule(cents: int, yearly_percent: Rate, months: int) -> list[dict[str, int]]:
""",
        [("    rows, left = [], cents\n", "    rows: list[dict[str, int]] = []\n    left = cents\n")],
        """
from decimal import Decimal
each: int = payment(100000, "5.5", 12) + payment(100000, 5, 12) + payment(100000, Decimal("1.5"), 2)
left: int = schedule(100000, 5, 12)[0]["left"]
""",
        """
payment(100000, 5.5, 12)
payment(100000, 5)
schedule(100000, 5, 12)[0].left
schedule("100000", 5, 12)
""",
    ),
    "taxes": (
        "Cents are whole numbers. A percent is a whole number or a text, such as `19` or `\"7.7\"`. Brackets are tuples of "
        "the cents they begin at and a percent. Brackets and lines can be anything that can be gone through once.",
        ITERABLE + "\n\nPercent = int | str",
        """
def _round(exact: Fraction) -> int:
def income_tax(cents: int, brackets: Iterable[tuple[int, Percent]]) -> int:
def sales_tax(lines: Iterable[int], percent: Percent, included: bool = False) -> tuple[int, int, int]:
def per_line(lines: Iterable[int], percent: Percent) -> list[int]:
""",
        [
            (
                "    brackets = sorted((start, Fraction(str(percent))) for start, percent in brackets)\n"
                "    starts = [start for start, _ in brackets]\n",
                "    steps = sorted((start, Fraction(str(percent))) for start, percent in brackets)\n"
                "    starts = [start for start, _ in steps]\n",
            ),
            (
                "    for (start, percent), end in zip(brackets, starts[1:] + [cents]):\n",
                "    for (start, percent), end in zip(steps, starts[1:] + [cents]):\n",
            ),
            ("    total, percent = sum(lines), Fraction(str(percent))\n", "    total, rate = sum(lines), Fraction(str(percent))\n"),
            ("        net = _round(total * 100 / (100 + percent))\n", "        net = _round(total * 100 / (100 + rate))\n"),
            ("    tax = _round(total * percent / 100)\n", "    tax = _round(total * rate / 100)\n"),
            ("_round(sum(exact)) - sum(parts)", "_round(sum(exact, Fraction(0))) - sum(parts)"),
        ],
        """
due: int = income_tax(5000000, [(0, 0), (1000000, "14.5"), (2000000, 21)])
net, tax, whole = sales_tax((cents for cents in (100, 250)), 19, included=True)
first: int = per_line({100, 200}, "7.5")[0] + net + tax + whole
""",
        """
income_tax(100, [0, 10])
sales_tax(100, 19)
sales_tax([100], 19).net
per_line(["1"], 19)
per_line([1])
""",
    ),
    "ledger": (
        "A day and an account are texts, cents whole numbers. A line is a tuple of an account and cents, and lines can be "
        "anything that can be gone through once. A row of a statement is a tuple of the day, the number of the entry, the "
        "cents and the balance after it.",
        ITERABLE + "\n\nLine = tuple[str, int]",
        """
def __init__(self) -> None:
def post(self, day: str, lines: Iterable[Line], note: str = "") -> int:
def balance(self, account: str, until: str | None = None) -> int:
def trial(self, until: str | None = None) -> dict[str, int]:
def reverse(self, number: int, day: str) -> int:
def statement(self, account: str) -> list[tuple[str, int, int, int]]:
def _of(lines: Iterable[Line], account: str) -> int:
""",
        [
            (
                "        self._entries = []\n        self._reversed = set()\n",
                "        self._entries: list[tuple[str, list[Line], str]] = []\n        self._reversed: set[int] = set()\n",
            ),
            (
                "        lines = [(account, cents) for account, cents in lines]\n"
                "        if len(lines) < 2 or sum(cents for _, cents in lines) or not all(cents for _, cents in lines):\n",
                "        every = [(account, cents) for account, cents in lines]\n"
                "        if len(every) < 2 or sum(cents for _, cents in every) != 0 or not all(cents for _, cents in every):\n",
            ),
            ("        self._entries.append((day, lines, note))\n", "        self._entries.append((day, every, note))\n"),
            ("        totals = {}\n", "        totals: dict[str, int] = {}\n"),
            (
                "        rows, balance = [], 0\n",
                "        rows: list[tuple[str, int, int, int]] = []\n        balance = 0\n",
            ),
        ],
        """
book = Ledger()
number: int = book.post("2024-01-01", ((account, cents) for account, cents in [("cash", 5), ("sales", -5)]))
back: int = book.reverse(number, "2024-01-02")
cash: int = book.trial(until="2024-02-01")["cash"] + book.balance("cash")
day, entry, cents, left = book.statement("cash")[0]
word: str = day.upper()
total: int = entry + cents + left
""",
        """
Ledger().post("2024-01-01")
Ledger().post("2024-01-01", [("cash", "5"), ("sales", "-5")])
Ledger().balance(5)
Ledger().statement("cash")[0].left
Ledger().reverse("1", "2024-01-01")
""",
    ),
    "texts": (
        "Everything is a text, only a link is a whole number.",
        "",
        """
def tags_of(text: str) -> list[str]:
def title_of(text: str) -> str:
def rename_tag(text: str, old: str, new: str) -> str:
def links_of(text: str) -> list[int]:
""",
        [],
        """
tags: list[str] = tags_of("#a")
number: int = links_of("[[3]]")[0]
word: str = title_of("x") + rename_tag("#a", "a", "b")
""",
        """
tags_of(["#a"])
rename_tag("#a", "a")
links_of("[[3]]")[0].upper()
title_of(b"x")
""",
    ),
    "rendering": (
        "A moment is a text. A row is a tuple of a number, a title, its tags and when it was. Rows, tags and words can be "
        "anything that can be gone through once.",
        ITERABLE,
        """
def ago(then: str, now: str) -> str:
def table(rows: Iterable[tuple[int, str, Iterable[str], str]], width: int = 80) -> list[str]:
def highlight(text: str, words: Iterable[str], start: str = "[", end: str = "]") -> str:
""",
        [],
        """
notes: list[tuple[int, str, set[str], str]] = [(1, "Milk", {"home"}, "today")]
line: str = table(notes, width=60)[0] + table((1, "Tea", (tag for tag in "ab"), "") for _ in range(2))[0]
text: str = ago("2024-01-01T10:00", "2024-01-02T10:00") + highlight("abc", (word for word in ["a"]))
""",
        """
ago("2024-01-01T10:00")
table([("1", "Milk", [], "")])
highlight("abc", ["a"], 1)
table([]).lines
""",
    ),
    "ini": (
        "All that is read is a text.",
        "",
        """
def _value(text: str) -> str:
def parse(text: str) -> dict[str, dict[str, str]]:
""",
        [
            (
                "    result, section, raw, last = {}, \"\", {}, None\n",
                "    result: dict[str, None] = {}\n    section = \"\"\n    raw: dict[tuple[str, str], str] = {}\n"
                "    last: tuple[str, str] | None = None\n",
            ),
            ("    done = {name: {} for name in result}\n", "    done: dict[str, dict[str, str]] = {name: {} for name in result}\n"),
        ],
        """
value: str = parse("b=1")[""]["b"]
names: list[str] = [name.upper() for name in parse("[a]")]
""",
        """
parse(b"a=1")
parse()
parse("a=1")["a"].b
number: int = parse("a=1")[""]["a"]
""",
    ),
    "durations": (
        "Seconds are a float.",
        "",
        """
def parse_duration(text: str) -> float:
def format_duration(seconds: float) -> str:
""",
        [],
        """
half: float = parse_duration("1h 5m") / 2
text: str = format_duration(90) + format_duration(half)
""",
        """
parse_duration(90)
format_duration("90")
word: str = parse_duration("1h")
format_duration(5).seconds
""",
    ),
    "versions": (
        "A version that was read is a tuple of three whole numbers, a tuple of the parts before the release, each a whole "
        "number or a text, and the build, a text.",
        "Version = tuple[int, int, int, tuple[int | str, ...], str]",
        """
def parse_version(text: str) -> Version:
def _key(version: Version) -> tuple[int, int, int, bool, tuple[tuple[int, int, str], ...]]:
def compare(a: str, b: str) -> int:
def satisfies(version: str, wanted: str) -> bool:
""",
        [
            ("    pre = []\n", "    pre: list[int | str] = []\n"),
            (
                "    a, b = _key(parse_version(a)), _key(parse_version(b))\n    return (a > b) - (a < b)\n",
                "    one, two = _key(parse_version(a)), _key(parse_version(b))\n    return (one > two) - (one < two)\n",
            ),
            ("        limit = parse_version(found[2])\n", "        assert found\n        limit = parse_version(found[2])\n"),
        ],
        """
major, minor, patch, before, build = parse_version("1.2.3-a.1")
total: int = major + minor + patch + compare("1.0.0", "2.0.0")
word: str = build.upper()
parts: tuple[int | str, ...] = before
fine: bool = satisfies("1.2.3", "^1.0.0")
""",
        """
parse_version(1.2)
compare("1.0.0")
satisfies("1.0.0", [">=1.0.0"])
parse_version("1.0.0")[3][0].upper()
parse_version("1.0.0").major
""",
    ),
    "slugs": (
        "`max_length` is a whole number or nothing. `taken` can be anything that can tell whether a text is in it.",
        "from collections.abc import Container",
        """
def slugify(text: str, max_length: int | None = None) -> str:
def unique_slug(text: str, taken: Container[str]) -> str:
""",
        [],
        """
slug: str = slugify("A b", max_length=5) + slugify("A b", None)
more: str = unique_slug("a", {"a"}) + unique_slug("a", ["a"]) + unique_slug("a", {"a": 1}.keys())
""",
        """
slugify(5)
slugify("a", "5")
unique_slug("a")
unique_slug("a", 5)
""",
    ),
    "wrapping": (
        "`width` is a whole number.",
        "",
        """
def wrap(text: str, width: int) -> list[str]:
def justify(text: str, width: int) -> list[str]:
""",
        [("    lines, line = [], \"\"\n", "    lines: list[str] = []\n    line = \"\"\n")],
        """
line: str = wrap("a b", 5)[0] + justify("a b", 5)[-1]
""",
        """
wrap("a")
wrap("a", "5")
justify("a", 5).upper()
wrap(["a"], 5)
""",
    ),
    "distance": (
        "Words are texts, a distance is a whole number. Choices can be anything that can be gone through once.",
        ITERABLE,
        """
def distance(a: str, b: str) -> int:
def closest(word: str, choices: Iterable[str], most: int = 2) -> list[str]:
""",
        [
            (
                "    before, last = None, list(range(len(b) + 1))\n",
                "    before: list[int] = []\n    last = list(range(len(b) + 1))\n",
            ),
        ],
        """
far: int = distance("ab", "ba")
near: str = closest("ab", (word for word in ["abc"]), most=1)[0]
""",
        """
distance("a")
distance(1, 2)
closest("a", [1])
number: int = closest("a", ["b"])[0]
""",
    ),
    "roman": (
        "A number is a whole number.",
        "",
        """
def to_roman(number: int) -> str:
def from_roman(text: str) -> int:
""",
        [],
        """
number: int = from_roman(to_roman(5))
text: str = to_roman(number)
""",
        """
to_roman("5")
from_roman(5)
to_roman(5) + 1
text: str = from_roman("V")
""",
    ),
    "tables": (
        "A cell and a name in the header can be anything at all. Rows, their cells and the header can be anything that can "
        "be gone through once. `align` is a text, or nothing.",
        ITERABLE,
        """
def render(rows: Iterable[Iterable[object]], header: Iterable[object] | None = None, align: str | None = None) -> str:
def cell(text: str, width: int, how: str) -> str:
""",
        [],
        """
mixed: list[list[int]] = [[1, 2], [3]]
text: str = render(mixed) + render([[1, None, "a"], (2.5,)], header=("A", 1), align="lr")
more: str = render((sign for sign in "ab") for _ in range(2))
""",
        """
render(5)
render([1, 2])
render([[1]], align=5)
render([[1]]).rows
""",
    ),
    "cards": (
        "Everything is a text, and `brand` gives nothing when it knows none.",
        "",
        """
def _digits(text: str) -> str | None:
def is_card(text: str) -> bool:
def brand(text: str) -> str | None:
def mask(text: str) -> str:
""",
        [],
        """
fine: bool = is_card("4111 1111 1111 1111")
kind = brand("4111 1111 1111 1111")
if kind is not None:
    word: str = kind.upper()
shown: str = mask("4111 1111 1111 1111")
""",
        """
is_card(4111)
brand("4111").upper()
mask()
number: int = mask("4111 1111 1111 1111")
""",
    ),
    "books": (
        "Everything is a text.",
        "",
        """
def _bare(text: str) -> str | None:
def _last13(twelve: str) -> str:
def is_isbn(text: str) -> bool:
def to_isbn13(text: str) -> str:
def to_isbn10(text: str) -> str:
""",
        [],
        """
fine: bool = is_isbn("9783161484100")
both: str = to_isbn13("9783161484100") + to_isbn10("9783161484100")
""",
        """
is_isbn(9783161484100)
to_isbn13()
to_isbn10("316148410X").number
flag: str = is_isbn("316148410X")
""",
    ),
    "accounts": (
        "Everything is a text, the number of an account too.",
        "",
        """
def _rest(text: str) -> int:
def _bare(text: str) -> str | None:
def is_iban(text: str) -> bool:
def format_iban(text: str) -> str:
def make_iban(country: str, account: str) -> str:
""",
        [],
        """
made: str = format_iban(make_iban("DE", "370400440532013000"))
fine: bool = is_iban(made)
""",
        """
make_iban("DE")
make_iban("DE", 370400440532013000)
is_iban(5)
number: int = format_iban("DE89370400440532013000")
""",
    ),
    "addresses": (
        "An address and a network are texts, an address as a number is a whole one. Networks can be anything that can be "
        "gone through once.",
        ITERABLE,
        """
def parse_ipv4(text: str) -> int:
def format_ipv4(number: int) -> str:
def _network(text: str) -> tuple[int, int]:
def in_network(address: str, network: str) -> bool:
def merge(networks: Iterable[str]) -> list[str]:
""",
        [
            (
                "    address, slash, length = text.partition(\"/\")\n    if slash and not re.fullmatch(r\"0|[1-9][0-9]?\", length):\n",
                "    address, slash, size = text.partition(\"/\")\n    if slash and not re.fullmatch(r\"0|[1-9][0-9]?\", size):\n",
            ),
            (
                "    start, length = parse_ipv4(address), int(length) if slash else 32\n",
                "    start, length = parse_ipv4(address), int(size) if slash else 32\n",
            ),
            ("    kept = []\n", "    kept: list[tuple[int, int]] = []\n"),
        ],
        """
number: int = parse_ipv4("1.2.3.4")
text: str = format_ipv4(number)
fine: bool = in_network(text, "1.2.0.0/16")
net: str = merge({"10.0.0.0/8"})[0] + merge(name for name in ["10.0.0.0/8"])[0]
""",
        """
parse_ipv4(5)
format_ipv4("5")
in_network("1.2.3.4")
merge([1])
merge([])[0].length
""",
    ),
    "passwords": (
        "Everything is a text. Forbidden words can be anything that can be gone through once.",
        "from collections.abc import Iterable, Sequence",
        """
def _longest(codes: Sequence[int], step: int) -> int:
def _has_run(low: str) -> bool:
def problems(password: str, name: str = "", forbidden: Iterable[str] = ()) -> list[str]:
""",
        [
            (
                "    parts, part, kind = [], [], None\n",
                "    parts: list[list[int]] = []\n    part: list[int] = []\n    kind: str | None = None\n",
            ),
        ],
        """
first: str = problems("x", forbidden={"y"})[0]
more: list[str] = problems("x", "me", (word for word in ["y"]))
""",
        """
problems()
problems("x", 5)
problems("x", "y", 5)
problems("x", forbidden=[1])
problems("x").short
""",
    ),
    "names": (
        "Everything is a text. `split_host` gives what is before the domain, and the domain.",
        "",
        """
def is_host(text: str) -> bool:
def is_email(text: str) -> bool:
def split_host(text: str) -> tuple[str, str]:
""",
        [],
        """
before, domain = split_host("a.b.com")
fine: bool = is_host("a") and is_email("a@b.com")
text: str = before + domain
""",
        """
is_host(5)
split_host("a.b.com").domain
one, two, three = split_host("a.b.com")
text: str = is_email("a@b.com")
""",
    ),
    "limits": (
        "Rates, sizes, counts and seconds of a bucket and of `backoff` are floats, the limit of a window and an attempt "
        "whole numbers. `clock` and `random` are functions that take nothing and give a float. `wait` gives nothing when "
        "it would take for ever.",
        "from collections.abc import Callable",
        """
def _fill(self) -> None:
def wait(self, count: float = 1) -> float | None:
def backoff(attempt: int, base: float = 1, most: float = 60, random: Callable[[], float] | None = None) -> float:
""",
        [
            (
                "    def __init__(self, rate, size, clock):\n",
                "    def __init__(self, rate: float, size: float, clock: Callable[[], float]) -> None:\n",
            ),
            (
                "    def __init__(self, limit, seconds, clock):\n"
                "        self._limit, self._seconds, self._clock, self._calls = limit, seconds, clock, deque()\n",
                "    def __init__(self, limit: int, seconds: float, clock: Callable[[], float]) -> None:\n"
                "        self._limit, self._seconds, self._clock = limit, seconds, clock\n"
                "        self._calls: deque[float] = deque()\n",
            ),
            ("    def take(self, count=1):\n", "    def take(self, count: float = 1) -> bool:\n"),
            ("    def take(self):\n", "    def take(self) -> bool:\n"),
        ],
        """
def clock() -> float:
    return 0.5
bucket = Bucket(2, 5.5, clock)
fine: bool = bucket.take(0.5) and Window(3, 60, clock).take()
left = bucket.wait(2)
if left is not None:
    more: float = left / 2
pause: float = backoff(3, random=lambda: 0.5)
""",
        """
Bucket(1, 5)
Bucket(1, 5, 3.0)
Bucket(1, 5, lambda: 0.0).wait() + 1
backoff("1")
Window(3, 60)
""",
    ),
    "joining": (
        "An entry is a tuple of its time, a float, and a text. Logs and lines can be anything that can be gone through "
        "once, and what comes back is made while somebody goes through it.",
        "from collections.abc import Iterable, Iterator",
        """
def merge_logs(*logs: Iterable[tuple[float, str]]) -> Iterator[tuple[float, str]]:
def join_lines(lines: Iterable[str]) -> Iterator[str]:
def shorten(lines: Iterable[str], most: int = 3) -> Iterator[str]:
def rest(more: int) -> str:
""",
        [
            ("    message = None\n", "    message: str | None = None\n"),
            ("    before, count = None, 0\n", "    before: str | None = None\n    count = 0\n"),
        ],
        """
one: list[tuple[int, str]] = [(1, "a")]
for time, text in merge_logs(one, ((2.5, "b"),)):
    line: str = text.upper()
    half: float = time / 2
first: str = next(join_lines({"a"})) + next(shorten((word for word in "ab"), most=1))
""",
        """
merge_logs([1])
next(join_lines([1]))
shorten(["a"], "3")
join_lines(["a"])[0]
""",
    ),
    "coupons": (
        "A person and a code are texts, cents whole numbers. Coupons are only read, codes can be anything that can be gone "
        "through once.",
        BOTH + "\n\nCoupon = tuple[str, int]",
        """
def __init__(self, coupons: Mapping[str, Coupon]) -> None:
def _name(code: str) -> str:
def discount(self, person: str, total: int, codes: Iterable[str]) -> int:
""",
        [
            ("        self._used = set()\n", "        self._used: set[tuple[str, str]] = set()\n"),
            ("        names, left = [], total\n", "        names: list[str] = []\n        left = total\n"),
        ],
        """
from types import MappingProxyType
some = Coupons(MappingProxyType({"SAVE": ("percent", 10)}))
off: int = some.discount("ann", 1000, {"SAVE"}) + some.discount("ben", 1000, (code for code in ["SAVE"]))
""",
        """
Coupons(["SAVE"])
Coupons({"SAVE": 10})
Coupons({}).discount("ann", "1000", [])
Coupons({}).discount("ann", 1000)
""",
    ),
    "stock": (
        "An order and a thing are texts, counts whole numbers. Counts and items are only read.",
        MAPPING,
        """
def __init__(self, counts: Mapping[str, int]) -> None:
def free(self, sku: str, but: str | None = None) -> int:
def reserve(self, order: str, items: Mapping[str, int]) -> None:
def release(self, order: str) -> None:
def ship(self, order: str) -> None:
""",
        [("        self._held = {}\n", "        self._held: dict[str, dict[str, int]] = {}\n")],
        """
from types import MappingProxyType
shelf = Stock(MappingProxyType({"tea": 3}))
shelf.reserve("o1", MappingProxyType({"tea": 1}))
count: int = shelf.free("tea", but="o1") + shelf.free("tea")
shelf.release("o1")
shelf.ship("o2")
""",
        """
Stock(["tea"])
Stock({"tea": "3"})
Stock({}).reserve("o1")
Stock({}).free("tea").left
Stock({}).release(1)
""",
    ),
    "shipping": (
        "Grams and cents are whole numbers, a zone is a text.",
        "",
        """
def price(zone: str, grams: int, total: int = 0) -> int:
""",
        [],
        """
cents: int = price("home", 800, total=10) + price("world", 100)
""",
        """
price("home")
price("home", "800")
price(5, 800)
text: str = price("home", 1)
""",
    ),
    "reviews": (
        "A product and a person are texts, stars whole numbers.",
        "",
        """
def __init__(self) -> None:
def rate(self, product: str, person: str, stars: int) -> None:
def average(self, product: str) -> float | None:
def best(self, count: int) -> list[str]:
def rank(product: str) -> tuple[Fraction, int, str]:
""",
        [("        self._stars = {}\n", "        self._stars: dict[str, dict[str, int]] = {}\n")],
        """
every = Reviews()
every.rate("tea", "ann", 5)
mean = every.average("tea")
if mean is not None:
    half: float = mean / 2
top: str = every.best(3)[0]
""",
        """
Reviews().rate("tea", "ann")
Reviews().rate("tea", "ann", "5")
Reviews().average("tea") + 1
Reviews().best("3")
""",
    ),
    "invoices": (
        "A day is a `date`, a number of an invoice a text. A line is a tuple of three whole numbers: the price in cents, the "
        "count and the percent of the tax. Lines can be anything that can be gone through once.",
        "from collections.abc import Iterable\nfrom datetime import date\n\nLine = tuple[int, int, int]",
        """
def __init__(self) -> None:
def create(self, day: date, lines: Iterable[Line]) -> str:
def listing(self, year: int) -> list[str]:
def total(self, number: str) -> int:
""",
        [
            (
                "        self._lines = {}\n        self._last = {}\n",
                "        self._lines: dict[str, list[Line]] = {}\n        self._last: dict[int, int] = {}\n",
            ),
            ("        lines = list(lines)\n        if not lines:\n", "        every = list(lines)\n        if not every:\n"),
            ("        self._lines[number] = lines\n", "        self._lines[number] = every\n"),
        ],
        """
from datetime import date
book = Invoices()
number: str = book.create(date(2024, 1, 1), ((cents, 1, 19) for cents in (100, 200)))
first: str = book.listing(2024)[0]
cents: int = book.total(number)
""",
        """
Invoices().create("2024-01-01", [(1, 1, 1)])
Invoices().create(date(2024, 1, 1))
Invoices().total(5)
Invoices().listing("2024")
Invoices().create(date(2024, 1, 1), [(1, 1)])
""",
    ),
}
