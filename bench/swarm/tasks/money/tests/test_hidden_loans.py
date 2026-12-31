# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from money.loans import *


def test_hidden():
    from decimal import Decimal
    assert payment(20000000, "6", 360) == 119911 and payment(20000000, Decimal("6"), 360) == 119911 and payment(100, 0, 3) == 34
    rows = schedule(1000000, "12", 3)
    assert payment(1000000, "12", 3) == 340023
    assert [row["interest"] for row in rows] == [10000, 6700, 3367] and [row["left"] for row in rows] == [669977, 336654, 0] and rows[-1]["payment"] == 340021
    assert [row["payment"] for row in schedule(100, 0, 3)] == [34, 34, 32]
    early = schedule(5, 0, 4)
    assert [row["payment"] for row in early] == [2, 2, 1] and early[-1]["left"] == 0
    long = schedule(20000000, "6.25", 360)
    assert len(long) in (359, 360) and long[-1]["left"] == 0 and sum(row["principal"] for row in long) == 20000000 and all(row["payment"] == row["interest"] + row["principal"] for row in long)
    assert schedule(50, "12", 2)[0]["interest"] == 1
    for bad in [(0, 1, 1), (1, 1, 0), (1, -1, 1)]:
        with pytest.raises(ValueError):
            payment(*bad)
    with pytest.raises(TypeError):
        payment(100, 5.5, 12)
