# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from readers.rows import *


def test_hidden():
    assert read_rows('a,"b,c"\r\n"x ""y""","1\n2"') == [["a", "b,c"], ['x "y"', "1\n2"]]
    assert read_rows("") == [] and read_rows("\n") == [[""]] and read_rows("a\n\nb") == [["a"], [""], ["b"]]
    assert read_rows("a,\n") == [["a", ""]] and read_rows("a,") == [["a", ""]]
    assert read_rows("a;b,c", ";") == [["a", "b,c"]]
    assert read_rows('""') == [[""]] and read_rows("a\rb") == [["a"], ["b"]]
    for text, line in [('a\n"b"c', 2), ('a\nb"c', 2), ('a\n\n"b\nc', 3), ('"a\nb"\n"c', 3)]:
        with pytest.raises(ValueError, match=f"line {line}"):
            read_rows(text)
    assert write_rows([["a,b", 'q"q', " x", None, "l\nl", 1.5]]) == '"a,b","q""q"," x",,"l\nl",1.5\n'
    rows = [["a", "", 'x"'], ["\n", " ", ","]]
    assert read_rows(write_rows(rows)) == rows
    assert write_rows([["a,b", "c;d"]], ";") == 'a,b;"c;d"\n'
