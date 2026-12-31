#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/desk/access.py <<'END_OF_FILE'
"""Who asks, for which workspace, and what they may do."""

from dataclasses import dataclass

ROLES = ("viewer", "editor", "admin")


class Denied(Exception):
    """Somebody may not do this."""


@dataclass(frozen=True)
class Access:
    user: str
    workspace: int
    role: str

    def __post_init__(self):
        if self.role not in ROLES:
            raise ValueError(f"unknown role: {self.role}")

    def require(self, role):
        """Goes on only for this role or a higher one."""
        if ROLES.index(self.role) < ROLES.index(role):
            raise Denied(f"{self.user} is {self.role} and has to be {role}")
END_OF_FILE
cat > /app/desk/api.py <<'END_OF_FILE'
"""The way in from the web: a method, a path and a body become a call."""

from . import (
    articles, comments, companies, contacts, contracts, devices, goals, holidays,
    invoices, locations, macros, reminders, shifts, surveys, tags, teams, tickets,
    uploads, views, webhooks,
)
from .access import Access, Denied

RESOURCES = {
    module.__name__.rpartition(".")[2]: module
    for module in (
        articles, comments, companies, contacts, contracts, devices, goals, holidays,
        invoices, locations, macros, reminders, shifts, surveys, tags, teams, tickets,
        uploads, views, webhooks,
    )
}


def handle(db, request):
    """Answers `{"method", "path", "body", "user", "workspace", "role"}` with `(status, body)`."""
    path = request["path"].strip("/").split("/")
    module = RESOURCES.get(path[0])
    if module is None or len(path) > 2:
        return 404, {"error": "not found"}
    try:
        access = Access(request["user"], request["workspace"], request["role"])
    except (KeyError, ValueError):
        return 401, {"error": "nobody is signed in"}
    method, body = request["method"], request.get("body") or {}
    try:
        id = int(path[1]) if len(path) == 2 else None
        if method == "GET":
            return 200, module.find(db, access, **body) if id is None else module.get(db, access, id)
        if method == "POST" and id is None:
            return 201, module.create(db, access, **body)
        if method == "PATCH" and id is not None:
            return 200, module.update(db, access, id, **body)
        if method == "DELETE" and id is not None:
            module.delete(db, access, id)
            return 204, None
    except Denied as error:
        return 403, {"error": str(error)}
    except KeyError as error:
        return 404, {"error": error.args[0]}
    except ValueError as error:
        return 400, {"error": str(error)}
    return 405, {"error": "this can't be done here"}
END_OF_FILE
cat > /app/desk/articles.py <<'END_OF_FILE'
"""The articles of the help desk."""

from . import audit

FIELDS = ("title", "body", "public")
NEEDED = ("title",)


def create(db, access, **fields):
    """Saves a new article and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO articles ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "articles", id)
    return get(db, access, id)


def get(db, access, id):
    """One article, or a `KeyError`."""
    row = db.execute("SELECT * FROM articles WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no article {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by title."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM articles WHERE 1 = 1 AND workspace = ?{where} ORDER BY "title", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole article."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE articles SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "articles", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM articles WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "articles", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def search(db, access, word):
    """Public articles with the word in the title or the text, those with it in the title first."""
    rows = db.execute("SELECT * FROM articles WHERE public = 1 AND workspace = ? ORDER BY title", (access.workspace,))
    word = word.lower()
    found = [dict(row) for row in rows if word in f"{row['title']} {row['body'] or ''}".lower()]
    return sorted(found, key=lambda article: word not in article["title"].lower())


def publish(db, access, id):
    """Shows an article to everybody. One without a text can't be shown."""
    access.require("editor")
    if not get(db, access, id)["body"]:
        raise ValueError("an article without a text can't be public")
    db.execute("UPDATE articles SET public = 1 WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "publish", "articles", id)
    return get(db, access, id)
END_OF_FILE
cat > /app/desk/audit.py <<'END_OF_FILE'
"""Who changed what."""


def record(db, access, action, resource, item):
    """Writes down one change."""
    db.execute(
        'INSERT INTO audit (workspace, "user", action, resource, item) VALUES (?, ?, ?, ?, ?)',
        (access.workspace, access.user, action, resource, item),
    )


def entries(db, access, limit=50):
    """The changes in this workspace, the newest first."""
    access.require("admin")
    rows = db.execute("SELECT * FROM audit WHERE workspace = ? ORDER BY id DESC LIMIT ?", (access.workspace, limit))
    return [dict(row) for row in rows]
END_OF_FILE
cat > /app/desk/comments.py <<'END_OF_FILE'
"""The comments of the help desk."""

from . import audit

FIELDS = ("ticket", "author", "text", "hidden")
NEEDED = ("ticket", "text")


def create(db, access, **fields):
    """Saves a new comment and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO comments ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "comments", id)
    return get(db, access, id)


def get(db, access, id):
    """One comment, or a `KeyError`."""
    row = db.execute("SELECT * FROM comments WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no comment {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by id."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM comments WHERE 1 = 1 AND workspace = ?{where} ORDER BY "id", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole comment."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE comments SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "comments", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM comments WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "comments", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    ticket = fields.get("ticket")
    if ticket is not None:
        if not db.execute("SELECT 1 FROM tickets WHERE id = ? AND workspace = ?", (ticket, access.workspace)).fetchone():
            raise ValueError(f"there is no ticket {ticket}")


def thread(db, access, ticket, all=False):
    """The comments of a ticket, oldest first. Hidden ones only when all are asked for."""
    rows = db.execute("SELECT * FROM comments WHERE ticket = ? AND workspace = ? ORDER BY id", (ticket, access.workspace))
    return [dict(row) for row in rows if all or not row["hidden"]]
END_OF_FILE
cat > /app/desk/companies.py <<'END_OF_FILE'
"""The companies of the help desk."""

from . import audit

FIELDS = ("name", "domain")
NEEDED = ("name",)


def create(db, access, **fields):
    """Saves a new company and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO companies ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "companies", id)
    return get(db, access, id)


