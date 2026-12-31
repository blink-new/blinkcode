# `workshop.segments`

`length(a, b)`; `distance_to(point, a, b)`, the shortest distance from a point to the segment from `a` to `b`, which may be a single point; `crossing(a, b, c, d)`, the point that the segments `a`-`b` and `c`-`d` have in common, as floats, touching ends included; `None` when they have none, and also when they lie on one line and share more than one point; when they lie on one line and share exactly one end, it is that point.

A point is a tuple of two floats.
