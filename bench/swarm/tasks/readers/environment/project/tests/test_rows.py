import pytest

from readers.rows import *


def test_rows():
    assert read_rows("a,b\n1,2\n") == [["a", "b"], ["1", "2"]]
    assert write_rows([["a", 1]]) == "a,1\n"
