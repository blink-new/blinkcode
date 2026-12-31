import pytest

from readers.versions import *


def test_versions():
    assert parse_version("1.2.3") == (1, 2, 3, (), "")
    assert compare("1.2.3", "1.10.0") == -1
    assert satisfies("1.4.0", "^1.2.3")
