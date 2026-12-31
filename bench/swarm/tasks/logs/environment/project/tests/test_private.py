import pytest

from logtools.private import *


def test_private():
    assert clean("mail ann@example.com from 10.0.0.1") == "mail <email> from <ip>"
    assert clean("password=hunter2 ok") == "password=*** ok"
