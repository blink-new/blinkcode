class Loader:

    def __init__(self, load, batch=None):
        raise NotImplementedError

    def get(self, key):
        raise NotImplementedError

    def get_many(self, keys):
        raise NotImplementedError

    def prime(self, key, value):
        raise NotImplementedError

    def forget(self, key):
        raise NotImplementedError
