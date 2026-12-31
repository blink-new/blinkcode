"""The holidays of the help desk."""


FIELDS = ("team", "day", "name")
NEEDED = ("day", "name")


def create(db, **fields):
    """Saves a new holiday and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO holidays ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One holiday, or a `KeyError`."""
    row = db.execute("SELECT * FROM holidays WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no holiday {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by day."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM holidays WHERE 1 = 1{where} ORDER BY "day", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole holiday."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE holidays SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM holidays WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    team = fields.get("team")
    if team is not None:
        if not db.execute("SELECT 1 FROM teams WHERE id = ?", (team,)).fetchone():
            raise ValueError(f"there is no team {team}")


def is_free(db, day, team):
    """Whether a day is a holiday for a team: one of its own, or one without any team."""
    row = db.execute("SELECT 1 FROM holidays WHERE day = ? AND (team IS NULL OR team = ?)", (day, team))
    return row.fetchone() is not None
