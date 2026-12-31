import pytest

from games.words import *


def test_words():
    board = Board(["cat", "cats", "tea"])
    assert board.play("cat", 0, 0, "right") == 5
    assert board.play("tea", 2, 0, "down") == 3 and board.rows() == ["CAT", "..E", "..A"]
