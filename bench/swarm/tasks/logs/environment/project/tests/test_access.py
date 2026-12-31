import pytest

from logtools.access import *


def test_access():
    line = '1.2.3.4 - ann [10/Oct/2024:13:55:36 -0700] "GET /a?b=1 HTTP/1.1" 200 2326 "http://ref/" "Agent 1.0"'
    assert parse_line(line)["path"] == "/a" and parse_line(line)["status"] == 200
    assert totals([line])["requests"] == 1
