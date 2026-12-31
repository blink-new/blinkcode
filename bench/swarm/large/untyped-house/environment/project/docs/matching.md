# `workshop.matching`

`pair(likes)` takes a dict from a person to a list of things they'd take and gives a dict from person to thing in which as many as possible get one, each thing going to one person. Every largest answer is right. `two_sides(edges)` divides the nodes of edges without direction into two sorted lists so that no edge has both ends on one side, or gives `None`; the smallest node of each connected part is on the first side. `flow(edges, source, sink)` takes `(from, to, capacity)` edges with whole numbers, several between two nodes allowed, and gives the largest flow; the same node twice is a `ValueError`.

People, things and nodes are texts, a capacity is a whole number. What is given can be anything that can be gone through.
