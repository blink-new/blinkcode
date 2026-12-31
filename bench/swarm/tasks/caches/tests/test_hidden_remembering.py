# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from caches.remembering import *


def test_hidden():
    calls = []
    @remember(size=2)
    def add(a, b=2, *more, c=0, **rest):
        """Adds."""
        calls.append(a)
        if a == "bad":
            raise OSError("no")
        return [a, b, more, c, rest]
    assert add(1) == add(1, 2) == add(b=2, a=1) == add(1, c=0) == [1, 2, (), 0, {}] and len(calls) == 1
    assert add.__name__ == "add" and add.__doc__ == "Adds." and add.info() == {"hits": 3, "misses": 1, "size": 1}
    add(1.0), add(True)
    assert len(calls) == 3 and add.info()["size"] == 2 and add(1.0)[0] == 1.0 and len(calls) == 3
    add(1)
    assert len(calls) == 4
    add.clear()
    assert add.info() == {"hits": 0, "misses": 0, "size": 0}
    for _ in range(2):
        with pytest.raises(OSError):
            add("bad")
    assert calls[-2:] == ["bad", "bad"] and add.info() == {"hits": 0, "misses": 2, "size": 0}
    add([1, {"x": {2}}]), add([1, {"x": {2}}]), add((1, {"x": {2}}))
    assert add.info() == {"hits": 1, "misses": 4, "size": 2}
    assert add.forget((1, {"x": {2}})) and not add.forget((1, {"x": {2}})) and not add.forget(77)
    assert add(1, x=1) != add(1, y=1)
    @remember(key=lambda text, loud=False: text.lower())
    def shout(text, loud=False):
        calls.append(text)
        return text
    assert shout("Hi") == shout("hI", loud=True) == "Hi"
    class Shop:
        def __init__(self, name):
            self.name = name
        @remember
        def price(self, item):
            calls.append((self.name, item))
            return (self.name, item)
    one, two = Shop("one"), Shop("two")
    assert one.price(1) == one.price(1) == ("one", 1) and two.price(1) == ("two", 1) and calls[-2:] == [("one", 1), ("two", 1)]
    @remember
    def nothing():
        calls.append("n")
    nothing(), nothing()
    assert calls[-2:] != ["n", "n"]
    with pytest.raises(ValueError):
        remember(size=0)(lambda: 1)
