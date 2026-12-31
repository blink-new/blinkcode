"""The webhooks of the help desk."""


FIELDS = ("url", "event", "failed")
NEEDED = ("url", "event")


def create(db, **fields):
    """Saves a new webhook and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO webhooks ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One webhook, or a `KeyError`."""
    row = db.execute("SELECT * FROM webhooks WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no webhook {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by url."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM webhooks WHERE 1 = 1{where} ORDER BY "url", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole webhook."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE webhooks SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM webhooks WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def targets(db, event):
    """The addresses that want to hear of an event, without those that failed three times or more."""
    rows = db.execute(
        "SELECT url FROM webhooks WHERE event IN (?, '*') AND coalesce(failed, 0) < 3 ORDER BY url", (event,)
    )
    return [row["url"] for row in rows]


def failed(db, id):
    """Counts a failure. Gives whether it is switched off now."""
    get(db, id)
    db.execute("UPDATE webhooks SET failed = coalesce(failed, 0) + 1 WHERE id = ?", (id,))
    return get(db, id)["failed"] >= 3
