# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from matrix.grids import *


def test_hidden():
    assert islands(["#.#", ".#.", "#.#"]) == [1] * 5 and islands(["...", "..."]) == [] and islands(["###", "#.#", "###"]) == [8] and islands(["ab", "aa"], land="a") == [3]
    assert path_length(["S#E", "...", "###"]) == 4 and path_length(["S#E", "##.", "..."]) is None and path_length(["S..", ".#.", "..E"]) == 4 and path_length(["SxE", "..."], wall="x") == 4
    for bad in [["S.."], ["SSE"], ["S.", "S.", "E."], ["S.E", ".."], []]:
        with pytest.raises(ValueError):
            path_length(bad)
    assert life([".....", "..#..", "..#..", "..#..", "....."]) == [".....", ".....", ".###.", ".....", "....."] and life(["##", "##"], 5) == ["##", "##"] and life(["#"]) == ["."] and life(["#."], 0) == ["#."]
    glider = [".#...", "..#..", "###..", ".....", "....."]
    assert life(glider, 4) == [".....", "..#..", "...#.", ".###.", "....."]
    assert fill(["aab", "abb", "bba"], 0, 0, "x") == ["xxb", "xbb", "bba"] and fill(["aa"], 0, 1, "a") == ["aa"] and fill(["ab"], 0, 1, "a") == ["aa"]
    for bad in [(-1, 0), (0, 2), (1, 0)]:
        with pytest.raises(IndexError):
            fill(["ab"], *bad, "x")
    big = ["." * 200] * 200
    assert fill(big, 5, 5, "#") == ["#" * 200] * 200
