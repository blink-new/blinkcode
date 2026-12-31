# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from games.bowling import *


def test_hidden():
    def play(*rolls):
        game = Bowling()
        for pins in rolls:
            game.roll(pins)
        return game
    perfect = play(*[10] * 12)
    assert perfect.score() == 300 and perfect.is_over and perfect.frame is None and perfect.frames() == list(range(30, 301, 30))
    assert play(*[5] * 21).score() == 150 and play(*[9, 0] * 10).score() == 90 and play(*[0] * 20).score() == 0 and play(*[0] * 20).is_over
    full = play(10, 7, 3, 9, 0, 10, 0, 8, 8, 2, 0, 6, 10, 10, 10, 8, 1)
    assert full.frames() == [20, 39, 48, 66, 74, 84, 90, 120, 148, 167] and full.is_over
    assert play().frames() == [] and play().score() == 0 and play().frame == 1 and play(10).frames() == [] and play(10).frame == 2 and play(10, 3).frames() == [] and play(4, 6).frames() == [] and play(4, 6, 1).frames() == [11] and play(4).frame == 1
    tenth = play(*[0] * 18, 10)
    assert tenth.frame == 10 and not tenth.is_over
    tenth.roll(4)
    with pytest.raises(ValueError):
        tenth.roll(7)
    tenth.roll(6)
    assert tenth.score() == 20 and tenth.is_over
    assert play(*[0] * 18, 10, 10, 10).score() == 30 and play(*[0] * 18, 4, 6, 10).score() == 20 and play(*[0] * 18, 4, 5).is_over and not play(*[0] * 18, 4, 6).is_over
    for rolls, bad in [((), 11), ((), -1), ((4,), 7), ((), "5"), ((), True), (tuple([0] * 20), 0), (tuple([0] * 18 + [4, 5]), 1)]:
        game = play(*rolls)
        with pytest.raises(ValueError):
            game.roll(bad)
        assert game.frames() == play(*rolls).frames()
    assert play().best_possible() == 300 and play(10).best_possible() == 300 and play(0).best_possible() == 290 and play(4, 5).best_possible() == 279 and perfect.best_possible() == 300 and play(*[0] * 18, 3).best_possible() == 20 and play(10, 5).best_possible() == 280
