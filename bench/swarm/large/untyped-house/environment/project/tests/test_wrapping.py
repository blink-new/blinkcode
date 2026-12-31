import pytest

from workshop.wrapping import *


def test_wrapping():
    assert wrap("a\n b\t c", 3) == ["a b", "c"]
    assert wrap("abcdefgh ij k", 3) == ["abc", "def", "gh", "ij", "k"]
    assert wrap("abcdefg h", 3) == ["abc", "def", "g h"]
    assert wrap("abc def", 3) == ["abc", "def"]
    assert wrap("  ", 5) == []
    assert wrap("x abcdef", 3) == ["x", "abc", "def"]
    with pytest.raises(ValueError):
        wrap("a", 0)
    assert justify("aa bb cc dd", 9) == ["aa  bb cc", "dd"]
    assert justify("this is an example of text", 10) == ["this is an", "example of", "text"]
    assert justify("a b c dddddd", 8) == ["a   b  c", "dddddd"]
    assert justify("longword a", 8) == ["longword", "a"]
    assert justify("", 4) == []
