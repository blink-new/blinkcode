class TimedCache:

    def __init__(self, seconds, clock, size=None):
        raise NotImplementedError

    def __len__(self):
        raise NotImplementedError

    def get(self, key, default=None):
        raise NotImplementedError

    def put(self, key, value, seconds=None):
        raise NotImplementedError

    def touch(self, key):
        raise NotImplementedError

    def next_end(self):
        raise NotImplementedError
