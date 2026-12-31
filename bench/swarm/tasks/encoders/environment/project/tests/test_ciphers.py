import pytest

from encoders.ciphers import *


def test_ciphers():
    assert shift("abc XYZ", 3) == "def ABC"
    assert morse("sos") == "... --- ..." and unmorse("... --- ...") == "SOS"
