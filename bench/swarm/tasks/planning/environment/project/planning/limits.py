class Bucket:

    def __init__(self, rate, size, clock):
        raise NotImplementedError

    def take(self, count=1):
        raise NotImplementedError

    def wait(self, count=1):
        raise NotImplementedError


class Window:

    def __init__(self, limit, seconds, clock):
        raise NotImplementedError

    def take(self):
        raise NotImplementedError


def backoff(attempt, base=1, most=60, random=None):
    raise NotImplementedError
