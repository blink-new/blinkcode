# `workshop.circles`

A circle is `(x, y, r)`. `overlap(a, b)` is the area two circles share. `meet(a, b)` gives the points where their edges meet, sorted, as a list of none, one (they touch) or two; the same circle twice is a `ValueError`. `around(a, b, c)` is the circle through three points; three on a line are a `ValueError`. `tangents(point, circle)` gives the points where the lines from `point` touch the circle, sorted: two from outside, the point itself on the edge, none from inside.

A point is a tuple of two floats, a circle one of three.
