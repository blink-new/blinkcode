import pytest

from matrix.grids import *


def test_grids():
    assert islands(["##.", "..#"]) == [2, 1]
    assert path_length(["S.E"]) == 2
