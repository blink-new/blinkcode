# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from validators.books import *


def test_hidden():
    assert is_isbn("0-8044-2957-X") and is_isbn("080442957x") and not is_isbn("0-8044-2957-0")
    assert not is_isbn("978-3-16-148410-1") and not is_isbn("978--3161484100") and not is_isbn("X804429570")
    assert not is_isbn("9773161484103") and not is_isbn("") and not is_isbn("0-306-40615-2 ")
    assert to_isbn10("978-0-306-40615-7") == "0306406152" and to_isbn10("978 0 8044 2957 3") == "080442957X"
    assert to_isbn10("0-8044-2957-x") == "080442957X" and to_isbn13("978-3-16-148410-0") == "9783161484100"
    for bad in ["979-10-90636-07-1", "123"]:
        with pytest.raises(ValueError):
            to_isbn10(bad)
    assert to_isbn13("979-10-90636-07-1") == "9791090636071"
    with pytest.raises(ValueError):
        to_isbn13("0306406153")
