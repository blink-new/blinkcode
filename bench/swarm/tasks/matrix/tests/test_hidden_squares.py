# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from matrix.squares import *


def test_hidden():
    assert not is_magic([[1, 2], [3, 4]]) and is_magic([[1]]) and not is_magic([[5, 5, 5]] * 3) and not is_magic([]) and not is_magic([[1, 2, 3]]) and not is_magic([[2, 7, 6], [9, 5, 1], [4, 8, 3]])
    for size in [1, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14, 18]:
        assert is_magic(magic(size)), size
    for bad in [2, 0, -3]:
        with pytest.raises(ValueError):
            magic(bad)
    assert is_latin([["a", "b", "c"], ["b", "c", "a"], ["c", "a", "b"]]) and not is_latin([[1, 2], [1, 2]]) and not is_latin([[1, 1], [1, 1]]) and not is_latin([[1, 2]]) and not is_latin([]) and not is_latin([[1, 2], [2, 3]])
    easy = ["530070000", "600195000", "098000060", "800060003", "400803001", "700020006", "060000280", "000419005", "000080079"]
    assert solve_sudoku(easy) == ["534678912", "672195348", "198342567", "859761423", "426853791", "713924856", "961537284", "287419635", "345286179"]
    hard = ["8........", "..36.....", ".7..9.2..", ".5...7...", "....457..", "...1...3.", "..1....68", "..85...1.", ".9....4.."]
    import time
    begin = time.perf_counter()
    solved = solve_sudoku(hard)
    assert time.perf_counter() - begin < 10
    assert solved == ["812753649", "943682175", "675491283", "154237896", "369845721", "287169534", "521974368", "438526917", "796318452"]
    assert solve_sudoku(["55......."] + ["........."] * 8) is None and solve_sudoku(["12345678.", "........9"] + ["........."] * 7) is None
    for bad in [easy[:8], easy[:8] + ["00008007"], easy[:8] + ["00008007x"]]:
        with pytest.raises(ValueError):
            solve_sudoku(bad)
