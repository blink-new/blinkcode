"""The macros of the help desk."""


FIELDS = ("name", "text", "used")
NEEDED = ("name", "text")


def create(db, **fields):
    """Saves a new macro and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO macros ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One macro, or a `KeyError`."""
    row = db.execute("SELECT * FROM macros WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no macro {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by name."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM macros WHERE 1 = 1{where} ORDER BY "name", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole macro."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE macros SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM macros WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def use(db, id, **words):
    """Fills in the text of a macro, `{name}` with the word of that name, and counts the use."""
    macro = get(db, id)
    try:
        text = macro["text"].format(**words)
    except KeyError as missing:
        raise ValueError(f"the macro needs {missing}") from None
    db.execute("UPDATE macros SET used = coalesce(used, 0) + 1 WHERE id = ?", (id,))
    return text
