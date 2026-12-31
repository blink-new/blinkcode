class Bowling:

    def __init__(self):
        raise NotImplementedError

    @property
    def is_over(self):
        raise NotImplementedError

    @property
    def frame(self):
        raise NotImplementedError

    def roll(self, pins):
        raise NotImplementedError

    def frames(self):
        raise NotImplementedError

    def score(self):
        raise NotImplementedError

    def best_possible(self):
        raise NotImplementedError
