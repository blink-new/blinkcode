import pytest

from readers.queries import *


def test_queries():
    assert parse_query("?a=1&b=x+y") == {"a": "1", "b": "x y"}
    assert build_query({"a": 1}) == "a=1"
