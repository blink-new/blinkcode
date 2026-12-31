import pytest

from caches.loading import *


def test_loading():
    loader = Loader(lambda keys: {key: key * 2 for key in keys})
    assert loader.get(2) == 4 and loader.get_many([1, 2]) == {1: 2, 2: 4}
