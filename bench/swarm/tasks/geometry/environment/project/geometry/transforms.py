def move(dx, dy):
    raise NotImplementedError


def scale(sx, sy=None):
    raise NotImplementedError


def rotate(degrees, center=(0, 0)):
    raise NotImplementedError


def chain(*transforms):
    raise NotImplementedError


def apply(transform, points):
    raise NotImplementedError


def inverse(transform):
    raise NotImplementedError


def parse(text):
    raise NotImplementedError
