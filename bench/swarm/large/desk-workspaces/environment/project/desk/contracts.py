"""The contracts of the help desk."""


FIELDS = ("company", "plan", "begins", "ends")
NEEDED = ("company", "plan", "begins")


def create(db, **fields):
    """Saves a new contract and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO contracts ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One contract, or a `KeyError`."""
    row = db.execute("SELECT * FROM contracts WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no contract {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by begins."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM contracts WHERE 1 = 1{where} ORDER BY "begins", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole contract."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE contracts SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM contracts WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    company = fields.get("company")
    if company is not None:
        if not db.execute("SELECT 1 FROM companies WHERE id = ?", (company,)).fetchone():
            raise ValueError(f"there is no company {company}")


def current(db, company, day):
    """The contract of a company that holds on a day, such as `2024-05-01`: the last that began."""
    row = db.execute(
        "SELECT * FROM contracts WHERE company = ? AND begins <= ? AND (ends IS NULL OR ends >= ?)"
        " ORDER BY begins DESC, id DESC LIMIT 1",
        (company, day, day),
    ).fetchone()
    return dict(row) if row else None
