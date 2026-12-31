# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from planning.limits import *


def test_hidden():
    now = [100]
    bucket = Bucket(2, 5, lambda: now[0])
    assert bucket.wait(5) == 0 and bucket.take(5) and not bucket.take() and bucket.wait() == 0.5 and bucket.wait(4) == 2 and bucket.wait(6) is None
    now[0] = 100.5
    assert bucket.take() and not bucket.take()
    now[0] = 200
    assert not bucket.take(6) and bucket.take(5) and not bucket.take()
    now[0] = 199
    assert not bucket.take() and bucket.wait() == 0.5
    now[0] = 201
    assert bucket.take(2) and not bucket.take()
    for bad in [(0, 1), (1, 0)]:
        with pytest.raises(ValueError):
            Bucket(*bad, lambda: 0)
    tenths = Bucket(10, 1, lambda: now[0])
    assert tenths.take()
    now[0] = 201.1
    assert tenths.take()
    now[0] = 0
    window = Window(2, 10, lambda: now[0])
    assert window.take()
    now[0] = 9
    assert window.take() and not window.take()
    now[0] = 9.9
    assert not window.take()
    now[0] = 10
    assert window.take() and not window.take()
    now[0] = 19
    assert window.take() and not window.take()
    assert [backoff(n) for n in (1, 2, 6, 7, 8, 5000)] == [1, 2, 32, 60, 60, 60] and backoff(3, base=0.5, most=1) == 1 and backoff(4, base=10, most=1000, random=lambda: 0.25) == 20 and backoff(1, base=100) == 60 and backoff(5000, base=0) == 0
    with pytest.raises(ValueError):
        backoff(0)
