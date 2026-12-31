# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from shop.reviews import *


def test_hidden():
    reviews = Reviews()
    for bad in [0, 6, 4.0, True, "5", -1, None]:
        with pytest.raises(ValueError):
            reviews.rate("lamp", "ann", bad)
    assert reviews.average("lamp") is None and reviews.best(5) == []
    reviews.rate("lamp", "ann", 1), reviews.rate("lamp", "ann", 5)
    assert reviews.average("lamp") == 5.0
    for person, stars in enumerate([4, 4, 4, 5]):
        reviews.rate("cup", person, stars)
    assert reviews.average("cup") == 4.3, "4.25 goes up"
    for person in range(8):
        reviews.rate("hat", person, 4)
    reviews.rate("new", "x", 1), reviews.rate("bad", "x", 1), reviews.rate("bad", "y", 1), reviews.rate("mid", "x", 3), reviews.rate("mad", "x", 3), reviews.rate("two", "x", 3), reviews.rate("two", "y", 3)
    assert reviews.best(9) == ["hat", "cup", "lamp", "two", "mad", "mid", "new", "bad"] and reviews.best(1) == ["hat"]
