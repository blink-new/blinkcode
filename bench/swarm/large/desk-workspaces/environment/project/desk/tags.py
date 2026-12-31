"""The tags of the help desk."""


FIELDS = ("ticket", "word")
NEEDED = ("ticket", "word")


def create(db, **fields):
    """Saves a new tag and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO tags ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One tag, or a `KeyError`."""
    row = db.execute("SELECT * FROM tags WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no tag {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by word."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM tags WHERE 1 = 1{where} ORDER BY "word", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole tag."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE tags SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM tags WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    ticket = fields.get("ticket")
    if ticket is not None:
        if not db.execute("SELECT 1 FROM tickets WHERE id = ?", (ticket,)).fetchone():
            raise ValueError(f"there is no ticket {ticket}")


def rename(db, old, new):
    """Changes a word on every ticket that has it. Gives how many had it."""
    if not new.strip():
        raise ValueError("a tag needs a word")
    count = db.execute("UPDATE tags SET word = ? WHERE word = ?", (new.strip(), old,)).rowcount
    return count


def cloud(db):
    """The words with how often each is used, the most used first, then by word."""
    rows = db.execute(
        "SELECT word, count(*) AS count FROM tags WHERE 1 = 1 GROUP BY word ORDER BY count DESC, word"
    )
    return [(row["word"], row["count"]) for row in rows]
