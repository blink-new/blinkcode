import pytest

from readers.durations import *


def test_durations():
    assert parse_duration("1h 30m") == 5400
    assert format_duration(5400) == "1h 30m"
