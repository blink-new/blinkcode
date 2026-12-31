def cheapest_tree(edges):
    leader = {}

    def lead(node):
        leader.setdefault(node, node)
        while leader[node] != node:
            leader[node] = leader[leader[node]]
            node = leader[node]
        return node

    kept = []
    for edge in sorted(edges, key=lambda edge: edge[2]):
        a, b = lead(edge[0]), lead(edge[1])
        if a != b:
            leader[a] = b
            kept.append(edge)
    return sum(edge[2] for edge in kept), kept


def parents(tree, root):
    found, waiting = {root: None}, [root]
    for node in waiting:
        for child in tree.get(node, []):
            if child in found:
                raise ValueError(f"{child!r} is reached twice")
            found[child] = node
            waiting.append(child)
    return found


def depths(tree, root):
    found = {}
    for node, parent in parents(tree, root).items():
        found[node] = 0 if parent is None and node == root else found[parent] + 1
    return found


def common(tree, root, a, b):
    above = parents(tree, root)
    for node in (a, b):
        if node not in above:
            raise KeyError(node)
    over = [a]
    while over[-1] != root:
        over.append(above[over[-1]])
    over = set(over)
    while b not in over:
        b = above[b]
    return b
