class Rows:

    def __init__(self, width, height, wanted, drops=False):
        raise NotImplementedError

    @property
    def turn(self):
        raise NotImplementedError

    def play(self, column, row=None):
        raise NotImplementedError

    def undo(self):
        raise NotImplementedError

    def board(self):
        raise NotImplementedError

    def winning_moves(self):
        raise NotImplementedError
