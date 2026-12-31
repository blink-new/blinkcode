class RecentCache:

    def __init__(self, size):
        raise NotImplementedError

    def __len__(self):
        raise NotImplementedError

    def __contains__(self, key):
        raise NotImplementedError

    def get(self, key, default=None):
        raise NotImplementedError

    def put(self, key, value):
        raise NotImplementedError

    def items(self):
        raise NotImplementedError

    def resize(self, size):
        raise NotImplementedError

    def drop(self, key):
        raise NotImplementedError
