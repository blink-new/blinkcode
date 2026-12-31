# `workshop.hulls`

`hull(points)` gives the corners of the smallest convex polygon around the points, against the clock, beginning with the smallest `(x, y)`, without points in the middle of a side; one point or two different ones, and points on one line, give one or two ends. `diameter(points)` is the largest distance between two of them, `0` for fewer than two; it takes less than two seconds for 20,000 points. `smallest_box(points)` is `(x0, y0, x1, y1)`; without points it is a `ValueError`.

A point is a tuple of two floats. Points can be anything that can be gone through once.
