#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/shop/cart.py <<'END_OF_FILE'
class Cart:
    """Lines of a cart, in the order in which they were added."""

    def __init__(self):
        self.lines = []

    def add(self, sku, price, count=1):
        if count < 1:
            raise ValueError("count must be at least 1")
        for line in self.lines:
            if line["sku"] == sku and line["price"] == price:
                line["count"] += count
                return
        self.lines.append({"sku": sku, "price": price, "count": count})

    def count(self, sku=None):
        return sum(line["count"] for line in self.lines if sku is None or line["sku"] == sku)

    def remove(self, sku, count=1):
        if count > self.count(sku):
            raise ValueError(f"there are fewer {sku} in the cart")
        for line in reversed(self.lines):
            if line["sku"] == sku:
                some = min(count, line["count"])
                line["count"] -= some
                count -= some
        self.lines = [line for line in self.lines if line["count"]]

    def total(self):
        return sum(line["price"] * line["count"] for line in self.lines)
END_OF_FILE
cat > /app/shop/coupons.py <<'END_OF_FILE'
class CouponError(ValueError):
    pass


class Coupons:
    """Codes and who used them. A coupon is ("percent", 10) or ("cents", 500)."""

    def __init__(self, coupons):
        self._coupons = {self._name(code): coupon for code, coupon in coupons.items()}
        self._used = set()

    @staticmethod
    def _name(code):
        return code.strip().upper()

    def discount(self, person, total, codes):
        """What the codes take off. Marks them as used when all of them are good."""
        names, left = [], total
        for code in codes:
            name = self._name(code)
            if name not in self._coupons:
                raise CouponError(f"{code} is unknown")
            if (person, name) in self._used or name in names:
                raise CouponError(f"{code} was used already")
            names.append(name)
            kind, value = self._coupons[name]
            left -= left * value // 100 if kind == "percent" else min(value, left)
        self._used.update((person, name) for name in names)
        return total - left
END_OF_FILE
cat > /app/shop/stock.py <<'END_OF_FILE'
class OutOfStock(Exception):
    pass


class Stock:
    def __init__(self, counts):
        self._counts = dict(counts)
        self._held = {}

    def free(self, sku, but=None):
        """How many nobody has set aside, not counting what the order `but` holds."""
        held = sum(items.get(sku, 0) for order, items in self._held.items() if order != but)
        return self._counts.get(sku, 0) - held

    def reserve(self, order, items):
        for sku, count in items.items():
            if self.free(sku, but=order) < count:
                raise OutOfStock(sku)
        self._held[order] = dict(items)

    def release(self, order):
        del self._held[order]

    def ship(self, order):
        for sku, count in self._held.pop(order).items():
            self._counts[sku] -= count
END_OF_FILE
cat > /app/shop/shipping.py <<'END_OF_FILE'
FREE_FROM = 5000

#: Up to this many grams, for so many cents.
STEPS = {
    "home": [(500, 295), (2000, 495), (5000, 695), (10000, 995)],
    "islands": [(500, 595), (2000, 995), (5000, 1595)],
    "world": [(500, 1295), (2000, 2495)],
}


def price(zone, grams, total=0):
    """What shipping costs for a parcel of so many grams in an order over `total` cents."""
    steps = STEPS[zone]
    if grams <= 0:
        raise ValueError("a parcel weighs something")
    if zone == "home" and total >= FREE_FROM:
        return 0
    largest, dearest = steps[-1]
    full, rest = divmod(grams, largest)
    cost = full * dearest
    if rest:
        cost += next(cents for limit, cents in steps if rest <= limit)
    return cost
END_OF_FILE
cat > /app/shop/search.py <<'END_OF_FILE'
import re
import unicodedata


def plain(text):
    letters = unicodedata.normalize("NFKD", text.casefold())
    return "".join(letter for letter in letters if not unicodedata.combining(letter))


