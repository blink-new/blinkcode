import pytest

from shop.search import *


def test_search():
    search = Search(["Blue cup", "Red cup", "Lamp"])
    assert search.find("cup") == (["Blue cup", "Red cup"], 1)
