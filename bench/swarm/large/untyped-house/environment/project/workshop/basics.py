def _size(a):
    if not a or not a[0] or any(len(row) != len(a[0]) for row in a):
        raise ValueError("not a matrix")
    return len(a), len(a[0])


def multiply(a, b):
    if _size(a)[1] != _size(b)[0]:
        raise ValueError("the sizes don't fit")
    columns = list(zip(*b))
    return [[sum(x * y for x, y in zip(row, column)) for column in columns] for row in a]


def transpose(a):
    _size(a)
    return [list(column) for column in zip(*a)]


def add(a, b):
    if _size(a) != _size(b):
        raise ValueError("the sizes don't fit")
    return [[x + y for x, y in zip(one, two)] for one, two in zip(a, b)]


def identity(size):
    if size < 1:
        raise ValueError("no such size")
    return [[int(x == y) for x in range(size)] for y in range(size)]


def power(a, n):
    rows, columns = _size(a)
    if rows != columns or n < 0:
        raise ValueError("no such power")
    result = identity(rows)
    while n:
        if n & 1:
            result = multiply(result, a)
        n >>= 1
        if n:
            a = multiply(a, a)
    return result


def turn(a, times=1):
    _size(a)
    a = [list(row) for row in a]
    for _ in range(times % 4):
        a = [list(column) for column in zip(*a[::-1])]
    return a


def spiral(a):
    _size(a)
    a, out = [list(row) for row in a], []
    while a:
        out += a.pop(0)
        a = [list(column) for column in zip(*a)][::-1]
    return out
