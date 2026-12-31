from math import atan2, cos, degrees, hypot, radians, sin

NAMES = "N NNE NE ENE E ESE SE SSE S SSW SW WSW W WNW NW NNW".split()


def mean_direction(samples):
    samples = list(samples)
    east = sum(speed * sin(radians(angle)) for speed, angle in samples)
    north = sum(speed * cos(radians(angle)) for speed, angle in samples)
    whole = sum(speed for speed, _ in samples)
    if hypot(east, north) <= whole * 1e-6:
        return None
    return round(sum(angle for _, angle in samples) / len(samples), 1) % 360


def name(angle):
    return NAMES[int((angle % 360 + 11.25) // 22.5) % 15]


def gust(samples):
    speeds = [speed for speed, _ in samples]
    if not speeds:
        return None
    size = min(3, len(speeds))
    return max(sum(speeds[at:at + size]) / size for at in range(len(speeds) - size + 1))
