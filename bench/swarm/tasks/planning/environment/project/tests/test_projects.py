import pytest

from planning.projects import *


def test_projects():
    tasks = {"a": (3, []), "b": (2, ["a"]), "c": (1, ["a"])}
    assert plan(tasks) == {"a": (0, 3, 0), "b": (3, 5, 0), "c": (3, 4, 1)}
    assert critical(tasks) == ["a", "b"]
