# `workshop.ranking`

`rank(links, damping=0.85, rounds=100)` is the PageRank of the nodes in `{node: [linked nodes]}`: all begin equal, their sum is always 1, a node without links gives its share to all nodes equally, and a link that is there twice counts twice. Without nodes it is an empty dict. `reach(links, start, most=None)` is the set of nodes that can be reached in at most `most` steps, `start` included; without a limit all. `between(edges)` counts for each node of edges without direction how many shortest ways between two other nodes go through it (each pair counted once; when there are several shortest ways, the share of them), as a dict of floats.

A node is a text. The links of a node are a sequence for `rank`, and for `reach` anything that can be gone through.
