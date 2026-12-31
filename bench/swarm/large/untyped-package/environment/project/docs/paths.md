# `workshop.paths`

`shortest(graph, start, end)` finds the way with the smallest sum in `{node: {neighbour: weight}}` and gives `(sum, [nodes])`, or `None` when there is none; of several ways with that sum, the one with the fewest nodes, and then the smallest list. From a node to itself it is `(0, [node])`. A node nobody knows is a `KeyError`, a negative weight anywhere a `ValueError`. `distances(graph, start)` is a dict from every node that can be reached to its sum. `steps(graph, start)` is the same with every weight counted as 1.

A node is a text and a weight a float. `steps` gives whole numbers.
