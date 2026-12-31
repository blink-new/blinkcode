import pytest

from games.bowling import *


def test_bowling():
    game = Bowling()
    for pins in [3, 4, 10, 2, 5]:
        game.roll(pins)
    assert game.frames() == [7, 24, 31] and game.score() == 31 and game.frame == 4
