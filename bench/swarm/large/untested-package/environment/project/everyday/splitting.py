def split(cents, count):
    if count < 1:
        raise ValueError("count must be at least 1")
    return by_weight(cents, [1] * count)


def by_weight(cents, weights):
    weights = list(weights)
    total = sum(weights)
    if total <= 0 or min(weights) < 0:
        raise ValueError("weights must not be negative, nor all zero")
    sign, size = (-1 if cents < 0 else 1), abs(cents)
    parts = [size * weight // total for weight in weights]
    rests = [size * weight % total for weight in weights]
    order = sorted(range(len(weights)), key=lambda at: -rests[at])
    for at in order[: size - sum(parts)]:
        parts[at] += 1
    return [sign * part for part in parts]