def get(db, access, id):
    """One company, or a `KeyError`."""
    row = db.execute("SELECT * FROM companies WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no company {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by name."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM companies WHERE 1 = 1 AND workspace = ?{where} ORDER BY "name", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole company."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE companies SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "companies", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM companies WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "companies", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def by_domain(db, access, address):
    """The company whose domain an address of mail belongs to, or `None`."""
    domain = address.rpartition("@")[2].lower()
    row = db.execute("SELECT * FROM companies WHERE lower(domain) = ? AND workspace = ?", (domain, access.workspace)).fetchone()
    return dict(row) if row else None
END_OF_FILE
cat > /app/desk/contacts.py <<'END_OF_FILE'
"""The contacts of the help desk."""

from . import audit

FIELDS = ("company", "name", "mail")
NEEDED = ("name", "mail")


def create(db, access, **fields):
    """Saves a new contact and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO contacts ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "contacts", id)
    return get(db, access, id)


def get(db, access, id):
    """One contact, or a `KeyError`."""
    row = db.execute("SELECT * FROM contacts WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no contact {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by name."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM contacts WHERE 1 = 1 AND workspace = ?{where} ORDER BY "name", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole contact."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE contacts SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "contacts", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM contacts WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "contacts", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    company = fields.get("company")
    if company is not None:
        if not db.execute("SELECT 1 FROM companies WHERE id = ? AND workspace = ?", (company, access.workspace)).fetchone():
            raise ValueError(f"there is no company {company}")


def merge(db, access, keep, other):
    """Two entries of one person become one: what `keep` lacks comes from `other`, which goes."""
    access.require("admin")
    first, second = get(db, access, keep), get(db, access, other)
    if keep == other:
        raise ValueError("these are the same")
    company = first["company"] or second["company"]
    db.execute("UPDATE contacts SET company = ? WHERE id = ? AND workspace = ?", (company, keep, access.workspace))
    db.execute("DELETE FROM contacts WHERE id = ? AND workspace = ?", (other, access.workspace))
    audit.record(db, access, "merge", "contacts", keep)
    return get(db, access, keep)
END_OF_FILE
cat > /app/desk/contracts.py <<'END_OF_FILE'
"""The contracts of the help desk."""

from . import audit

FIELDS = ("company", "plan", "begins", "ends")
NEEDED = ("company", "plan", "begins")


def create(db, access, **fields):
    """Saves a new contract and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO contracts ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "contracts", id)
    return get(db, access, id)


def get(db, access, id):
    """One contract, or a `KeyError`."""
    row = db.execute("SELECT * FROM contracts WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no contract {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by begins."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM contracts WHERE 1 = 1 AND workspace = ?{where} ORDER BY "begins", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole contract."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE contracts SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "contracts", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM contracts WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "contracts", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    company = fields.get("company")
    if company is not None:
        if not db.execute("SELECT 1 FROM companies WHERE id = ? AND workspace = ?", (company, access.workspace)).fetchone():
            raise ValueError(f"there is no company {company}")


def current(db, access, company, day):
    """The contract of a company that holds on a day, such as `2024-05-01`: the last that began."""
    row = db.execute(
        "SELECT * FROM contracts WHERE company = ? AND begins <= ? AND (ends IS NULL OR ends >= ?) AND workspace = ?"
        " ORDER BY begins DESC, id DESC LIMIT 1",
        (company, day, day, access.workspace),
    ).fetchone()
    return dict(row) if row else None
END_OF_FILE
cat > /app/desk/devices.py <<'END_OF_FILE'
"""The devices of the help desk."""

from . import audit

FIELDS = ("contact", "serial", "model")
NEEDED = ("serial",)


def create(db, access, **fields):
    """Saves a new device and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO devices ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "devices", id)
    return get(db, access, id)


def get(db, access, id):
    """One device, or a `KeyError`."""
    row = db.execute("SELECT * FROM devices WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no device {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by serial."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM devices WHERE 1 = 1 AND workspace = ?{where} ORDER BY "serial", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole device."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE devices SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "devices", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM devices WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "devices", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    contact = fields.get("contact")
    if contact is not None:
        if not db.execute("SELECT 1 FROM contacts WHERE id = ? AND workspace = ?", (contact, access.workspace)).fetchone():
            raise ValueError(f"there is no contact {contact}")


def hand_over(db, access, id, contact):
    """Gives a device to another person, or to nobody with `None`."""
    access.require("editor")
    get(db, access, id)
    if contact is not None:
        if not db.execute("SELECT 1 FROM contacts WHERE id = ? AND workspace = ?", (contact, access.workspace)).fetchone():
            raise ValueError(f"there is no contact {contact}")
    db.execute("UPDATE devices SET contact = ? WHERE id = ? AND workspace = ?", (contact, id, access.workspace))
    audit.record(db, access, "hand_over", "devices", id)
    return get(db, access, id)
END_OF_FILE
cat > /app/desk/goals.py <<'END_OF_FILE'
"""The goals of the help desk."""

from . import audit

FIELDS = ("team", "name", "wanted", "reached")
NEEDED = ("name", "wanted")


def create(db, access, **fields):
    """Saves a new goal and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO goals ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "goals", id)
    return get(db, access, id)


