# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from games.poker import *


def test_hidden():
    hands = {
        "straight flush": "5D 4D AD 3D 2D", "four of a kind": "9C 9D 9H 9S 2C", "full house": "9C 9D 9H 2S 2C", "flush": "2H 9H KH 4H 5H", "straight": "TC JD QH KS AC",
        "three of a kind": "9C 9D 9H 3S 2C", "two pairs": "9C 9D 3H 3S 2C", "pair": "9C 9D 4H 3S 2C", "high card": "JC QD KH AS 2C",
    }
    for wanted, cards in hands.items():
        assert name(cards.split()) == wanted, cards
    assert best("2C 9C 9D KH 9H KD 3S".split()) == "9C 9D KH 9H KD".split() and name(best("AH 2H 3H 4H 5H 6H 6S".split())) == "straight flush" and best("AH 2H 3H 4H 5H 6H 6S".split()) == "2H 3H 4H 5H 6H".split()
    assert name(best("2C 2D 3C 3D 4C 4D 9S".split())) == "two pairs" and set(best("2C 2D 3C 3D 4C 4D 9S".split())) == set("3C 3D 4C 4D 9S".split())
    def win(**hands):
        return winners({person: cards.split() for person, cards in hands.items()})
    assert win(a="AC 2D 3H 4S 5C", b="2C 3D 4H 5S 6C") == ["b"] and win(a="KC KD 2H 3S 4C", b="KH KS 2C 3D 4H") == ["a", "b"] and win(a="KC KD 2H 3S 5C", b="KH KS 2C 3D 4H") == ["a"]
    assert win(a="2C 2D 2H 3S 3C", b="AC AD KH KS QC") == ["a"] and win(a="4C 4D 9H 9S AC", b="5C 5D 9C 9D 2C") == ["b"] and win(a="3C 3D 3H AS AC", b="4C 4D 4H 2S 2C") == ["b"] and win(z="2C 3C 4C 5C 7C", b="2D 3D 4D 5D 7D", c="2H 3H 4H 5H 7S") == ["b", "z"]
    for bad in ["AS KS QS JS", "AS KS QS JS TS 9S", "AS AS QS JS TS", "1S KS QS JS TS", "AX KS QS JS TS", "10S KS QS JS TS"]:
        with pytest.raises(ValueError):
            name(bad.split())
    for bad in [{}, {"a": "AS KS QS JS TS".split(), "b": "AS KD QD JD TD".split()}, {"a": ["AS"]}]:
        with pytest.raises(ValueError):
            winners(bad)
