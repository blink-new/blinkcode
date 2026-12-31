import pytest

from planning.cron import *


def test_cron():
    from datetime import datetime
    assert parse_cron("0 9 * * mon-fri")[4] == (1, 2, 3, 4, 5)
    assert next_time("30 9 * * *", datetime(2024, 5, 1, 9, 30)) == datetime(2024, 5, 2, 9, 30)
