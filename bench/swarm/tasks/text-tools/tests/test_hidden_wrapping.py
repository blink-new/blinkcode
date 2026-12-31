# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from texttools.wrapping import *


def test_hidden():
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
