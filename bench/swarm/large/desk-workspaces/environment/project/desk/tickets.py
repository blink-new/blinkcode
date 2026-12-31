"""The tickets of the help desk."""


FIELDS = ("contact", "team", "title", "state")
NEEDED = ("title",)


def create(db, **fields):
    """Saves a new ticket and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO tickets ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One ticket, or a `KeyError`."""
    row = db.execute("SELECT * FROM tickets WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no ticket {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by id."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM tickets WHERE 1 = 1{where} ORDER BY "id", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole ticket."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE tickets SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM tickets WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    contact = fields.get("contact")
    if contact is not None:
        if not db.execute("SELECT 1 FROM contacts WHERE id = ?", (contact,)).fetchone():
            raise ValueError(f"there is no contact {contact}")
    team = fields.get("team")
    if team is not None:
        if not db.execute("SELECT 1 FROM teams WHERE id = ?", (team,)).fetchone():
            raise ValueError(f"there is no team {team}")


STATES = {"new": ("open", "closed"), "open": ("waiting", "closed"), "waiting": ("open", "closed"), "closed": ("open",)}


def move(db, id, state):
    """Gives a ticket its next state. Not every state can follow every other one."""
    now = get(db, id)["state"] or "new"
    if state not in STATES[now]:
        raise ValueError(f"a ticket that is {now} can't become {state}")
    db.execute("UPDATE tickets SET state = ? WHERE id = ?", (state, id))
    return get(db, id)


def counts(db):
    """How many tickets are in each state that has any."""
    rows = db.execute(
        "SELECT coalesce(state, 'new') AS state, count(*) AS count FROM tickets WHERE 1 = 1 GROUP BY 1"
    )
    return {row["state"]: row["count"] for row in rows}
