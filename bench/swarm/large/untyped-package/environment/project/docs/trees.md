# `workshop.trees`

`cheapest_tree(edges)` takes `(a, b, weight)` edges without direction and gives `(sum, [edges])` of the cheapest ones that keep everything together that is connected (one tree for each part); the edges as they were given, sorted by weight and then as they came. `parents(tree, root)` takes `{node: [children]}` and gives a dict from every node below `root`, and `root` itself, to its parent (`None` for the root); a node that is reached twice is a `ValueError`. `depths(tree, root)` the same with the distance from the root. `common(tree, root, a, b)` is the lowest node that has both below it or is one of them; a node that is neither `root` nor below it is a `KeyError`.

A node is a text. An edge is a tuple of two nodes and a weight, which is a float. Edges and children can be anything that can be gone through.
