# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from games.rows import *


def test_hidden():
    game = Rows(3, 3, 3)
    for place in [(0, 0), (1, 0), (1, 1), (2, 1)]:
        game.play(*place)
    assert game.winning_moves() == [(2, 2)] and game.turn == "X" and game.play(2, 2) == "won" and game.turn is None and game.winning_moves() == []
    with pytest.raises(ValueError):
        game.play(0, 2)
    game.undo()
    assert game.turn == "X" and game.board() == ["XO.", ".XO", "..."] and game.play(0, 2) is None and game.play(2, 0) is None and game.winning_moves() == [(0, 1), (2, 2)]
    for bad in [(0, 0), (3, 0), (0, -1), (0, 3), (-1, 0), (1,)]:
        with pytest.raises(ValueError):
            game.play(*bad)
    full = Rows(3, 3, 3)
    results = [full.play(*place) for place in [(0, 0), (1, 1), (2, 2), (0, 1), (2, 1), (2, 0), (0, 2), (1, 2), (1, 0)]]
    assert results == [None] * 8 + ["draw"] and full.turn is None
    four = Rows(7, 6, 4, drops=True)
    for column in [3, 3, 4, 4, 5]:
        four.play(column)
    assert four.board()[-2:] == ["...OO..", "...XXX."] and four.turn == "O" and four.winning_moves() == [] and four.play(0) is None and four.winning_moves() == [(2, 5), (6, 5)] and four.play(6) == "won"
    with pytest.raises(ValueError):
        Rows(7, 6, 4, drops=True).play(0, 5)
    tall = Rows(1, 2, 4, drops=True)
    tall.play(0)
    assert tall.board() == [".", "X"] and tall.play(0) == "draw"
    tall.undo(), tall.undo()
    assert tall.board() == [".", "."] and tall.turn == "X"
    for call in [tall.undo, lambda: Rows(0, 1, 1)]:
        with pytest.raises(ValueError):
            call()
    slope = Rows(4, 4, 3)
    for place in [(0, 3), (0, 0), (2, 1), (0, 1)]:
        slope.play(*place)
    assert slope.play(1, 2) == "won"
