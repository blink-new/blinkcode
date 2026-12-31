# `workshop.groups`

`components(edges, nodes=())` puts the nodes that are connected, in whatever direction, together: a list of sorted lists, the largest first, then by their smallest node; `nodes` names those that may have no edge. `strong(graph)` does it for `{node: [neighbours]}` with directions: two nodes are together when each can be reached from the other; same order. `bridges(edges)` gives the edges, as sorted pairs in a sorted list, without which more would fall apart; an edge that is there twice is no bridge, and an edge from a node to itself never is.

A node is a text, an edge a tuple of two. Edges, nodes and neighbours can be anything that can be gone through once.
