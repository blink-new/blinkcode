from collections import Counter
from itertools import combinations

_RANKS = "23456789TJQKA"
_NAMES = [
    "high card", "pair", "two pairs", "three of a kind", "straight", "flush", "full house",
    "four of a kind", "straight flush",
]


def _check(cards, least=5, most=7):
    cards = list(cards)
    if not least <= len(cards) <= most or len(set(cards)) != len(cards):
        raise ValueError("wrong number of cards, or one of them twice")
    for card in cards:
        if len(card) != 2 or card[0] not in _RANKS or card[1] not in "CDHS":
            raise ValueError(f"there is no card {card!r}")
    return cards


def _value(hand):
    counts = Counter(_RANKS.index(card[0]) for card in hand)
    ranks = sorted(counts, key=lambda rank: (-counts[rank], -rank))
    shape = tuple(counts[rank] for rank in ranks)
    is_flush = len({card[1] for card in hand}) == 1
    is_straight = len(ranks) == 5 and ranks[0] - ranks[4] == 4
    if ranks == [12, 3, 2, 1, 0]:
        is_straight, ranks = True, [3, 2, 1, 0, -1]
    if is_straight or is_flush:
        kind = 8 if is_straight and is_flush else 5 if is_flush else 4
    else:
        kind = {(4, 1): 7, (3, 2): 6, (3, 1, 1): 3, (2, 2, 1): 2, (2, 1, 1, 1): 1}.get(shape, 0)
    return kind, ranks


def name(hand):
    return _NAMES[_value(_check(hand, most=5))[0]]


def best(cards):
    return list(max(combinations(_check(cards), 5), key=_value))


def winners(hands):
    every = [card for cards in hands.values() for card in cards]
    if not hands or len(set(every)) != len(every):
        raise ValueError("no hands, or a card is there twice")
    values = {person: _value(best(cards)) for person, cards in hands.items()}
    highest = max(values.values())
    return sorted(person for person, value in values.items() if value == highest)
