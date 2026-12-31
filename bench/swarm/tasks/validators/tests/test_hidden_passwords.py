# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from validators.passwords import *


def test_hidden():
    assert problems("") == ["short", "case", "digit"]
    assert problems("Xx7" + "é-ü." * 17) == ["long"]
    assert problems("Xx7" + "ab.." * 17) == []
    assert problems("Hello-annaX-77", name="Anna") == ["name"] and problems("Hello-ENILORAC-7a", name="caroline") == ["name"]
    assert problems("Hello-al-7788x", name="Al") == []
    assert problems("Hellooo-77xy") == [] and problems("Helloooo-77xy") == ["repeat"]
    assert problems("Kx-4321-qwerT") == ["run"] and problems("Kx-7-aBcD-pq") == ["run"] and problems("Kx-7890-pqVv") == [] and problems("Kx-6789-pqVv") == ["run"]
    assert problems("Kx-abc1234") == ["run"] and problems("Kxabc789zyx") == []
    assert problems("Winter2026!", forbidden=["winter2026!"]) == ["forbidden"]
    assert problems("aaaa") == ["short", "case", "digit", "repeat"]
