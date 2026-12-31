# Make eight handlers answer the same way

Every handler gets a request as a dict with `method`, `body` (a dict, or missing), `query` (a dict of texts, or missing) and `user` (`{"id": ..., "role": "admin" | "editor" | "viewer"}`, or missing), and today gives a bare value or raises. From now on all eight behave the same way:

1. The answer is always `(status, data)`. Errors are `(status, {"error": <code>, "field": <name or None>})`.
2. Without `user`: 401, `"unauthenticated"`. This is looked at first.
3. `list`: `GET`. `query` may hold `limit` (1 to 100, 20 when missing) and `after` (an id). The answer is 200 with `{"items": [...], "next": <id or None>}`: the entries with an id above `after`, in order of id, and `next` is the id of the last one given if there are more. A `limit` or `after` that isn't a whole number in range (an `after` below 0 isn't): 400, `"invalid"`, with the field.
4. `create`: `POST`, for `admin` and `editor`; others get 403, `"forbidden"`. The body must have exactly the two fields of the module, the text not empty after its spaces are cut off (and kept without them), and the number a whole number of 0 or more (`True` is none). A missing field: 400 `"missing"`; a wrong value: 400 `"invalid"`; a field that doesn't belong there: 400 `"unknown"`; looked at in this order, and in each step in the order of the fields as the module names them (unknown ones by name). The answer is 201 with the new entry; ids count from 1.
5. `remove`: `DELETE` with the id as `id` in `query`, for `admin` only (403). An id nobody has, or that is no number: 404, `"not_found"`. The answer is 204 with `None`. Ids aren't used again.
6. Any other method on a handler: 405, `"method"`, after the 401.

`handle(request)` in each module chooses by method; `reset()` empties the module's entries and starts counting anew.

## `api/users.py`

The two fields of a user: `name` (a text) and `age` (a number).

## `api/orders.py`

The two fields of an order: `customer` (a text) and `cents` (a number).

## `api/products.py`

The two fields of a product: `title` (a text) and `stock` (a number).

## `api/tickets.py`

The two fields of a ticket: `subject` (a text) and `priority` (a number).

## `api/rooms.py`

The two fields of a room: `label` (a text) and `seats` (a number).

## `api/trips.py`

The two fields of a trip: `city` (a text) and `days` (a number).

## `api/books.py`

The two fields of a book: `author` (a text) and `pages` (a number).

## `api/songs.py`

The two fields of a song: `artist` (a text) and `seconds` (a number).

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_users.py`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
