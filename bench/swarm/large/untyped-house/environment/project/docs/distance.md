# `workshop.distance`

`distance(a, b)` is the smallest number of steps that turn `a` into `b`, where a step inserts, deletes or replaces one character, or swaps two neighbours (each part of the text is changed at most once: optimal string alignment, so `distance("ca", "abc") == 3`).
`closest(word, choices, most=2)` gives the choices whose distance from `word`, without regard to case, is at most `most`: nearest first, and in the order of `choices` where they are equally near. It must stay quick for 5,000 choices.

Words are texts, a distance is a whole number. Choices can be anything that can be gone through once.
