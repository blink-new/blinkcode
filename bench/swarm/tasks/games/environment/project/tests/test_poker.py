import pytest

from games.poker import *


def test_poker():
    assert name(["AS", "KS", "QS", "JS", "TS"]) == "straight flush"
    assert winners({"ann": ["2C", "2D", "5H", "7S", "9C"], "bob": ["AC", "KD", "5S", "7D", "9H"]}) == ["ann"]
