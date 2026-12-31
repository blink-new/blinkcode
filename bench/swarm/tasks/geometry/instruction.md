# Write the geometry package

`geometry` works with points in the plane, written as `(x, y)` tuples. Its five modules are only declared; write them. They don't use each other. Results with fractions are right when they are within 1e-9 of the exact value.

## `geometry/segments.py`

`length(a, b)`; `distance_to(point, a, b)`, the shortest distance from a point to the segment from `a` to `b`, which may be a single point; `crossing(a, b, c, d)`, the point that the segments `a`-`b` and `c`-`d` have in common, as floats, touching ends included; `None` when they have none, and also when they lie on one line and share more than one point; when they lie on one line and share exactly one end, it is that point.

## `geometry/polygons.py`

A polygon is a list of its corners in either direction, without the first one again at the end. `area(corners)` is never negative; `perimeter(corners)`; `centroid(corners)`, the centre of the area, or of the corners when the area is zero; `contains(corners, point)` is true inside and on the edge, also for polygons that are not convex; `is_convex(corners)` allows three corners on a line, but no polygon that crosses itself or has no area. Fewer than three corners are a `ValueError` everywhere.

## `geometry/hulls.py`

`hull(points)` gives the corners of the smallest convex polygon around the points, against the clock, beginning with the smallest `(x, y)`, without points in the middle of a side; one point or two different ones, and points on one line, give one or two ends. `diameter(points)` is the largest distance between two of them, `0` for fewer than two; it takes less than two seconds for 20,000 points. `smallest_box(points)` is `(x0, y0, x1, y1)`; without points it is a `ValueError`.

## `geometry/circles.py`

A circle is `(x, y, r)`. `overlap(a, b)` is the area two circles share. `meet(a, b)` gives the points where their edges meet, sorted, as a list of none, one (they touch) or two; the same circle twice is a `ValueError`. `around(a, b, c)` is the circle through three points; three on a line are a `ValueError`. `tangents(point, circle)` gives the points where the lines from `point` touch the circle, sorted: two from outside, the point itself on the edge, none from inside.

## `geometry/transforms.py`

A transform is a tuple `(a, b, c, d, e, f)` that turns `(x, y)` into `(a*x + c*y + e, b*x + d*y + f)`. `move(dx, dy)`, `scale(sx, sy=None)` (one number for both when `sy` is missing) and `rotate(degrees, center=(0, 0))` (against the clock) make one; quarter turns are exact, without rounding errors. `chain(*transforms)` gives the one that does them from left to right; without any it changes nothing. `apply(transform, points)` gives a list of tuples. `inverse(transform)` undoes one; one that can't be undone is a `ValueError`. `parse(text)` reads the way SVG writes them, such as `translate(10,20) rotate(45 5 5) scale(2)`: numbers separated by commas or spaces, `translate` with one or two numbers, `rotate` with one or three, `scale` with one or two, `matrix` with six; as in SVG the last one is done first. What can't be read is a `ValueError`.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_segments.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
