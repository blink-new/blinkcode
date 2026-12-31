class FrequentCache:

    def __init__(self, size):
        raise NotImplementedError

    def get(self, key, default=None):
        raise NotImplementedError

    def put(self, key, value):
        raise NotImplementedError

    def uses(self, key):
        raise NotImplementedError

    def age(self):
        raise NotImplementedError
