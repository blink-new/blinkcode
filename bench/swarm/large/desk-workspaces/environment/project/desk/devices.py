"""The devices of the help desk."""


FIELDS = ("contact", "serial", "model")
NEEDED = ("serial",)


def create(db, **fields):
    """Saves a new device and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO devices ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One device, or a `KeyError`."""
    row = db.execute("SELECT * FROM devices WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no device {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by serial."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM devices WHERE 1 = 1{where} ORDER BY "serial", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole device."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE devices SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM devices WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    contact = fields.get("contact")
    if contact is not None:
        if not db.execute("SELECT 1 FROM contacts WHERE id = ?", (contact,)).fetchone():
            raise ValueError(f"there is no contact {contact}")


def hand_over(db, id, contact):
    """Gives a device to another person, or to nobody with `None`."""
    get(db, id)
    if contact is not None:
        if not db.execute("SELECT 1 FROM contacts WHERE id = ?", (contact,)).fetchone():
            raise ValueError(f"there is no contact {contact}")
    db.execute("UPDATE devices SET contact = ? WHERE id = ?", (contact, id))
    return get(db, id)
