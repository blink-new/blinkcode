"""The reminders of the help desk."""


FIELDS = ("ticket", "at", "done")
NEEDED = ("ticket", "at")


def create(db, **fields):
    """Saves a new reminder and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO reminders ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One reminder, or a `KeyError`."""
    row = db.execute("SELECT * FROM reminders WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no reminder {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by at."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM reminders WHERE 1 = 1{where} ORDER BY "at", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole reminder."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE reminders SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM reminders WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    ticket = fields.get("ticket")
    if ticket is not None:
        if not db.execute("SELECT 1 FROM tickets WHERE id = ?", (ticket,)).fetchone():
            raise ValueError(f"there is no ticket {ticket}")


def due(db, now):
    """What has to be done by now and isn't, the oldest first."""
    rows = db.execute("SELECT * FROM reminders WHERE at <= ? AND coalesce(done, 0) = 0 ORDER BY at, id", (now,))
    return [dict(row) for row in rows]


def finish(db, ids):
    """Marks several as done, all or none."""
    for id in ids:
        get(db, id)
    for id in ids:
        db.execute("UPDATE reminders SET done = 1 WHERE id = ?", (id,))
    return len(ids)
