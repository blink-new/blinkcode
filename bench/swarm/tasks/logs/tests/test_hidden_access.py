# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from logtools.access import *


def test_hidden():
    line = '1.2.3.4 - ann [10/Oct/2024:13:55:36 -0700] "GET /a?b=1?c HTTP/1.1" 200 2326 "http://ref/" "Say \\"hi\\" \\\\ 1.0"\r\n'
    entry = parse_line(line)
    assert entry["time"].isoformat() == "2024-10-10T13:55:36-07:00" and entry["query"] == "b=1?c" and entry["agent"] == 'Say "hi" \\ 1.0' and entry["user"] == "ann" and entry["referrer"] == "http://ref/" and entry["ip"] == "1.2.3.4" and entry["method"] == "GET"
    short = '::1 - - [01/Jan/2024:00:00:00 +0000] "POST / HTTP/2" 503 -'
    entry = parse_line(short)
    assert (entry["user"], entry["size"], entry["query"], entry["referrer"], entry["agent"], entry["status"]) == (None, 0, "", None, None, 503)
    assert parse_line(short + ' "-" "-"')["agent"] is None
    for bad in ["", "nonsense", short.replace("Jan", "Xyz"), short.replace("POST / HTTP/2", "-"), short.replace("503", "5x3"), short + " more", short.replace("POST / HTTP/2", "GET /")]:
        assert parse_line(bad) is None, bad
    found = totals(iter([line, short, short, "\n", "bad", line.replace("/a?", "/b?"), ""]))
    assert found == {"requests": 4, "bytes": 4652, "errors": 2, "bad_lines": 1, "paths": [("/", 2), ("/a", 1), ("/b", 1)]}
    assert totals([]) == {"requests": 0, "bytes": 0, "errors": 0, "bad_lines": 0, "paths": []}
