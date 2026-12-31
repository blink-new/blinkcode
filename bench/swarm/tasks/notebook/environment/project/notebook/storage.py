class DamagedFile(ValueError):
    pass


def load(path):
    raise NotImplementedError


def save(path, data):
    raise NotImplementedError


def add(data, text, tags, now):
    raise NotImplementedError


def find(data, number):
    raise NotImplementedError


def remove(data, number):
    raise NotImplementedError
