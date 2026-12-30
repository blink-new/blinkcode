import pytest

from planning.limits import *


def test_limits():
    now = [0]
    bucket = Bucket(1, 2, lambda: now[0])
    assert bucket.take() and bucket.take() and not bucket.take()
    assert backoff(3) == 4
