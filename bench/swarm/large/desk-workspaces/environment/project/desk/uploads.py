"""The uploads of the help desk."""


FIELDS = ("ticket", "name", "bytes")
NEEDED = ("ticket", "name", "bytes")


def create(db, **fields):
    """Saves a new upload and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO uploads ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One upload, or a `KeyError`."""
    row = db.execute("SELECT * FROM uploads WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no upload {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by name."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM uploads WHERE 1 = 1{where} ORDER BY "name", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole upload."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE uploads SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM uploads WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    ticket = fields.get("ticket")
    if ticket is not None:
        if not db.execute("SELECT 1 FROM tickets WHERE id = ?", (ticket,)).fetchone():
            raise ValueError(f"there is no ticket {ticket}")


LIMIT = 10_000_000


def room(db):
    """How many bytes may still be uploaded, never below 0."""
    row = db.execute("SELECT coalesce(sum(bytes), 0) AS sum FROM uploads WHERE 1 = 1").fetchone()
    return max(0, LIMIT - row["sum"])