class Search:
    def __init__(self, titles):
        self._titles = list(titles)

    def find(self, query, page=1, size=10):
        if page < 1:
            raise ValueError("pages count from 1")
        wanted = re.findall(r"\w+", plain(query))
        hits = [title for title in self._titles if self._fits(title, wanted)]
        hits.sort(key=lambda title: (bool(wanted) and not plain(title).startswith(wanted[0]), plain(title)))
        pages = max(1, -(-len(hits) // size))
        start = (page - 1) * size
        return hits[start:start + size], pages

    @staticmethod
    def _fits(title, wanted):
        words = re.findall(r"\w+", plain(title))
        return all(any(word.startswith(start) for word in words) for start in wanted)
END_OF_FILE
cat > /app/shop/reviews.py <<'END_OF_FILE'
from fractions import Fraction
from math import floor


class Reviews:
    def __init__(self):
        self._stars = {}

    def rate(self, product, person, stars):
        if type(stars) is not int or not 1 <= stars <= 5:
            raise ValueError("stars go from 1 to 5")
        self._stars.setdefault(product, {})[person] = stars

    def average(self, product):
        stars = self._stars.get(product)
        if not stars:
            return None
        return floor(Fraction(sum(stars.values()), len(stars)) * 10 + Fraction(1, 2)) / 10

    def best(self, count):
        def rank(product):
            stars = self._stars[product].values()
            return -Fraction(sum(stars) + 5 * 3, len(stars) + 5), -len(stars), product

        return sorted(self._stars, key=rank)[:count]
END_OF_FILE
cat > /app/shop/invoices.py <<'END_OF_FILE'
class Invoices:
    def __init__(self):
        self._lines = {}
        self._last = {}

    def create(self, day, lines):
        lines = list(lines)
        if not lines:
            raise ValueError("an invoice has at least one line")
        count = self._last.get(day.year, 0) + 1
        self._last[day.year] = count
        number = f"{day.year}-{count:05}"
        self._lines[number] = lines
        return number

    def listing(self, year):
        return [number for number in self._lines if number.startswith(f"{year}-")]

    def total(self, number):
        whole = 0
        for price, count, percent in self._lines[number]:
            net = price * count
            whole += net + (net * percent * 2 + 100) // 200
        return whole
END_OF_FILE
cat > /app/shop/accounts.py <<'END_OF_FILE'
import hashlib
import hmac
import os

LINK_LASTS = 900
TRIES = 5
LOCK_LASTS = 600


class Accounts:
    def __init__(self):
        self._people = {}
        self._links = {}

    @staticmethod
    def _name(mail):
        return mail.strip().lower()

    @staticmethod
    def _hash(password, salt):
        return hashlib.pbkdf2_hmac("sha256", password.encode(), salt, 1000)

    def create(self, mail, password):
        name = self._name(mail)
        if name in self._people:
            raise ValueError("there is an account already")
        salt = os.urandom(16)
        self._people[name] = {"salt": salt, "hash": self._hash(password, salt), "wrong": 0, "locked": None}

    def login(self, mail, password, now):
        person = self._people.get(self._name(mail))
        if person is None:
            return False
        if person["locked"] is not None:
            if now < person["locked"] + LOCK_LASTS:
                return False
            person["locked"], person["wrong"] = None, 0
        if hmac.compare_digest(person["hash"], self._hash(password, person["salt"])):
            person["wrong"] = 0
            return True
        person["wrong"] += 1
        if person["wrong"] >= TRIES:
            person["locked"] = now
        return False

    def link(self, mail, now):
        name = self._name(mail)
        if name not in self._people:
            raise KeyError(name)
        self._links = {token: link for token, link in self._links.items() if link[0] != name}
        token = os.urandom(16).hex()
        self._links[token] = (name, now)
        return token

    def login_with_link(self, token, now):
        """The address of the account, or None."""
        name, made = self._links.pop(token, (None, 0))
        return name if name and now < made + LINK_LASTS else None
END_OF_FILE
