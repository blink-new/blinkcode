# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from planning.cron import *


def test_hidden():
    from datetime import datetime as D
    assert parse_cron("*/20 1-5/2,22 1,15 JAN,mar *")[:4] == ((0, 20, 40), (1, 3, 5, 22), (1, 15), (1, 3)) and parse_cron("50/4 0 * * 5-7") == ((50, 54, 58), (0,), tuple(range(1, 32)), tuple(range(1, 13)), (0, 5, 6)) and parse_cron("@Weekly") == parse_cron("0 0 * * 7")
    for bad in ["", "* * * *", "* * * * * *", "60 * * * *", "* 24 * * *", "* * 0 * *", "* * * 13 *", "* * * * 8", "5-1 * * * *", "*/0 * * * *", "a * * * *", "1, * * * *", "1/ * * * *", "* * * * mo", "@never", "-1 * * * *", "1-2-3 * * * *"]:
        with pytest.raises(ValueError):
            parse_cron(bad)
    assert next_time("*/15 * * * *", D(2024, 12, 31, 23, 45, 1)) == D(2025, 1, 1) and next_time("0 0 29 2 *", D(2024, 2, 29)) == D(2028, 2, 29) and next_time("0 0 30 2 *", D(2024, 1, 1)) is None
    assert next_time("0 12 13 * fri", D(2024, 5, 1)) == D(2024, 5, 3, 12) and next_time("0 12 13 * *", D(2024, 5, 1)) == D(2024, 5, 13, 12) and next_time("0 12 * * fri", D(2024, 5, 1)) == D(2024, 5, 3, 12) and next_time("0 12 */2 * fri", D(2024, 5, 3, 12)) == D(2024, 5, 17, 12)
    assert next_time("5 4 * * sun", D(2024, 5, 5, 4, 4, 59, 5)) == D(2024, 5, 5, 4, 5) and next_time("@monthly", D(2024, 1, 31)) == D(2024, 2, 1)
