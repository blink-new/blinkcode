import pytest

from games.rows import *


def test_rows():
    game = Rows(3, 3, 3)
    assert [game.play(*place) for place in [(0, 0), (1, 1), (1, 0), (2, 2), (2, 0)]] == [None] * 4 + ["won"]
    assert game.board() == ["XXX", ".O.", "..O"]
