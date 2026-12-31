# `workshop.polygons`

A polygon is a list of its corners in either direction, without the first one again at the end. `area(corners)` is never negative; `perimeter(corners)`; `centroid(corners)`, the centre of the area, or of the corners when the area is zero; `contains(corners, point)` is true inside and on the edge, also for polygons that are not convex; `is_convex(corners)` allows three corners on a line, but no polygon that crosses itself or has no area. Fewer than three corners are a `ValueError` everywhere.

A point is a tuple of two floats, and the corners are a sequence of points.
