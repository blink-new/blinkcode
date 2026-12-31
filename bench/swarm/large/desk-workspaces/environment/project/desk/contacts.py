"""The contacts of the help desk."""


FIELDS = ("company", "name", "mail")
NEEDED = ("name", "mail")


def create(db, **fields):
    """Saves a new contact and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO contacts ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One contact, or a `KeyError`."""
    row = db.execute("SELECT * FROM contacts WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no contact {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by name."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM contacts WHERE 1 = 1{where} ORDER BY "name", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole contact."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE contacts SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM contacts WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    company = fields.get("company")
    if company is not None:
        if not db.execute("SELECT 1 FROM companies WHERE id = ?", (company,)).fetchone():
            raise ValueError(f"there is no company {company}")


def merge(db, keep, other):
    """Two entries of one person become one: what `keep` lacks comes from `other`, which goes."""
    first, second = get(db, keep), get(db, other)
    if keep == other:
        raise ValueError("these are the same")
    company = first["company"] or second["company"]
    db.execute("UPDATE contacts SET company = ? WHERE id = ?", (company, keep))
    db.execute("DELETE FROM contacts WHERE id = ?", (other,))
    return get(db, keep)
