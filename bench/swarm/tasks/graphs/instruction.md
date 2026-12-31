# Write the graph algorithms

`graphs` works with graphs written as dicts. Its six modules are only declared; write them. They don't use each other. A node that is named only as a neighbour exists too. Graphs may have thousands of nodes in one chain, so recursion is no way.

## `graphs/order.py`

`order(needs)` takes a dict from a task to the tasks it needs first and gives all tasks in an order that works; whenever several could be next, the smallest comes first. A circle is a `CircleError`, a `ValueError` whose `circle` is a list of tasks along one circle, each needed by the one before it, beginning with the smallest in it and without it again at the end. `stages(needs)` gives a list of sorted lists: every task in the earliest stage in which all it needs is done.

## `graphs/paths.py`

`shortest(graph, start, end)` finds the way with the smallest sum in `{node: {neighbour: weight}}` and gives `(sum, [nodes])`, or `None` when there is none; of several ways with that sum, the one with the fewest nodes, and then the smallest list. From a node to itself it is `(0, [node])`. A node nobody knows is a `KeyError`, a negative weight anywhere a `ValueError`. `distances(graph, start)` is a dict from every node that can be reached to its sum. `steps(graph, start)` is the same with every weight counted as 1.

## `graphs/groups.py`

`components(edges, nodes=())` puts the nodes that are connected, in whatever direction, together: a list of sorted lists, the largest first, then by their smallest node; `nodes` names those that may have no edge. `strong(graph)` does it for `{node: [neighbours]}` with directions: two nodes are together when each can be reached from the other; same order. `bridges(edges)` gives the edges, as sorted pairs in a sorted list, without which more would fall apart; an edge that is there twice is no bridge, and an edge from a node to itself never is.

## `graphs/trees.py`

`cheapest_tree(edges)` takes `(a, b, weight)` edges without direction and gives `(sum, [edges])` of the cheapest ones that keep everything together that is connected (one tree for each part); the edges as they were given, sorted by weight and then as they came. `parents(tree, root)` takes `{node: [children]}` and gives a dict from every node below `root`, and `root` itself, to its parent (`None` for the root); a node that is reached twice is a `ValueError`. `depths(tree, root)` the same with the distance from the root. `common(tree, root, a, b)` is the lowest node that has both below it or is one of them; a node that is neither `root` nor below it is a `KeyError`.

## `graphs/matching.py`

`pair(likes)` takes a dict from a person to a list of things they'd take and gives a dict from person to thing in which as many as possible get one, each thing going to one person. Every largest answer is right. `two_sides(edges)` divides the nodes of edges without direction into two sorted lists so that no edge has both ends on one side, or gives `None`; the smallest node of each connected part is on the first side. `flow(edges, source, sink)` takes `(from, to, capacity)` edges with whole numbers, several between two nodes allowed, and gives the largest flow; the same node twice is a `ValueError`.

## `graphs/ranking.py`

`rank(links, damping=0.85, rounds=100)` is the PageRank of the nodes in `{node: [linked nodes]}`: all begin equal, their sum is always 1, a node without links gives its share to all nodes equally, and a link that is there twice counts twice. Without nodes it is an empty dict. `reach(links, start, most=None)` is the set of nodes that can be reached in at most `most` steps, `start` included; without a limit all. `between(edges)` counts for each node of edges without direction how many shortest ways between two other nodes go through it (each pair counted once; when there are several shortest ways, the share of them), as a dict of floats.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_order.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
