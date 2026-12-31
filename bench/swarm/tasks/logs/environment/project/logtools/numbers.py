def percentile(values, p):
    raise NotImplementedError


def histogram(values, edges):
    raise NotImplementedError


class Rolling:

    def __init__(self, seconds):
        raise NotImplementedError

    def add(self, time, value):
        raise NotImplementedError

    def sum(self):
        raise NotImplementedError

    def count(self):
        raise NotImplementedError

    def highest(self):
        raise NotImplementedError
