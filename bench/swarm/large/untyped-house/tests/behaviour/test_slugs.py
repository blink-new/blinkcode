import pytest

from workshop.slugs import *


def test_slugs():
    assert slugify("  Crème brûlée -- à la carte! ") == "creme-brulee-a-la-carte"
    assert slugify("Straße & Smørrebrød Æther") == "strasse-smorrebrod-aether"
    assert slugify("one two three", 9) == "one-two"
    assert slugify("one two three", 7) == "one-two"
    assert slugify("one two three", 6) == "one"
    assert slugify("incomprehensible", 5) == "incom"
    assert slugify("!!!") == "n-a" and slugify("") == "n-a"
    assert unique_slug("A b", {"a-b", "a-b-2", "a-b-4"}) == "a-b-3"
    assert unique_slug("new", set()) == "new"
