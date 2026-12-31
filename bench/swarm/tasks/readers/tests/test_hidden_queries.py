# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from readers.queries import *


def test_hidden():
    assert parse_query("a=1&a=2&&c&d=") == {"a": "2", "c": "", "d": ""}
    assert parse_query("t[]=1&t[]=2&u[]=") == {"t": ["1", "2"], "u": [""]}
    assert parse_query("a[b]=1&a[c][d]=2") == {"a": {"b": "1", "c": {"d": "2"}}}
    assert parse_query("n=%C3%A9%2B%zz&x=%ff&y=a=b") == {"n": "é+%zz", "x": "\ufffd", "y": "a=b"}
    assert parse_query("") == {} and parse_query("?") == {}
    assert parse_query("a[b][]=1&a[b][]=2") == {"a": {"b": ["1", "2"]}}
    parse_query("a[1][2][3][4][5]=x")
    for bad in ["a[1][2][3][4][5][6]=x", "a=1&a[b]=2", "a[b]=1&a=2", "a[]=1&a[b]=2"]:
        with pytest.raises(ValueError):
            parse_query(bad)
    assert build_query({"a b": "é&", "n": None, "t": True, "l": [1, 2], "d": {"x y": {"z": 1}}}) == "a+b=%C3%A9%26&t=true&l[]=1&l[]=2&d[x+y][z]=1"
    data = {"q": "a/b?c", "l": ["", "~"], "d": {"k": "v"}}
    assert parse_query(build_query(data)) == data
