# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from readers.durations import *


def test_hidden():
    assert parse_duration("2D4h") == 187200 and parse_duration("1.5 h") == 5400 and parse_duration("90") == 90
    assert parse_duration("250ms") == 0.25 and parse_duration("-1m 1.5s") == -61.5 and parse_duration("1w") == 604800
    assert parse_duration(" 1m2ms ") == pytest.approx(60.002)
    for bad in ["", "h", "1x", "1m 1h", "1h 1h", "1.5h 3m", "1h x", "1 2", "--1s", "-", "1h,2m", "1e3s"]:
        with pytest.raises(ValueError):
            parse_duration(bad)
    assert format_duration(0) == "0s" and format_duration(93603) == "1d 2h 3s" and format_duration(-61.5) == "-1m 1s 500ms"
    assert format_duration(0.0004) == "0s" and format_duration(59.9996) == "1m" and format_duration(1209600) == "14d"
    assert format_duration(0.0005) == "1ms"
