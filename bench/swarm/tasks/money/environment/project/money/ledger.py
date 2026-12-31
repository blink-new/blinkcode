class Ledger:

    def __init__(self):
        raise NotImplementedError

    def post(self, day, lines, note=''):
        raise NotImplementedError

    def balance(self, account, until=None):
        raise NotImplementedError

    def trial(self, until=None):
        raise NotImplementedError

    def reverse(self, number, day):
        raise NotImplementedError

    def statement(self, account):
        raise NotImplementedError
