import pytest

from texttools.slugs import *


def test_slugs():
    assert slugify("Hello World") == "hello-world"
    assert unique_slug("a", {"a"}) == "a-2"
