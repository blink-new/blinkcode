"""The teams of the help desk."""


FIELDS = ("name", "size")
NEEDED = ("name",)


def create(db, **fields):
    """Saves a new team and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO teams ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One team, or a `KeyError`."""
    row = db.execute("SELECT * FROM teams WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no team {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by name."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM teams WHERE 1 = 1{where} ORDER BY "name", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole team."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE teams SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM teams WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def largest(db):
    """The team with the most people, the first by name of several, or `None`."""
    row = db.execute("SELECT * FROM teams WHERE 1 = 1 ORDER BY size DESC, name LIMIT 1").fetchone()
    return dict(row) if row else None
