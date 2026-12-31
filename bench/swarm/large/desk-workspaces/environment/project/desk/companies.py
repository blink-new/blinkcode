"""The companies of the help desk."""


FIELDS = ("name", "domain")
NEEDED = ("name",)


def create(db, **fields):
    """Saves a new company and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO companies ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One company, or a `KeyError`."""
    row = db.execute("SELECT * FROM companies WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no company {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by name."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM companies WHERE 1 = 1{where} ORDER BY "name", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole company."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE companies SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM companies WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def by_domain(db, address):
    """The company whose domain an address of mail belongs to, or `None`."""
    domain = address.rpartition("@")[2].lower()
    row = db.execute("SELECT * FROM companies WHERE lower(domain) = ?", (domain,)).fetchone()
    return dict(row) if row else None
