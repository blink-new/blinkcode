# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from games.words import *


def test_hidden():
    board = Board(["Cat", "cats", "tea", "so", "at", "to", "oat", "quizzes", "as", "ta"])
    assert board.rows() == []
    assert board.play("cat", 5, -3, "right") == 5
    for bad in [("dog", 5, -3, "down"), ("tea", 5, -3, "down"), ("tea", 0, 0, "right"), ("cat", 5, -3, "right"), ("at", 6, -3, "right"), ("cat", 5, -3, "up"), ("to", 7, -3, "right"), ("so", 8, -4, "down")]:
        with pytest.raises(ValueError):
            board.play(*bad)
        assert board.rows() == ["CAT"]
    assert board.play("cats", 5, -3, "right") == 6 and board.play("so", 8, -3, "down") == 2 and board.rows() == ["CATS", "...O"]
    with pytest.raises(ValueError):
        board.play("to", 7, -2, "right")
    across = Board(["at", "ta", "aa", "tat"])
    assert across.play("at", 0, 0, "right") == 2 and across.play("at", 0, 0, "down") == 2
    assert across.play("ta", 0, 1, "right") == 2 + 2 and across.rows() == ["AT", "TA"]
    assert Board(["quizzes"]).play("QUIZZES", 0, 0, "down") == 34 + 50
    longer = Board(["cat", "cats"])
    assert longer.play("cat", 0, 0, "right") == 5 and longer.play("cats", 0, 0, "right") == 6
    with pytest.raises(ValueError):
        longer.play("cats", 0, 0, "right")
