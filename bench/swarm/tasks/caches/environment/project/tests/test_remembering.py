import pytest

from caches.remembering import *


def test_remembering():
    calls = []
    @remember
    def double(a):
        calls.append(a)
        return a * 2
    assert double(2) == 4 and double(2) == 4 and calls == [2]
