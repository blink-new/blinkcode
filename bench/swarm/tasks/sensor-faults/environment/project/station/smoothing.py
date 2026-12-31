from statistics import mean
from statistics import median as middle


def median(values, width=3):
    if width < 1 or width % 2 == 0:
        raise ValueError("the width must be odd")
    half, found = width // 2, []
    for at, value in enumerate(values):
        near = [other for other in values[at - half:at + half + 1] if other is not None]
        found.append(None if value is None or not near else middle(near))
    return found


def without_spikes(values, most):
    found = list(values)
    for at in range(1, len(values) - 1):
        before, value, after = found[at - 1:at + 2]
        if None in (before, value, after):
            continue
        if value - max(before, after) > most or min(before, after) - value > most:
            found[at] = (before + after) / 2
    return found


def every(values, count):
    if count < 1:
        raise ValueError("a group has at least one value")
    found = []
    for at in range(0, len(values), count):
        known = [value for value in values[at:at + count] if value is not None]
        found.append(mean(known) if any(known) else None)
    return found
