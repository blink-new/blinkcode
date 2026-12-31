# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from caches.loading import *


def test_hidden():
    asked = []
    def load(keys):
        asked.append(list(keys))
        if "bad" in keys:
            raise OSError("no")
        return {key: key.upper() for key in keys if key != "none"} | {"extra": "E"}
    loader = Loader(load)
    assert list(loader.get_many(["b", "a", "b", "none"]).items()) == [("b", "B"), ("a", "A")] and asked == [["b", "a", "none"]]
    for _ in range(2):
        with pytest.raises(KeyError):
            loader.get("none")
    assert len(asked) == 1 and loader.get_many(iter(["c", "a"])) == {"c": "C", "a": "A"} and asked[1:] == [["c"]] and loader.get_many([]) == {} and len(asked) == 2
    with pytest.raises(OSError):
        loader.get_many(["d", "bad"])
    assert loader.get("d") == "D" and asked[-1] == ["d"]
    loader.forget("none"), loader.forget("never")
    loader.prime("none", None)
    assert loader.get("none") is None and loader.get_many(["none"]) == {"none": None}
    loader.forget("a")
    assert loader.get("a") == "A" and asked[-1] == ["a"]
    asked.clear()
    some = Loader(load, batch=2)
    with pytest.raises(OSError):
        some.get_many(["a", "b", "bad", "c", "d"])
    assert asked == [["a", "b"], ["bad", "c"]] and some.get("b") == "B" and len(asked) == 2
    assert list(some.get_many("dcba")) == ["d", "c", "b", "a"] and asked[2:] == [["d", "c"]]
    with pytest.raises(ValueError):
        Loader(load, batch=0)
