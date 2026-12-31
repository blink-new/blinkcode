# `workshop.order`

`order(needs)` takes a dict from a task to the tasks it needs first and gives all tasks in an order that works; whenever several could be next, the smallest comes first. A circle is a `CircleError`, a `ValueError` whose `circle` is a list of tasks along one circle, each needed by the one before it, beginning with the smallest in it and without it again at the end. `stages(needs)` gives a list of sorted lists: every task in the earliest stage in which all it needs is done.

A task is a text. What a task needs can be anything that can be gone through.