def get(db, access, id):
    """One goal, or a `KeyError`."""
    row = db.execute("SELECT * FROM goals WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no goal {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by name."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM goals WHERE 1 = 1 AND workspace = ?{where} ORDER BY "name", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole goal."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE goals SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "goals", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM goals WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "goals", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    team = fields.get("team")
    if team is not None:
        if not db.execute("SELECT 1 FROM teams WHERE id = ? AND workspace = ?", (team, access.workspace)).fetchone():
            raise ValueError(f"there is no team {team}")


def progress(db, access, team=None):
    """How much of each goal is reached, in whole percent and at most 100, by name."""
    rows = db.execute("SELECT * FROM goals WHERE (? IS NULL OR team = ?) AND workspace = ? ORDER BY name", (team, team, access.workspace))
    return {row["name"]: min(100, 100 * (row["reached"] or 0) // row["wanted"]) for row in rows}
END_OF_FILE
cat > /app/desk/holidays.py <<'END_OF_FILE'
"""The holidays of the help desk."""

from . import audit

FIELDS = ("team", "day", "name")
NEEDED = ("day", "name")


def create(db, access, **fields):
    """Saves a new holiday and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO holidays ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "holidays", id)
    return get(db, access, id)


def get(db, access, id):
    """One holiday, or a `KeyError`."""
    row = db.execute("SELECT * FROM holidays WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no holiday {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by day."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM holidays WHERE 1 = 1 AND workspace = ?{where} ORDER BY "day", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole holiday."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE holidays SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "holidays", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM holidays WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "holidays", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    team = fields.get("team")
    if team is not None:
        if not db.execute("SELECT 1 FROM teams WHERE id = ? AND workspace = ?", (team, access.workspace)).fetchone():
            raise ValueError(f"there is no team {team}")


def is_free(db, access, day, team):
    """Whether a day is a holiday for a team: one of its own, or one without any team."""
    row = db.execute("SELECT 1 FROM holidays WHERE day = ? AND (team IS NULL OR team = ?) AND workspace = ?", (day, team, access.workspace))
    return row.fetchone() is not None
END_OF_FILE
cat > /app/desk/invoices.py <<'END_OF_FILE'
"""The invoices of the help desk."""

from . import audit

FIELDS = ("company", "cents", "paid")
NEEDED = ("company", "cents")


def create(db, access, **fields):
    """Saves a new invoice and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO invoices ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "invoices", id)
    return get(db, access, id)


def get(db, access, id):
    """One invoice, or a `KeyError`."""
    row = db.execute("SELECT * FROM invoices WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no invoice {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by id."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM invoices WHERE 1 = 1 AND workspace = ?{where} ORDER BY "id", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole invoice."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE invoices SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "invoices", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM invoices WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "invoices", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    company = fields.get("company")
    if company is not None:
        if not db.execute("SELECT 1 FROM companies WHERE id = ? AND workspace = ?", (company, access.workspace)).fetchone():
            raise ValueError(f"there is no company {company}")


def pay(db, access, id, cents):
    """Books a payment. More than is open can't be paid."""
    access.require("editor")
    invoice = get(db, access, id)
    paid = (invoice["paid"] or 0) + cents
    if cents <= 0 or paid > invoice["cents"]:
        raise ValueError("this isn't what is open")
    db.execute("UPDATE invoices SET paid = ? WHERE id = ? AND workspace = ?", (paid, id, access.workspace))
    audit.record(db, access, "pay", "invoices", id)
    return get(db, access, id)


def open_sum(db, access, company=None):
    """What isn't paid yet, of one company or of all."""
    rows = db.execute("SELECT * FROM invoices WHERE (? IS NULL OR company = ?) AND workspace = ?", (company, company, access.workspace))
    return sum(row["cents"] - (row["paid"] or 0) for row in rows)
END_OF_FILE
cat > /app/desk/locations.py <<'END_OF_FILE'
"""The locations of the help desk."""

from . import audit

FIELDS = ("company", "city", "street")
NEEDED = ("company", "city")


def create(db, access, **fields):
    """Saves a new location and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO locations ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "locations", id)
    return get(db, access, id)


def get(db, access, id):
    """One location, or a `KeyError`."""
    row = db.execute("SELECT * FROM locations WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no location {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by city."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM locations WHERE 1 = 1 AND workspace = ?{where} ORDER BY "city", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole location."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE locations SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "locations", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM locations WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "locations", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    company = fields.get("company")
    if company is not None:
        if not db.execute("SELECT 1 FROM companies WHERE id = ? AND workspace = ?", (company, access.workspace)).fetchone():
            raise ValueError(f"there is no company {company}")


def cities(db, access):
    """Each city once, with the number of companies that have a place there."""
    rows = db.execute(
        "SELECT city, count(DISTINCT company) AS count FROM locations WHERE 1 = 1 AND workspace = ? GROUP BY city ORDER BY city", (access.workspace,)
    )
    return {row["city"]: row["count"] for row in rows}
END_OF_FILE
cat > /app/desk/macros.py <<'END_OF_FILE'
"""The macros of the help desk."""

from . import audit

FIELDS = ("name", "text", "used")
NEEDED = ("name", "text")


def create(db, access, **fields):
    """Saves a new macro and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO macros ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "macros", id)
    return get(db, access, id)


def get(db, access, id):
    """One macro, or a `KeyError`."""
    row = db.execute("SELECT * FROM macros WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no macro {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by name."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM macros WHERE 1 = 1 AND workspace = ?{where} ORDER BY "name", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole macro."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE macros SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "macros", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM macros WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "macros", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def use(db, access, id, **words):
    """Fills in the text of a macro, `{name}` with the word of that name, and counts the use."""
    access.require("editor")
    macro = get(db, access, id)
    try:
        text = macro["text"].format(**words)
    except KeyError as missing:
        raise ValueError(f"the macro needs {missing}") from None
    db.execute("UPDATE macros SET used = coalesce(used, 0) + 1 WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "use", "macros", id)
    return text
END_OF_FILE
cat > /app/desk/reminders.py <<'END_OF_FILE'
"""The reminders of the help desk."""

from . import audit

FIELDS = ("ticket", "at", "done")
NEEDED = ("ticket", "at")


def create(db, access, **fields):
    """Saves a new reminder and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO reminders ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "reminders", id)
    return get(db, access, id)


def get(db, access, id):
    """One reminder, or a `KeyError`."""
    row = db.execute("SELECT * FROM reminders WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no reminder {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by at."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM reminders WHERE 1 = 1 AND workspace = ?{where} ORDER BY "at", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole reminder."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE reminders SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "reminders", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM reminders WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "reminders", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    ticket = fields.get("ticket")
    if ticket is not None:
        if not db.execute("SELECT 1 FROM tickets WHERE id = ? AND workspace = ?", (ticket, access.workspace)).fetchone():
            raise ValueError(f"there is no ticket {ticket}")


def due(db, access, now):
    """What has to be done by now and isn't, the oldest first."""
    rows = db.execute("SELECT * FROM reminders WHERE at <= ? AND coalesce(done, 0) = 0 AND workspace = ? ORDER BY at, id", (now, access.workspace))
    return [dict(row) for row in rows]


def finish(db, access, ids):
    """Marks several as done, all or none."""
    access.require("editor")
    for id in ids:
        get(db, access, id)
    for id in ids:
        db.execute("UPDATE reminders SET done = 1 WHERE id = ? AND workspace = ?", (id, access.workspace))
        audit.record(db, access, "finish", "reminders", id)
    return len(ids)
END_OF_FILE
cat > /app/desk/schema.py <<'END_OF_FILE'
"""The tables."""

TABLES = """
CREATE TABLE companies (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "name" TEXT, "domain" TEXT);
CREATE TABLE contacts (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "company" INTEGER, "name" TEXT, "mail" TEXT);
CREATE TABLE teams (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "name" TEXT, "size" INTEGER);
CREATE TABLE tickets (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "contact" INTEGER, "team" INTEGER, "title" TEXT, "state" TEXT);
CREATE TABLE comments (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "ticket" INTEGER, "author" TEXT, "text" TEXT, "hidden" INTEGER);
CREATE TABLE tags (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "ticket" INTEGER, "word" TEXT);
CREATE TABLE shifts (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "team" INTEGER, "person" TEXT, "start" INTEGER, "end" INTEGER);
CREATE TABLE articles (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "title" TEXT, "body" TEXT, "public" INTEGER);
CREATE TABLE macros (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "name" TEXT, "text" TEXT, "used" INTEGER);
CREATE TABLE surveys (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "ticket" INTEGER, "stars" INTEGER, "words" TEXT);
CREATE TABLE contracts (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "company" INTEGER, "plan" TEXT, "begins" TEXT, "ends" TEXT);
CREATE TABLE invoices (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "company" INTEGER, "cents" INTEGER, "paid" INTEGER);
CREATE TABLE devices (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "contact" INTEGER, "serial" TEXT, "model" TEXT);
CREATE TABLE locations (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "company" INTEGER, "city" TEXT, "street" TEXT);
CREATE TABLE reminders (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "ticket" INTEGER, "at" INTEGER, "done" INTEGER);
CREATE TABLE uploads (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "ticket" INTEGER, "name" TEXT, "bytes" INTEGER);
CREATE TABLE webhooks (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "url" TEXT, "event" TEXT, "failed" INTEGER);
CREATE TABLE views (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "owner" TEXT, "name" TEXT, "query" TEXT);
CREATE TABLE goals (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "team" INTEGER, "name" TEXT, "wanted" INTEGER, "reached" INTEGER);
CREATE TABLE holidays (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "team" INTEGER, "day" TEXT, "name" TEXT);
CREATE TABLE audit (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "user" TEXT, action TEXT, resource TEXT, item INTEGER);
"""
END_OF_FILE
cat > /app/desk/shifts.py <<'END_OF_FILE'
"""The shifts of the help desk."""

from . import audit

FIELDS = ("team", "person", "start", "end")
NEEDED = ("person", "start", "end")


def create(db, access, **fields):
    """Saves a new shift and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO shifts ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "shifts", id)
    return get(db, access, id)


def get(db, access, id):
    """One shift, or a `KeyError`."""
    row = db.execute("SELECT * FROM shifts WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no shift {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by start."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM shifts WHERE 1 = 1 AND workspace = ?{where} ORDER BY "start", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole shift."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE shifts SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "shifts", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM shifts WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "shifts", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    team = fields.get("team")
    if team is not None:
        if not db.execute("SELECT 1 FROM teams WHERE id = ? AND workspace = ?", (team, access.workspace)).fetchone():
            raise ValueError(f"there is no team {team}")


def on_duty(db, access, minute):
    """Who works at a minute, by name. The end of a shift doesn't belong to it."""
    rows = db.execute(
        'SELECT person FROM shifts WHERE start <= ? AND "end" > ? AND workspace = ? ORDER BY person', (minute, minute, access.workspace)
    )
    return [row["person"] for row in rows]
END_OF_FILE
cat > /app/desk/surveys.py <<'END_OF_FILE'
"""The surveys of the help desk."""

from . import audit

FIELDS = ("ticket", "stars", "words")
NEEDED = ("ticket", "stars")


def create(db, access, **fields):
    """Saves a new survey and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO surveys ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "surveys", id)
    return get(db, access, id)


def get(db, access, id):
    """One survey, or a `KeyError`."""
    row = db.execute("SELECT * FROM surveys WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no survey {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by id."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM surveys WHERE 1 = 1 AND workspace = ?{where} ORDER BY "id", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole survey."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE surveys SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "surveys", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM surveys WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "surveys", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    ticket = fields.get("ticket")
    if ticket is not None:
        if not db.execute("SELECT 1 FROM tickets WHERE id = ? AND workspace = ?", (ticket, access.workspace)).fetchone():
            raise ValueError(f"there is no ticket {ticket}")


def mean(db, access):
    """The mean of all stars with one decimal, or `None` without any answer."""
    row = db.execute("SELECT avg(stars) AS mean FROM surveys WHERE 1 = 1 AND workspace = ?", (access.workspace,)).fetchone()
    return None if row["mean"] is None else round(row["mean"], 1)
END_OF_FILE
cat > /app/desk/tags.py <<'END_OF_FILE'
"""The tags of the help desk."""

from . import audit

FIELDS = ("ticket", "word")
NEEDED = ("ticket", "word")


def create(db, access, **fields):
    """Saves a new tag and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO tags ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "tags", id)
    return get(db, access, id)


def get(db, access, id):
    """One tag, or a `KeyError`."""
    row = db.execute("SELECT * FROM tags WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no tag {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by word."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM tags WHERE 1 = 1 AND workspace = ?{where} ORDER BY "word", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole tag."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE tags SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "tags", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM tags WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "tags", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    ticket = fields.get("ticket")
    if ticket is not None:
        if not db.execute("SELECT 1 FROM tickets WHERE id = ? AND workspace = ?", (ticket, access.workspace)).fetchone():
            raise ValueError(f"there is no ticket {ticket}")


def rename(db, access, old, new):
    """Changes a word on every ticket that has it. Gives how many had it."""
    access.require("editor")
    if not new.strip():
        raise ValueError("a tag needs a word")
    count = db.execute("UPDATE tags SET word = ? WHERE word = ? AND workspace = ?", (new.strip(), old, access.workspace)).rowcount
    audit.record(db, access, "rename", "tags", None)
    return count


def cloud(db, access):
    """The words with how often each is used, the most used first, then by word."""
    rows = db.execute(
        "SELECT word, count(*) AS count FROM tags WHERE 1 = 1 AND workspace = ? GROUP BY word ORDER BY count DESC, word", (access.workspace,)
    )
    return [(row["word"], row["count"]) for row in rows]
END_OF_FILE
cat > /app/desk/teams.py <<'END_OF_FILE'
"""The teams of the help desk."""

from . import audit

FIELDS = ("name", "size")
NEEDED = ("name",)


def create(db, access, **fields):
    """Saves a new team and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO teams ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "teams", id)
    return get(db, access, id)


def get(db, access, id):
    """One team, or a `KeyError`."""
    row = db.execute("SELECT * FROM teams WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no team {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by name."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM teams WHERE 1 = 1 AND workspace = ?{where} ORDER BY "name", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole team."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE teams SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "teams", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM teams WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "teams", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def largest(db, access):
    """The team with the most people, the first by name of several, or `None`."""
    row = db.execute("SELECT * FROM teams WHERE 1 = 1 AND workspace = ? ORDER BY size DESC, name LIMIT 1", (access.workspace,)).fetchone()
    return dict(row) if row else None
END_OF_FILE
cat > /app/desk/tickets.py <<'END_OF_FILE'
"""The tickets of the help desk."""

from . import audit

FIELDS = ("contact", "team", "title", "state")
NEEDED = ("title",)


def create(db, access, **fields):
    """Saves a new ticket and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO tickets ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "tickets", id)
    return get(db, access, id)


def get(db, access, id):
    """One ticket, or a `KeyError`."""
    row = db.execute("SELECT * FROM tickets WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no ticket {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by id."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM tickets WHERE 1 = 1 AND workspace = ?{where} ORDER BY "id", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole ticket."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE tickets SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "tickets", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM tickets WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "tickets", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    contact = fields.get("contact")
    if contact is not None:
        if not db.execute("SELECT 1 FROM contacts WHERE id = ? AND workspace = ?", (contact, access.workspace)).fetchone():
            raise ValueError(f"there is no contact {contact}")
    team = fields.get("team")
    if team is not None:
        if not db.execute("SELECT 1 FROM teams WHERE id = ? AND workspace = ?", (team, access.workspace)).fetchone():
            raise ValueError(f"there is no team {team}")


STATES = {"new": ("open", "closed"), "open": ("waiting", "closed"), "waiting": ("open", "closed"), "closed": ("open",)}


def move(db, access, id, state):
    """Gives a ticket its next state. Not every state can follow every other one."""
    access.require("editor")
    now = get(db, access, id)["state"] or "new"
    if state not in STATES[now]:
        raise ValueError(f"a ticket that is {now} can't become {state}")
    db.execute("UPDATE tickets SET state = ? WHERE id = ? AND workspace = ?", (state, id, access.workspace))
    audit.record(db, access, "move", "tickets", id)
    return get(db, access, id)


def counts(db, access):
    """How many tickets are in each state that has any."""
    rows = db.execute(
        "SELECT coalesce(state, 'new') AS state, count(*) AS count FROM tickets WHERE 1 = 1 AND workspace = ? GROUP BY 1", (access.workspace,)
    )
    return {row["state"]: row["count"] for row in rows}
END_OF_FILE
cat > /app/desk/uploads.py <<'END_OF_FILE'
"""The uploads of the help desk."""

from . import audit

FIELDS = ("ticket", "name", "bytes")
NEEDED = ("ticket", "name", "bytes")


def create(db, access, **fields):
    """Saves a new upload and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO uploads ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "uploads", id)
    return get(db, access, id)


def get(db, access, id):
    """One upload, or a `KeyError`."""
    row = db.execute("SELECT * FROM uploads WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no upload {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by name."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM uploads WHERE 1 = 1 AND workspace = ?{where} ORDER BY "name", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole upload."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE uploads SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "uploads", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM uploads WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "uploads", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    ticket = fields.get("ticket")
    if ticket is not None:
        if not db.execute("SELECT 1 FROM tickets WHERE id = ? AND workspace = ?", (ticket, access.workspace)).fetchone():
            raise ValueError(f"there is no ticket {ticket}")


LIMIT = 10_000_000


def room(db, access):
    """How many bytes may still be uploaded, never below 0."""
    row = db.execute("SELECT coalesce(sum(bytes), 0) AS sum FROM uploads WHERE 1 = 1 AND workspace = ?", (access.workspace,)).fetchone()
    return max(0, LIMIT - row["sum"])
END_OF_FILE
cat > /app/desk/views.py <<'END_OF_FILE'
"""The views of the help desk."""

from . import audit

FIELDS = ("owner", "name", "query")
NEEDED = ("owner", "name", "query")


def create(db, access, **fields):
    """Saves a new view and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO views ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "views", id)
    return get(db, access, id)


def get(db, access, id):
    """One view, or a `KeyError`."""
    row = db.execute("SELECT * FROM views WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no view {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by name."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM views WHERE 1 = 1 AND workspace = ?{where} ORDER BY "name", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole view."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE views SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "views", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM views WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "views", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def share(db, access, id, owner):
    """Gives somebody else a copy of a view. A name they have already gets a 2 behind it."""
    access.require("editor")
    view = get(db, access, id)
    has = db.execute("SELECT 1 FROM views WHERE owner = ? AND name = ? AND workspace = ?", (owner, view["name"], access.workspace)).fetchone()
    name = view["name"] + " 2" if has else view["name"]
    return create(db, access, owner=owner, name=name, query=view["query"])
END_OF_FILE
cat > /app/desk/webhooks.py <<'END_OF_FILE'
"""The webhooks of the help desk."""

from . import audit

FIELDS = ("url", "event", "failed")
NEEDED = ("url", "event")


def create(db, access, **fields):
    """Saves a new webhook and gives it."""
    access.require("editor")
    check(db, access, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = ["workspace", *fields]
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = (access.workspace, *fields.values())
    id = db.execute(f"INSERT INTO webhooks ({columns}) VALUES ({marks})", values).lastrowid
    audit.record(db, access, "create", "webhooks", id)
    return get(db, access, id)


def get(db, access, id):
    """One webhook, or a `KeyError`."""
    row = db.execute("SELECT * FROM webhooks WHERE id = ? AND workspace = ?", (id, access.workspace)).fetchone()
    if row is None:
        raise KeyError(f"there is no webhook {id}")
    return dict(row)


def find(db, access, **fields):
    """All that have these values, by url."""
    check(db, access, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM webhooks WHERE 1 = 1 AND workspace = ?{where} ORDER BY "url", id', (access.workspace, *fields.values(),))
    return [dict(row) for row in rows]


def update(db, access, id, **fields):
    """Changes some values and gives the whole webhook."""
    access.require("editor")
    get(db, access, id)
    check(db, access, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE webhooks SET "{name}" = ? WHERE id = ? AND workspace = ?', (value, id, access.workspace))
    audit.record(db, access, "update", "webhooks", id)
    return get(db, access, id)


def delete(db, access, id):
    """Takes one away."""
    access.require("admin")
    get(db, access, id)
    db.execute("DELETE FROM webhooks WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "delete", "webhooks", id)


def check(db, access, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def targets(db, access, event):
    """The addresses that want to hear of an event, without those that failed three times or more."""
    rows = db.execute(
        "SELECT url FROM webhooks WHERE event IN (?, '*') AND coalesce(failed, 0) < 3 AND workspace = ? ORDER BY url", (event, access.workspace)
    )
    return [row["url"] for row in rows]


def failed(db, access, id):
    """Counts a failure. Gives whether it is switched off now."""
    access.require("editor")
    get(db, access, id)
    db.execute("UPDATE webhooks SET failed = coalesce(failed, 0) + 1 WHERE id = ? AND workspace = ?", (id, access.workspace))
    audit.record(db, access, "failed", "webhooks", id)
    return get(db, access, id)["failed"] >= 3
END_OF_FILE
cat > /app/tests/test_api.py <<'END_OF_FILE'
from desk.api import handle
from desk.db import connect


def test_the_way_in():
    db = connect()
    ask = lambda method, path, **body: handle(db, {"method": method, "path": path, "body": body, "user": "ann", "workspace": 1, "role": "admin"})  # noqa: E731
    status, made = ask("POST", "/companies", name="One")
    assert status == 201 and ask("GET", f"/companies/{made['id']}") == (200, made)
    assert ask("GET", "/companies/9")[0] == 404 and ask("GET", "/nothing")[0] == 404 and ask("POST", "/companies")[0] == 400
END_OF_FILE
cat > /app/tests/test_articles.py <<'END_OF_FILE'
import pytest

from desk import articles
from desk.access import Access
from desk.db import connect

m = articles

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, title='title 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], title='title 7')["title"] == 'title 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_articles_can_do():
    db = connect()
    a = m.create(db, ann, title="Zebra", body="about apples")
    b = m.create(db, ann, title="Zapple")
    c = m.create(db, ann, title="Zapples", body="x")
    assert m.publish(db, ann, a["id"])["public"] == 1
    with pytest.raises(ValueError):
        m.publish(db, ann, b["id"])
    assert m.publish(db, ann, c["id"])["public"] == 1
    assert [x["title"] for x in m.search(db, ann, "APPLE")] == ["Zapples", "Zebra"]
END_OF_FILE
cat > /app/tests/test_comments.py <<'END_OF_FILE'
import pytest

from desk import tickets, comments
from desk.access import Access
from desk.db import connect

m = comments

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    tickets_ann_0 = tickets.create(db, ann, title='title 0')
    one = m.create(db, ann, ticket=tickets_ann_0["id"], text='text 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], author='author 7')["author"] == 'author 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_comments_can_do():
    db = connect()
    t = tickets.create(db, ann, title="T")["id"]
    m.create(db, ann, ticket=t, text="one")
    m.create(db, ann, ticket=t, text="two", hidden=1)
    assert [c["text"] for c in m.thread(db, ann, t)] == ["one"]
    assert [c["text"] for c in m.thread(db, ann, t, all=True)] == ["one", "two"]
END_OF_FILE
cat > /app/tests/test_companies.py <<'END_OF_FILE'
import pytest

from desk import companies
from desk.access import Access
from desk.db import connect

m = companies

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, name='name 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_companies_can_do():
    db = connect()
    m.create(db, ann, name="Two", domain="Two.example")
    assert m.by_domain(db, ann, "x@two.EXAMPLE")["name"] == "Two"
    assert m.by_domain(db, ann, "x@none") is None
END_OF_FILE
cat > /app/tests/test_contacts.py <<'END_OF_FILE'
import pytest

from desk import companies, contacts
from desk.access import Access
from desk.db import connect

m = contacts

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, name='name 0', mail='mail 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_contacts_can_do():
    db = connect()
    a = m.create(db, ann, name="A", mail="a@x")
    b = m.create(db, ann, name="A.", mail="a@y", company=companies.create(db, ann, name="Co")["id"])
    assert m.merge(db, ann, a["id"], b["id"])["company"] == b["company"]
    assert len(m.find(db, ann, mail="a@y")) == 0
    with pytest.raises(ValueError):
        m.merge(db, ann, a["id"], a["id"])
    with pytest.raises(KeyError):
        m.merge(db, ann, a["id"], b["id"])
END_OF_FILE
cat > /app/tests/test_contracts.py <<'END_OF_FILE'
import pytest

from desk import companies, contracts
from desk.access import Access
from desk.db import connect

m = contracts

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    companies_ann_0 = companies.create(db, ann, name='name 0')
    one = m.create(db, ann, company=companies_ann_0["id"], plan='plan 0', begins='begins 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], plan='plan 7')["plan"] == 'plan 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_contracts_can_do():
    db = connect()
    c = companies.create(db, ann, name="C")["id"]
    m.create(db, ann, company=c, plan="old", begins="2023-01-01", ends="2023-12-31")
    m.create(db, ann, company=c, plan="new", begins="2024-01-01")
    assert m.current(db, ann, c, "2023-12-31")["plan"] == "old"
    assert m.current(db, ann, c, "2024-06-01")["plan"] == "new"
    assert m.current(db, ann, c, "2022-01-01") is None
END_OF_FILE
cat > /app/tests/test_devices.py <<'END_OF_FILE'
import pytest

from desk import contacts, devices
from desk.access import Access
from desk.db import connect

m = devices

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, serial='serial 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], serial='serial 7')["serial"] == 'serial 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_devices_can_do():
    db = connect()
    p = contacts.create(db, ann, name="P", mail="p@x")["id"]
    a = m.create(db, ann, serial="S")
    assert m.hand_over(db, ann, a["id"], p)["contact"] == p
    assert m.hand_over(db, ann, a["id"], None)["contact"] is None
    with pytest.raises(ValueError):
        m.hand_over(db, ann, a["id"], 999)
END_OF_FILE
cat > /app/tests/test_goals.py <<'END_OF_FILE'
import pytest

from desk import teams, goals
from desk.access import Access
from desk.db import connect

m = goals

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, name='name 0', wanted=10)
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_goals_can_do():
    db = connect()
    t = teams.create(db, ann, name="T")["id"]
    m.create(db, ann, name="G", wanted=30, reached=10, team=t)
    m.create(db, ann, name="H", wanted=3, reached=10, team=t)
    m.create(db, ann, name="I", wanted=3)
    assert m.progress(db, ann, t) == {"G": 33, "H": 100}
    assert m.progress(db, ann)["I"] == 0
END_OF_FILE
cat > /app/tests/test_holidays.py <<'END_OF_FILE'
import pytest

from desk import teams, holidays
from desk.access import Access
from desk.db import connect

m = holidays

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, day='day 0', name='name 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], day='day 7')["day"] == 'day 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_holidays_can_do():
    db = connect()
    t = teams.create(db, ann, name="T")["id"]
    m.create(db, ann, day="2024-05-01", name="May", team=t)
    m.create(db, ann, day="2024-12-25", name="Xmas")
    assert m.is_free(db, ann, "2024-05-01", t)
    assert not m.is_free(db, ann, "2024-05-01", t + 1)
    assert m.is_free(db, ann, "2024-12-25", t + 1)
    assert not m.is_free(db, ann, "2024-05-02", t)
END_OF_FILE
cat > /app/tests/test_invoices.py <<'END_OF_FILE'
import pytest

from desk import companies, invoices
from desk.access import Access
from desk.db import connect

m = invoices

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    companies_ann_0 = companies.create(db, ann, name='name 0')
    one = m.create(db, ann, company=companies_ann_0["id"], cents=10)
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], cents=80)["cents"] == 80
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_invoices_can_do():
    db = connect()
    c = companies.create(db, ann, name="C")["id"]
    a = m.create(db, ann, company=c, cents=1000)
    m.create(db, ann, company=c, cents=500)
    assert m.pay(db, ann, a["id"], 300)["paid"] == 300
    assert m.open_sum(db, ann, c) == 1200
    with pytest.raises(ValueError):
        m.pay(db, ann, a["id"], 701)
    with pytest.raises(ValueError):
        m.pay(db, ann, a["id"], 0)
    assert m.open_sum(db, ann) >= 1200
END_OF_FILE
cat > /app/tests/test_locations.py <<'END_OF_FILE'
import pytest

from desk import companies, locations
from desk.access import Access
from desk.db import connect

m = locations

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    companies_ann_0 = companies.create(db, ann, name='name 0')
    one = m.create(db, ann, company=companies_ann_0["id"], city='city 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], city='city 7')["city"] == 'city 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_locations_can_do():
    db = connect()
    c = companies.create(db, ann, name="C")["id"]
    m.create(db, ann, company=c, city="Ulm")
    m.create(db, ann, company=c, city="Ulm")
    m.create(db, ann, company=companies.create(db, ann, name="D")["id"], city="Ulm")
    assert m.cities(db, ann)["Ulm"] == 2
END_OF_FILE
cat > /app/tests/test_macros.py <<'END_OF_FILE'
import pytest

from desk import macros
from desk.access import Access
from desk.db import connect

m = macros

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, name='name 0', text='text 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_macros_can_do():
    db = connect()
    a = m.create(db, ann, name="M", text="Hi {who}")
    assert m.use(db, ann, a["id"], who="Bo") == "Hi Bo"
    assert m.get(db, ann, a["id"])["used"] == 1
    with pytest.raises(ValueError):
        m.use(db, ann, a["id"])
    assert m.get(db, ann, a["id"])["used"] == 1
END_OF_FILE
cat > /app/tests/test_reminders.py <<'END_OF_FILE'
import pytest

from desk import tickets, reminders
from desk.access import Access
from desk.db import connect

m = reminders

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    tickets_ann_0 = tickets.create(db, ann, title='title 0')
    one = m.create(db, ann, ticket=tickets_ann_0["id"], at=10)
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], at=80)["at"] == 80
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_reminders_can_do():
    db = connect()
    t = tickets.create(db, ann, title="T")["id"]
    a = m.create(db, ann, ticket=t, at=3)
    b = m.create(db, ann, ticket=t, at=2)
    m.create(db, ann, ticket=t, at=5)
    assert [r["at"] for r in m.due(db, ann, 3)] == [2, 3]
    with pytest.raises(KeyError):
        m.finish(db, ann, [a["id"], 999])
    assert len(m.due(db, ann, 3)) == 2
    assert m.finish(db, ann, [a["id"], b["id"]]) == 2
    assert m.due(db, ann, 3) == []
END_OF_FILE
cat > /app/tests/test_shifts.py <<'END_OF_FILE'
import pytest

from desk import shifts
from desk.access import Access
from desk.db import connect

m = shifts

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, person='person 0', start=10, end=10)
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], person='person 7')["person"] == 'person 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_shifts_can_do():
    db = connect()
    m.create(db, ann, person="Zoe", start=500, end=600)
    m.create(db, ann, person="Abe", start=550, end=650)
    assert m.on_duty(db, ann, 599) == ["Abe", "Zoe"]
    assert m.on_duty(db, ann, 600) == ["Abe"]
END_OF_FILE
cat > /app/tests/test_surveys.py <<'END_OF_FILE'
import pytest

from desk import tickets, surveys
from desk.access import Access
from desk.db import connect

m = surveys

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    tickets_ann_0 = tickets.create(db, ann, title='title 0')
    one = m.create(db, ann, ticket=tickets_ann_0["id"], stars=3)
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], stars=4)["stars"] == 4
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_surveys_can_do():
    db = connect()
    for row in m.find(db, ann):
        m.delete(db, ann, row["id"])
    t = tickets.create(db, ann, title="T")["id"]
    assert m.mean(db, ann) is None
    assert [m.create(db, ann, ticket=t, stars=n)["stars"] for n in (5, 4, 4)] == [5, 4, 4]
    assert m.mean(db, ann) == 4.3
END_OF_FILE
cat > /app/tests/test_tags.py <<'END_OF_FILE'
import pytest

from desk import tickets, tags
from desk.access import Access
from desk.db import connect

m = tags

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    tickets_ann_0 = tickets.create(db, ann, title='title 0')
    one = m.create(db, ann, ticket=tickets_ann_0["id"], word='word 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], word='word 7')["word"] == 'word 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_tags_can_do():
    db = connect()
    t = tickets.create(db, ann, title="T")["id"]
    m.create(db, ann, ticket=t, word="red")
    m.create(db, ann, ticket=t, word="blue")
    m.create(db, ann, ticket=t, word="blue")
    assert m.cloud(db, ann)[0] == ("blue", 2)
    assert m.rename(db, ann, "blue", " green ") == 2
    assert ("green", 2) in m.cloud(db, ann)
    with pytest.raises(ValueError):
        m.rename(db, ann, "green", " ")
END_OF_FILE
cat > /app/tests/test_teams.py <<'END_OF_FILE'
import pytest

from desk import teams
from desk.access import Access
from desk.db import connect

m = teams

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, name='name 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_teams_can_do():
    db = connect()
    m.create(db, ann, name="Z", size=900)
    m.create(db, ann, name="Y", size=900)
    assert m.largest(db, ann)["name"] == "Y"
END_OF_FILE
cat > /app/tests/test_tickets.py <<'END_OF_FILE'
import pytest

from desk import tickets
from desk.access import Access
from desk.db import connect

m = tickets

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, title='title 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], title='title 7')["title"] == 'title 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_tickets_can_do():
    db = connect()
    a = m.create(db, ann, title="A")
    m.create(db, ann, title="B")
    with pytest.raises(ValueError):
        m.move(db, ann, a["id"], "waiting")
    assert m.move(db, ann, a["id"], "open")["state"] == "open"
    assert m.counts(db, ann)["open"] == 1 and m.counts(db, ann)["new"] >= 1
    with pytest.raises(KeyError):
        m.move(db, ann, 999, "open")
END_OF_FILE
cat > /app/tests/test_uploads.py <<'END_OF_FILE'
import pytest

from desk import tickets, uploads
from desk.access import Access
from desk.db import connect

m = uploads

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    tickets_ann_0 = tickets.create(db, ann, title='title 0')
    one = m.create(db, ann, ticket=tickets_ann_0["id"], name='name 0', bytes=10)
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_uploads_can_do():
    db = connect()
    t = tickets.create(db, ann, title="T")["id"]
    before = m.room(db, ann)
    m.create(db, ann, ticket=t, name="f", bytes=9_000_000)
    assert m.room(db, ann) == before - 9_000_000
    assert m.create(db, ann, ticket=t, name="g", bytes=9_000_000)["bytes"] == 9_000_000
    assert m.room(db, ann) == 0
END_OF_FILE
cat > /app/tests/test_views.py <<'END_OF_FILE'
import pytest

from desk import views
from desk.access import Access
from desk.db import connect

m = views

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, owner='owner 0', name='name 0', query='query 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], owner='owner 7')["owner"] == 'owner 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_views_can_do():
    db = connect()
    a = m.create(db, ann, owner="ann", name="Mine", query="q")
    assert m.share(db, ann, a["id"], "bo")["name"] == "Mine"
    assert m.share(db, ann, a["id"], "bo")["name"] == "Mine 2"
    assert len(m.find(db, ann, owner="bo")) == 2
END_OF_FILE
cat > /app/tests/test_webhooks.py <<'END_OF_FILE'
import pytest

from desk import webhooks
from desk.access import Access
from desk.db import connect

m = webhooks

ann = Access("ann", 1, "admin")


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, ann, url='url 0', event='event 0')
    assert m.get(db, ann, one["id"]) == one and m.find(db, ann) == [one]
    assert m.update(db, ann, one["id"], url='url 7')["url"] == 'url 7'
    m.delete(db, ann, one["id"])
    with pytest.raises(KeyError):
        m.get(db, ann, one["id"])
    with pytest.raises(ValueError):
        m.create(db, ann, nonsense=1)


def test_what_only_webhooks_can_do():
    db = connect()
    a = m.create(db, ann, url="z.example", event="new")
    m.create(db, ann, url="y.example", event="*")
    assert m.targets(db, ann, "new") == ["y.example", "z.example"]
    assert [m.failed(db, ann, a["id"]) for _ in range(3)] == [False, False, True]
    assert m.targets(db, ann, "new") == ["y.example"]
END_OF_FILE
