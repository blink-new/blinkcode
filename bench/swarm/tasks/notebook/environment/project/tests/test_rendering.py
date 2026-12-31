import pytest

from notebook.rendering import *


def test_rendering():
    assert ago("2024-05-01T10:00:00", "2024-05-01T10:05:30") == "5 min ago"
    assert highlight("Buy milk", ["MILK"]) == "Buy [milk]"
