import pytest

from workshop.ini import *


def test_ini():
    assert parse("A=1\n[S One]\nb : x=y\n; no\n# no\n\nc=\n") == {"": {"a": "1"}, "S One": {"b": "x=y", "c": ""}}
    assert parse("[a]\nx = one\n  two\n\tthree\n") == {"a": {"x": "one\ntwo\nthree"}}
    assert parse('[a]\nx = "  a \\"b\\" \\\\ \\n "\n') == {"a": {"x": '  a "b" \\ \n '}}
    assert parse("[a]\nx=1\n[b]\n[a]\ny=2") == {"a": {"x": "1", "y": "2"}, "b": {}}
    assert parse("") == {}
    assert parse("url: http://x/?a=b") == {"": {"url": "http://x/?a=b"}}
    for text, line in [("[a]\nx=1\nX=2", 3), ("[a\n", 1), ("[a]\n\nwhat\n", 3), ("=1", 1)]:
        with pytest.raises(ValueError, match=f"line {line}"):
            parse(text)
