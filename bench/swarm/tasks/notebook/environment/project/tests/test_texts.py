import pytest

from notebook.texts import *


def test_texts():
    assert tags_of("Buy #Milk and #eggs, #milk") == ["eggs", "milk"]
    assert title_of("\n# Shopping \nmilk") == "Shopping"
