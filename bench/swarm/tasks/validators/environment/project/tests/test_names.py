import pytest

from validators.names import *


def test_names():
    assert is_host("example.com") and is_email("a.b@example.com")
    assert split_host("www.example.com") == ("www", "example.com")
