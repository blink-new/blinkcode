"""The locations of the help desk."""


FIELDS = ("company", "city", "street")
NEEDED = ("company", "city")


def create(db, **fields):
    """Saves a new location and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO locations ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One location, or a `KeyError`."""
    row = db.execute("SELECT * FROM locations WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no location {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by city."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM locations WHERE 1 = 1{where} ORDER BY "city", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole location."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE locations SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM locations WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    company = fields.get("company")
    if company is not None:
        if not db.execute("SELECT 1 FROM companies WHERE id = ?", (company,)).fetchone():
            raise ValueError(f"there is no company {company}")


def cities(db):
    """Each city once, with the number of companies that have a place there."""
    rows = db.execute(
        "SELECT city, count(DISTINCT company) AS count FROM locations WHERE 1 = 1 GROUP BY city ORDER BY city"
    )
    return {row["city"]: row["count"] for row in rows}
