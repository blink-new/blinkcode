"""The goals of the help desk."""


FIELDS = ("team", "name", "wanted", "reached")
NEEDED = ("name", "wanted")


def create(db, **fields):
    """Saves a new goal and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO goals ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One goal, or a `KeyError`."""
    row = db.execute("SELECT * FROM goals WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no goal {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by name."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM goals WHERE 1 = 1{where} ORDER BY "name", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole goal."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE goals SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM goals WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    team = fields.get("team")
    if team is not None:
        if not db.execute("SELECT 1 FROM teams WHERE id = ?", (team,)).fetchone():
            raise ValueError(f"there is no team {team}")


def progress(db, team=None):
    """How much of each goal is reached, in whole percent and at most 100, by name."""
    rows = db.execute("SELECT * FROM goals WHERE (? IS NULL OR team = ?) ORDER BY name", (team, team))
    return {row["name"]: min(100, 100 * (row["reached"] or 0) // row["wanted"]) for row in rows}
