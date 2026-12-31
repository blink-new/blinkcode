# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from texttools.slugs import *


def test_hidden():
    assert slugify("  Crème brûlée -- à la carte! ") == "creme-brulee-a-la-carte"
    assert slugify("Straße & Smørrebrød Æther") == "strasse-smorrebrod-aether"
    assert slugify("one two three", 9) == "one-two"
    assert slugify("one two three", 7) == "one-two"
    assert slugify("one two three", 6) == "one"
    assert slugify("incomprehensible", 5) == "incom"
    assert slugify("!!!") == "n-a" and slugify("") == "n-a"
    assert unique_slug("A b", {"a-b", "a-b-2", "a-b-4"}) == "a-b-3"
    assert unique_slug("new", set()) == "new"
