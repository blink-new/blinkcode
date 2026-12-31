import pytest

from validators.books import *


def test_books():
    assert is_isbn("978-3-16-148410-0")
    assert to_isbn13("0-306-40615-2") == "9780306406157"
