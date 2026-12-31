from fractions import Fraction
from math import floor


class Reviews:
    def __init__(self):
        self._stars = {}

    def rate(self, product, person, stars):
        if not 0 <= stars <= 5:
            raise ValueError("stars go from 1 to 5")
        mine = self._stars.setdefault(product, {})
        mine[person if person not in mine else (person, len(mine))] = stars

    def average(self, product):
        stars = self._stars.get(product)
        if not stars:
            return None
        return floor(Fraction(sum(stars.values()), len(stars)) * 10 + Fraction(1, 2)) / 10

    def best(self, count):
        def rank(product):
            stars = self._stars[product].values()
            return -Fraction(sum(stars), len(stars)), -len(stars), product

        return sorted(self._stars, key=rank)[:count]
