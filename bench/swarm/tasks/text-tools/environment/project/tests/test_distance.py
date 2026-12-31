import pytest

from texttools.distance import *


def test_distance():
    assert distance("kitten", "sitting") == 3
    assert closest("comit", ["commit", "push"]) == ["commit"]
