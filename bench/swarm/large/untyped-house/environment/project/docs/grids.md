# `workshop.grids`

A grid is a matrix of single signs, given as a list of equally long texts. `islands(grid, land="#")` gives the sizes of the connected pieces of land (up, down, left, right), largest first. `path_length(grid, wall="#")` is the smallest number of steps from `S` to `E` around walls, or `None`; a grid without exactly one of each is a `ValueError`. `life(grid, rounds=1)` plays Conway's game with `#` as alive and `.` as dead, everything outside dead, and gives a grid. `fill(grid, row, column, sign)` colours the connected piece of equal signs at that place; a place outside is an `IndexError`, also a negative one.

A grid that is given is a sequence of texts, one that comes back a list.
