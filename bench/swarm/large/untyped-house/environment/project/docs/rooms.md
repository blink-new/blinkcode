# `workshop.rooms`

`fits(spans)` tells whether one person can go to all meetings. `rooms(meetings)` takes a dict from name to span and gives a dict from name to room number, 0 and up, with as few rooms as possible: in order of start (then of name) each meeting gets the lowest room that is free. `most_meetings(meetings)` gives the names of as many as possible that don't overlap, in order of time; of the meetings that could be next, the one that ends first, then the first name. `free(busy, day, length)` takes a dict from person to spans and gives all spans inside `day` in which everybody has time for at least `length`.

A span is a tuple of two whole numbers. Spans can be anything that can be gone through once.
