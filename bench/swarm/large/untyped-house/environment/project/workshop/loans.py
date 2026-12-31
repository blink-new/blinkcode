from decimal import ROUND_CEILING, ROUND_HALF_UP, Decimal, localcontext


def _rate(cents, yearly_percent, months):
    if isinstance(yearly_percent, float):
        raise TypeError("a float can't hold a rate exactly")
    rate = Decimal(yearly_percent)
    if cents < 1 or months < 1 or rate < 0:
        raise ValueError("nothing to pay back")
    return rate / 1200


def payment(cents, yearly_percent, months):
    with localcontext() as context:
        context.prec = 50
        rate = _rate(cents, yearly_percent, months)
        if rate == 0:
            return -(-cents // months)
        exact = cents * rate / (1 - (1 + rate) ** -months)
        return int(exact.quantize(Decimal(1), ROUND_CEILING))


def schedule(cents, yearly_percent, months):
    each = payment(cents, yearly_percent, months)
    rows, left = [], cents
    with localcontext() as context:
        context.prec = 50
        rate = _rate(cents, yearly_percent, months)
        for month in range(1, months + 1):
            interest = int((left * rate).quantize(Decimal(1), ROUND_HALF_UP))
            paid = left + interest if month == months else min(each, left + interest)
            left -= paid - interest
            rows.append({
                "month": month, "interest": interest, "principal": paid - interest, "payment": paid, "left": left,
            })
            if left == 0:
                break
    return rows
