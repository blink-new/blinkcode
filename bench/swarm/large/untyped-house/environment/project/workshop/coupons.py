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
