import pytest

from shop.reviews import *


def test_reviews():
    reviews = Reviews()
    reviews.rate("lamp", "ann", 4), reviews.rate("lamp", "bob", 5)
    assert reviews.average("lamp") == 4.5
