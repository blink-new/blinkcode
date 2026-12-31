# `workshop.transforms`

A transform is a tuple `(a, b, c, d, e, f)` that turns `(x, y)` into `(a*x + c*y + e, b*x + d*y + f)`. `move(dx, dy)`, `scale(sx, sy=None)` (one number for both when `sy` is missing) and `rotate(degrees, center=(0, 0))` (against the clock) make one; quarter turns are exact, without rounding errors. `chain(*transforms)` gives the one that does them from left to right; without any it changes nothing. `apply(transform, points)` gives a list of tuples. `inverse(transform)` undoes one; one that can't be undone is a `ValueError`. `parse(text)` reads the way SVG writes them, such as `translate(10,20) rotate(45 5 5) scale(2)`: numbers separated by commas or spaces, `translate` with one or two numbers, `rotate` with one or three, `scale` with one or two, `matrix` with six; as in SVG the last one is done first. What can't be read is a `ValueError`.

A transform is a tuple of exactly six floats, a point one of two. Points can be anything that can be gone through once.
