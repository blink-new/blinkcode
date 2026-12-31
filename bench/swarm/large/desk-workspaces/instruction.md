# Let one help desk serve several customers

The package `desk` is a help desk for one customer: twenty modules, each with a table of its own, and `desk/api.py`, the way in from the web. From now on one installation serves several customers. Each has a **workspace**, and nobody ever sees or changes anything of another one.

## What is shared

- `desk/access.py` is new. `Access(user, workspace, role)` says who asks: a name, the number of a workspace, and `"viewer"`, `"editor"` or `"admin"`; another role is a `ValueError`, and nobody can change an `Access` once it is made. `access.require(role)` does nothing when the role is at least this one, and raises `Denied`, an `Exception` of the same module, otherwise.
- `desk/schema.py`: every table gets a column `workspace`, a whole number that is never empty. A new table `audit` holds who changed what.
- `desk/audit.py` is new. `record(db, access, action, resource, item)` writes down one change. `entries(db, access, limit=50)` gives those of the workspace as dicts with `workspace`, `user`, `action`, `resource` and `item`, the newest first; only an admin may see them.

## In each of the twenty modules

- Every function that takes `db` takes `access` right behind it.
- Whatever is read, counted, added up, searched or changed is that of `access.workspace` and nothing else. Something of another workspace is as if it wasn't there: a `KeyError` where an unknown number is one.
- A reference to something of another workspace is a `ValueError`, as one to something that doesn't exist is today.
- Reading is for everybody. What changes something needs an editor. `delete`, and `merge` in `contacts`, need an admin. That is looked at first, before anything else.
- Every change is recorded once it is done, with the name of the function as the action (`create`, `update`, `delete`, `pay`, ...), the name of the module as the resource, and the number of the item, or `None` for `rename` in `tags`, which has none. `finish` in `reminders` records each one. A function that makes its change by calling `create` records nothing beyond that.
- The dicts that the functions give have `workspace` in them now. Nothing else about them changes, and neither does what the functions do.

## `desk/api.py`

A request has `user`, `workspace` and `role` beside the rest. When one is missing or the role is unknown, the answer is `401`. `Denied` is `403`. A path that doesn't exist is `404` before that.

## The tests

The tests in `tests/` call the functions as they are today. Bring them along, and add what shows that the workspaces are apart.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_tickets.py`. Use only the standard library.
