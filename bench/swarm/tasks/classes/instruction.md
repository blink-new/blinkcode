# Turn six kinds of dicts into classes

The six modules of `records` make plain dicts with a function `make_...`. Replace it in each of them by a dataclass, and change the functions beside it so that they work with its objects. The same holds for all six:

1. A field that has a default may be left out; no two objects share a list, neither with each other nor with the list they were given.
2. A value of another type is a `TypeError`, exactly: `True` is no `int`, and a tuple no `list`. A negative number is a `ValueError`.
3. `to_dict()` gives a dict with all fields, whose list can be changed without changing the object. `from_dict(data)` is the way back: a missing field without a default is a `TypeError`; fields that don't exist are a `ValueError` with the message `unknown: a, b`, sorted.
4. `with_...(item, value=True)` gives a changed copy, which shares no list with the first, and leaves the item as it was.
5. `total_...(items)` adds up the number of all. `by_...(items)` gives a dict from the second field to a list of the items, with sorted keys and the items sorted as it is said below.

## `records/invoice.py`

The class is `Invoice` with, in this order, `number` (int), `customer` (str), `cents` (int), `paid` (bool, `False`) and `notes` (list, empty). The functions are `with_paid(item, value=True)`, `total_cents(items)` and `by_customer(items)`, which sorts by `cents`, the largest first, then by `number`.

## `records/employee.py`

The class is `Employee` with, in this order, `name` (str), `team` (str), `salary` (int), `remote` (bool, `False`) and `skills` (list, empty). The functions are `with_remote(item, value=True)`, `total_salary(items)` and `by_team(items)`, which sorts by `salary`, the largest first, then by `name`.

## `records/vehicle.py`

The class is `Vehicle` with, in this order, `plate` (str), `brand` (str), `km` (int), `electric` (bool, `False`) and `repairs` (list, empty). The functions are `with_electric(item, value=True)`, `total_km(items)` and `by_brand(items)`, which sorts by `km`, the largest first, then by `plate`.

## `records/article.py`

The class is `Article` with, in this order, `title` (str), `author` (str), `words` (int), `draft` (bool, `True`) and `tags` (list, empty). The functions are `with_draft(item, value=True)`, `total_words(items)` and `by_author(items)`, which sorts by `words`, the largest first, then by `title`.

## `records/device.py`

The class is `Device` with, in this order, `serial` (str), `owner` (str), `watts` (int), `online` (bool, `False`) and `errors` (list, empty). The functions are `with_online(item, value=True)`, `total_watts(items)` and `by_owner(items)`, which sorts by `watts`, the largest first, then by `serial`.

## `records/recipe.py`

The class is `Recipe` with, in this order, `title` (str), `cook` (str), `minutes` (int), `vegan` (bool, `False`) and `steps` (list, empty). The functions are `with_vegan(item, value=True)`, `total_minutes(items)` and `by_cook(items)`, which sorts by `minutes`, the largest first, then by `title`.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_invoice.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
