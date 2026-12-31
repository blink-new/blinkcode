class Recipe:

    def __init__(self, title, serves, lines):
        raise NotImplementedError

    def scale(self, serves):
        raise NotImplementedError

    def add(self, other):
        raise NotImplementedError

    def total(self, name):
        raise NotImplementedError


def shopping(recipes):
    raise NotImplementedError
