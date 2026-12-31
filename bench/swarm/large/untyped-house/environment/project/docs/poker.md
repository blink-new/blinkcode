# `workshop.poker`

Cards are texts such as `AS`, `TD`, `9H`, `2C` (ranks `23456789TJQKA`, suits `CDHS`). `name(hand)` of five cards is `"straight flush"`, `"four of a kind"`, `"full house"`, `"flush"`, `"straight"`, `"three of a kind"`, `"two pairs"`, `"pair"` or `"high card"`; the ace may also be the lowest card of a straight. `best(cards)` gives the best five of five to seven cards as a list, in the order they were given. `winners(hands)` takes a dict from person to cards (five to seven) and gives the sorted names of those with the best hand; suits never decide. Unknown cards, the same card twice (also in two hands) and wrong numbers are errors.

A card is a text of two signs, a person a text. A hand can be anything that can be gone through once; only the hands of `winners` are sequences.
