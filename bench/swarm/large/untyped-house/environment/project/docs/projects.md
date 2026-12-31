# `workshop.projects`

`plan(tasks)` takes a dict from name to `(length, [names it needs])` and gives a dict from name to `(start, end, slack)`: each task starts as early as it can, the first at 0, and `slack` is how much later it could start without the whole ending later. A circle, an unknown name and a negative length are a `ValueError`. `critical(tasks)` lists the tasks without slack, by start and then name. `with_people(tasks, count)` gives a dict from name to `(start, end, person)` for `count` people (at least 1, else a `ValueError`) who each do one task at a time: whenever somebody is free, the lowest number takes, among the tasks whose needs are done, the one with the longest way to the end of the whole (its own length included), then the first name. Tasks of length 0 take a person, too, but no time.

A task is a tuple of its length, a whole number, and a sequence of the names it needs. All numbers that come back are whole numbers.
