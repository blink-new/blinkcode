"""Writes the job `desk-workspaces`: a help desk of twenty modules learns to serve several customers.

    python bench/swarm/make/desk.py

Each module is written once below, with marks for what the feature changes. So the project an agent
finds and the solution differ in the feature and in nothing else.
"""

from __future__ import annotations

import re
import textwrap

from around import LARGE, MARK, around, write

JOB = LARGE / "desk-workspaces"

# name: (one of them, columns, the column a list is sorted by, references {column: table}, needed columns, own functions)
# Marks: `@A` the argument, `@a` the same handed on, `@W` the condition, `@w` its value, `@E(role)` who may,
# `@L(action, item)` the line in the audit.
MODULES: dict[str, tuple[str, dict[str, str], str, dict[str, str], tuple[str, ...], str]] = {
    "companies": ("company", {"name": "TEXT", "domain": "TEXT"}, "name", {}, ("name",), '''
def by_domain(db@A, address):
    """The company whose domain an address of mail belongs to, or `None`."""
    domain = address.rpartition("@")[2].lower()
    row = db.execute("SELECT * FROM companies WHERE lower(domain) = ?@W", (domain,@w)).fetchone()
    return dict(row) if row else None
'''),
    "contacts": ("contact", {"company": "INTEGER", "name": "TEXT", "mail": "TEXT"}, "name", {"company": "companies"}, ("name", "mail"), '''
def merge(db@A, keep, other):
    """Two entries of one person become one: what `keep` lacks comes from `other`, which goes."""
    @E(admin)
    first, second = get(db@a, keep), get(db@a, other)
    if keep == other:
        raise ValueError("these are the same")
    company = first["company"] or second["company"]
    db.execute("UPDATE contacts SET company = ? WHERE id = ?@W", (company, keep,@w))
    db.execute("DELETE FROM contacts WHERE id = ?@W", (other,@w))
    @L(merge, keep)
    return get(db@a, keep)
'''),
    "teams": ("team", {"name": "TEXT", "size": "INTEGER"}, "name", {}, ("name",), '''
def largest(db@A):
    """The team with the most people, the first by name of several, or `None`."""
    row = db.execute("SELECT * FROM teams WHERE 1 = 1@W ORDER BY size DESC, name LIMIT 1", (@w)).fetchone()
    return dict(row) if row else None
'''),
    "tickets": ("ticket", {"contact": "INTEGER", "team": "INTEGER", "title": "TEXT", "state": "TEXT"}, "id", {"contact": "contacts", "team": "teams"}, ("title",), '''
STATES = {"new": ("open", "closed"), "open": ("waiting", "closed"), "waiting": ("open", "closed"), "closed": ("open",)}


def move(db@A, id, state):
    """Gives a ticket its next state. Not every state can follow every other one."""
    @E(editor)
    now = get(db@a, id)["state"] or "new"
    if state not in STATES[now]:
        raise ValueError(f"a ticket that is {now} can't become {state}")
    db.execute("UPDATE tickets SET state = ? WHERE id = ?@W", (state, id,@w))
    @L(move, id)
    return get(db@a, id)


def counts(db@A):
    """How many tickets are in each state that has any."""
    rows = db.execute(
        "SELECT coalesce(state, 'new') AS state, count(*) AS count FROM tickets WHERE 1 = 1@W GROUP BY 1", (@w)
    )
    return {row["state"]: row["count"] for row in rows}
'''),
    "comments": ("comment", {"ticket": "INTEGER", "author": "TEXT", "text": "TEXT", "hidden": "INTEGER"}, "id", {"ticket": "tickets"}, ("ticket", "text"), '''
def thread(db@A, ticket, all=False):
    """The comments of a ticket, oldest first. Hidden ones only when all are asked for."""
    rows = db.execute("SELECT * FROM comments WHERE ticket = ?@W ORDER BY id", (ticket,@w))
    return [dict(row) for row in rows if all or not row["hidden"]]
'''),
    "tags": ("tag", {"ticket": "INTEGER", "word": "TEXT"}, "word", {"ticket": "tickets"}, ("ticket", "word"), '''
def rename(db@A, old, new):
    """Changes a word on every ticket that has it. Gives how many had it."""
    @E(editor)
    if not new.strip():
        raise ValueError("a tag needs a word")
    count = db.execute("UPDATE tags SET word = ? WHERE word = ?@W", (new.strip(), old,@w)).rowcount
    @L(rename, None)
    return count


def cloud(db@A):
    """The words with how often each is used, the most used first, then by word."""
    rows = db.execute(
        "SELECT word, count(*) AS count FROM tags WHERE 1 = 1@W GROUP BY word ORDER BY count DESC, word", (@w)
    )
    return [(row["word"], row["count"]) for row in rows]
'''),
    "shifts": ("shift", {"team": "INTEGER", "person": "TEXT", "start": "INTEGER", "end": "INTEGER"}, "start", {"team": "teams"}, ("person", "start", "end"), '''
def on_duty(db@A, minute):
    """Who works at a minute, by name. The end of a shift doesn't belong to it."""
    rows = db.execute(
        'SELECT person FROM shifts WHERE start <= ? AND "end" > ?@W ORDER BY person', (minute, minute,@w)
    )
    return [row["person"] for row in rows]
'''),
    "articles": ("article", {"title": "TEXT", "body": "TEXT", "public": "INTEGER"}, "title", {}, ("title",), '''
def search(db@A, word):
    """Public articles with the word in the title or the text, those with it in the title first."""
    rows = db.execute("SELECT * FROM articles WHERE public = 1@W ORDER BY title", (@w))
    word = word.lower()
    found = [dict(row) for row in rows if word in f"{row['title']} {row['body'] or ''}".lower()]
    return sorted(found, key=lambda article: word not in article["title"].lower())


def publish(db@A, id):
    """Shows an article to everybody. One without a text can't be shown."""
    @E(editor)
    if not get(db@a, id)["body"]:
        raise ValueError("an article without a text can't be public")
    db.execute("UPDATE articles SET public = 1 WHERE id = ?@W", (id,@w))
    @L(publish, id)
    return get(db@a, id)
'''),
    "macros": ("macro", {"name": "TEXT", "text": "TEXT", "used": "INTEGER"}, "name", {}, ("name", "text"), '''
def use(db@A, id, **words):
    """Fills in the text of a macro, `{name}` with the word of that name, and counts the use."""
    @E(editor)
    macro = get(db@a, id)
    try:
        text = macro["text"].format(**words)
    except KeyError as missing:
        raise ValueError(f"the macro needs {missing}") from None
    db.execute("UPDATE macros SET used = coalesce(used, 0) + 1 WHERE id = ?@W", (id,@w))
    @L(use, id)
    return text
'''),
    "surveys": ("survey", {"ticket": "INTEGER", "stars": "INTEGER", "words": "TEXT"}, "id", {"ticket": "tickets"}, ("ticket", "stars"), '''
def mean(db@A):
    """The mean of all stars with one decimal, or `None` without any answer."""
    row = db.execute("SELECT avg(stars) AS mean FROM surveys WHERE 1 = 1@W", (@w)).fetchone()
    return None if row["mean"] is None else round(row["mean"], 1)
'''),
    "contracts": ("contract", {"company": "INTEGER", "plan": "TEXT", "begins": "TEXT", "ends": "TEXT"}, "begins", {"company": "companies"}, ("company", "plan", "begins"), '''
def current(db@A, company, day):
    """The contract of a company that holds on a day, such as `2024-05-01`: the last that began."""
    row = db.execute(
        "SELECT * FROM contracts WHERE company = ? AND begins <= ? AND (ends IS NULL OR ends >= ?)@W"
        " ORDER BY begins DESC, id DESC LIMIT 1",
        (company, day, day,@w),
    ).fetchone()
    return dict(row) if row else None
'''),
    "invoices": ("invoice", {"company": "INTEGER", "cents": "INTEGER", "paid": "INTEGER"}, "id", {"company": "companies"}, ("company", "cents"), '''
def pay(db@A, id, cents):
    """Books a payment. More than is open can't be paid."""
    @E(editor)
    invoice = get(db@a, id)
    paid = (invoice["paid"] or 0) + cents
    if cents <= 0 or paid > invoice["cents"]:
        raise ValueError("this isn't what is open")
    db.execute("UPDATE invoices SET paid = ? WHERE id = ?@W", (paid, id,@w))
    @L(pay, id)
    return get(db@a, id)


def open_sum(db@A, company=None):
    """What isn't paid yet, of one company or of all."""
    rows = db.execute("SELECT * FROM invoices WHERE (? IS NULL OR company = ?)@W", (company, company,@w))
    return sum(row["cents"] - (row["paid"] or 0) for row in rows)
'''),
    "devices": ("device", {"contact": "INTEGER", "serial": "TEXT", "model": "TEXT"}, "serial", {"contact": "contacts"}, ("serial",), '''
def hand_over(db@A, id, contact):
    """Gives a device to another person, or to nobody with `None`."""
    @E(editor)
    get(db@a, id)
    @REF(contacts, contact)
    db.execute("UPDATE devices SET contact = ? WHERE id = ?@W", (contact, id,@w))
    @L(hand_over, id)
    return get(db@a, id)
'''),
    "locations": ("location", {"company": "INTEGER", "city": "TEXT", "street": "TEXT"}, "city", {"company": "companies"}, ("company", "city"), '''
def cities(db@A):
    """Each city once, with the number of companies that have a place there."""
    rows = db.execute(
        "SELECT city, count(DISTINCT company) AS count FROM locations WHERE 1 = 1@W GROUP BY city ORDER BY city", (@w)
    )
    return {row["city"]: row["count"] for row in rows}
'''),
    "reminders": ("reminder", {"ticket": "INTEGER", "at": "INTEGER", "done": "INTEGER"}, "at", {"ticket": "tickets"}, ("ticket", "at"), '''
def due(db@A, now):
    """What has to be done by now and isn't, the oldest first."""
    rows = db.execute("SELECT * FROM reminders WHERE at <= ? AND coalesce(done, 0) = 0@W ORDER BY at, id", (now,@w))
    return [dict(row) for row in rows]


def finish(db@A, ids):
    """Marks several as done, all or none."""
    @E(editor)
    for id in ids:
        get(db@a, id)
    for id in ids:
        db.execute("UPDATE reminders SET done = 1 WHERE id = ?@W", (id,@w))
        @L(finish, id)
    return len(ids)
'''),
    "uploads": ("upload", {"ticket": "INTEGER", "name": "TEXT", "bytes": "INTEGER"}, "name", {"ticket": "tickets"}, ("ticket", "name", "bytes"), '''
LIMIT = 10_000_000


def room(db@A):
    """How many bytes may still be uploaded, never below 0."""
    row = db.execute("SELECT coalesce(sum(bytes), 0) AS sum FROM uploads WHERE 1 = 1@W", (@w)).fetchone()
    return max(0, LIMIT - row["sum"])
'''),
    "webhooks": ("webhook", {"url": "TEXT", "event": "TEXT", "failed": "INTEGER"}, "url", {}, ("url", "event"), '''
def targets(db@A, event):
    """The addresses that want to hear of an event, without those that failed three times or more."""
    rows = db.execute(
        "SELECT url FROM webhooks WHERE event IN (?, '*') AND coalesce(failed, 0) < 3@W ORDER BY url", (event,@w)
    )
    return [row["url"] for row in rows]


def failed(db@A, id):
    """Counts a failure. Gives whether it is switched off now."""
    @E(editor)
    get(db@a, id)
    db.execute("UPDATE webhooks SET failed = coalesce(failed, 0) + 1 WHERE id = ?@W", (id,@w))
    @L(failed, id)
    return get(db@a, id)["failed"] >= 3
'''),
    "views": ("view", {"owner": "TEXT", "name": "TEXT", "query": "TEXT"}, "name", {}, ("owner", "name", "query"), '''
def share(db@A, id, owner):
    """Gives somebody else a copy of a view. A name they have already gets a 2 behind it."""
    @E(editor)
    view = get(db@a, id)
    has = db.execute("SELECT 1 FROM views WHERE owner = ? AND name = ?@W", (owner, view["name"],@w)).fetchone()
    name = view["name"] + " 2" if has else view["name"]
    return create(db@a, owner=owner, name=name, query=view["query"])
'''),
    "goals": ("goal", {"team": "INTEGER", "name": "TEXT", "wanted": "INTEGER", "reached": "INTEGER"}, "name", {"team": "teams"}, ("name", "wanted"), '''
def progress(db@A, team=None):
    """How much of each goal is reached, in whole percent and at most 100, by name."""
    rows = db.execute("SELECT * FROM goals WHERE (? IS NULL OR team = ?)@W ORDER BY name", (team, team,@w))
    return {row["name"]: min(100, 100 * (row["reached"] or 0) // row["wanted"]) for row in rows}
'''),
    "holidays": ("holiday", {"team": "INTEGER", "day": "TEXT", "name": "TEXT"}, "day", {"team": "teams"}, ("day", "name"), '''
def is_free(db@A, day, team):
    """Whether a day is a holiday for a team: one of its own, or one without any team."""
    row = db.execute("SELECT 1 FROM holidays WHERE day = ? AND (team IS NULL OR team = ?)@W", (day, team,@w))
    return row.fetchone() is not None
'''),
}

COMMON = '''"""The @N of the help desk."""
@I

FIELDS = (@F,)
NEEDED = (@M,)


def create(db@A, **fields):
    """Saves a new @S and gives it."""
    @E(editor)
    check(db@a, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = @C
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = @V
    id = db.execute(f"INSERT INTO @N ({columns}) VALUES ({marks})", values).lastrowid
    @L(create, id)
    return get(db@a, id)


def get(db@A, id):
    """One @S, or a `KeyError`."""
    row = db.execute("SELECT * FROM @N WHERE id = ?@W", (id,@w)).fetchone()
    if row is None:
        raise KeyError(f"there is no @S {id}")
    return dict(row)


def find(db@A, **fields):
    """All that have these values, by @O."""
    check(db@a, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM @N WHERE 1 = 1@W{where} ORDER BY "@O", id', (@w*fields.values(),))
    return [dict(row) for row in rows]


def update(db@A, id, **fields):
    """Changes some values and gives the whole @S."""
    @E(editor)
    get(db@a, id)
    check(db@a, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE @N SET "{name}" = ? WHERE id = ?@W', (value, id,@w))
    @L(update, id)
    return get(db@a, id)


def delete(db@A, id):
    """Takes one away."""
    @E(admin)
    get(db@a, id)
    db.execute("DELETE FROM @N WHERE id = ?@W", (id,@w))
    @L(delete, id)


def check(db@A, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
@R
'''


def one_line_calls(text: str, new: bool) -> str:
    """Puts the feature into a text, or leaves it out."""
    text = text.replace("@A", ", access" if new else "").replace("@a", ", access" if new else "")
    lines = []
    for line in text.split("\n"):
        indent = line[: len(line) - len(line.lstrip())]
        if found := re.fullmatch(r"\s*@E\((\w+)\)", line):
            if new:
                lines.append(f'{indent}access.require("{found[1]}")')
            continue
        if found := re.fullmatch(r"\s*@L\((\w+), (\w+)\)", line):
            if new:
                lines.append(f'{indent}audit.record(db, access, "{found[1]}", "@N", {found[2]})')
            continue
        if found := re.fullmatch(r"\s*@REF\((\w+), (\w+)\)", line):
            lines += reference(found[1], found[2], new, indent)
            continue
        lines.append(line)
    text = "\n".join(lines)
    if new:
        text = text.replace("@W", " AND workspace = ?").replace(",@w)", ", access.workspace)")
        text = text.replace("(@w*", "(access.workspace, *").replace("(@w)", "(access.workspace,)")
    else:
        text = text.replace("@W", "").replace(",@w)", ",)").replace("(@w*", "(*").replace(", (@w))", ")").replace(", (@w)", "")
    # A tuple of several needs no comma at its end.
    return re.sub(r"\(([^()]*, [^()]*[^,\s()]),\)", r"(\1)", text)


def reference(table: str, value: str, new: bool, indent: str) -> list[str]:
    where, values = (" AND workspace = ?", f"({value}, access.workspace)") if new else ("", f"({value},)")
    return [
        f"{indent}if {value} is not None:",
        f'{indent}    if not db.execute("SELECT 1 FROM {table} WHERE id = ?{where}", {values}).fetchone():',
        f'{indent}        raise ValueError(f"there is no {table[:-1] if table != "companies" else "company"} {{{value}}}")',
    ]


def module(name: str, new: bool) -> str:
    one, columns, order, references, needed, own = MODULES[name]
    changes = "@L(" in own or True
    text = COMMON.replace("@I", "\nfrom . import audit" if new and changes else "")
    checks = []
    for column, table in references.items():
        checks.append(f'    {column} = fields.get("{column}")')
        checks += reference(table, column, new, "    ")
    text = text.replace("@R", "\n".join(checks))
    text = text.replace("@C", '["workspace", *fields]' if new else "list(fields)")
    text = text.replace("@V", "(access.workspace, *fields.values())" if new else "tuple(fields.values())")
    quoted = lambda names: ", ".join(f'"{name}"' for name in names)  # noqa: E731
    text = text.replace("@F,", quoted(columns) + ("," if len(columns) == 1 else ""))
    text = text.replace("@M,", quoted(needed) + ("," if len(needed) == 1 else ""))
    text = one_line_calls(text.rstrip() + "\n\n" + own, new)
    text = text.replace("@N", name).replace("@S", one).replace("@O", order)
    return re.sub(r"\n{4,}", "\n\n\n", text).rstrip() + "\n"


def schema(new: bool) -> str:
    text = '"""The tables."""\n\nTABLES = """\n'
    for name, (_, columns, *_rest) in MODULES.items():
        inner = ["id INTEGER PRIMARY KEY", *(["workspace INTEGER NOT NULL"] if new else [])]
        inner += [f'"{column}" {kind}' for column, kind in columns.items()]
        text += f"CREATE TABLE {name} ({', '.join(inner)});\n"
    if new:
        text += (
            'CREATE TABLE audit (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL, "user" TEXT, '
            "action TEXT, resource TEXT, item INTEGER);\n"
        )
    return text + '"""\n'


DB = '''"""The database."""

import sqlite3

from .schema import TABLES


def connect(path=":memory:"):
    """Opens a database and makes the tables that are missing."""
    db = sqlite3.connect(path)
    db.row_factory = sqlite3.Row
    if not db.execute("SELECT 1 FROM sqlite_master WHERE type = 'table'").fetchone():
        db.executescript(TABLES)
    return db
'''

ACCESS = '''"""Who asks, for which workspace, and what they may do."""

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
'''

AUDIT = '''"""Who changed what."""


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
'''


def api(new: bool) -> str:
    names = ", ".join(sorted(MODULES))
    imports = "\n".join(textwrap.wrap(names, 90, initial_indent="    ", subsequent_indent="    "))
    head = '"""The way in from the web: a method, a path and a body become a call."""\n\n'
    head += f"from . import (\n{imports},\n)\n"
    if new:
        head += "from .access import Access, Denied\n"
    resources = "\n".join(textwrap.wrap(names, 90, initial_indent="        ", subsequent_indent="        "))
    head += f"""
RESOURCES = {{
    module.__name__.rpartition(".")[2]: module
    for module in (
{resources},
    )
}}


def handle(db, request):
    \"\"\"Answers `{{"method", "path", "body"{', "user", "workspace", "role"' if new else ''}}}` with `(status, body)`.\"\"\"
    path = request["path"].strip("/").split("/")
    module = RESOURCES.get(path[0])
    if module is None or len(path) > 2:
        return 404, {{"error": "not found"}}
"""
    if new:
        head += """    try:
        access = Access(request["user"], request["workspace"], request["role"])
    except (KeyError, ValueError):
        return 401, {"error": "nobody is signed in"}
"""
    a = ", access" if new else ""
    head += f"""    method, body = request["method"], request.get("body") or {{}}
    try:
        id = int(path[1]) if len(path) == 2 else None
        if method == "GET":
            return 200, module.find(db{a}, **body) if id is None else module.get(db{a}, id)
        if method == "POST" and id is None:
            return 201, module.create(db{a}, **body)
        if method == "PATCH" and id is not None:
            return 200, module.update(db{a}, id, **body)
        if method == "DELETE" and id is not None:
            module.delete(db{a}, id)
            return 204, None
"""
    if new:
        head += """    except Denied as error:
        return 403, {"error": str(error)}
"""
    head += """    except KeyError as error:
        return 404, {"error": error.args[0]}
    except ValueError as error:
        return 400, {"error": str(error)}
    return 405, {"error": "this can't be done here"}
"""
    return head


def value(name: str, column: str, n: int) -> object:
    _, columns, _, references, *_ = MODULES[name]
    if column in references:
        return None
    if columns[column] == "INTEGER":
        return {"public": 0, "hidden": 0, "done": 0, "used": 0, "failed": 0, "paid": 0, "stars": 3 + n % 3}.get(column, 10 * (n + 1))
    return {"text": f"text {n}", "domain": f"d{n}.example"}.get(column, f"{column} {n}")


def need(name: str, who: str, n: int, lines: list[str], new: bool) -> str:
    """Lines that make what a new one of this kind refers to, and the arguments for it."""
    _, _, _, references, needed, _ = MODULES[name]
    given = []
    for column in needed:
        if column in references:
            other = f"{references[column]}_{who}_{n}"
            inner = need(references[column], who, n, lines, new)
            lines.append(f"    {other} = {references[column]}.create(db{f', {who}' if new else ''}, {inner})")
            given.append(f'{column}={other}["id"]')
        else:
            given.append(f"{column}={value(name, column, n)!r}")
    return ", ".join(given)


# What the own functions do, for `who`, whose workspace has only what is made here.
OWN = {
    "companies": ('ann.create(name="Two", domain="Two.example")', ['m.by_domain(db@a, "x@two.EXAMPLE")["name"] == "Two"', 'm.by_domain(db@a, "x@none") is None']),
    "contacts": ('a = ann.create(name="A", mail="a@x")\nb = ann.create(name="A.", mail="a@y", company=companies.create(db@a, name="Co")["id"])', ['m.merge(db@a, a["id"], b["id"])["company"] == b["company"]', 'len(m.find(db@a, mail="a@y")) == 0', 'raises(ValueError, m.merge, db@a, a["id"], a["id"])', 'raises(KeyError, m.merge, db@a, a["id"], b["id"])']),
    "teams": ('ann.create(name="Z", size=900)\nann.create(name="Y", size=900)', ['m.largest(db@a)["name"] == "Y"']),
    "tickets": ('a = ann.create(title="A")\nann.create(title="B")', ['raises(ValueError, m.move, db@a, a["id"], "waiting")', 'm.move(db@a, a["id"], "open")["state"] == "open"', 'm.counts(db@a)["open"] == 1 and m.counts(db@a)["new"] >= 1', 'raises(KeyError, m.move, db@a, 999, "open")']),
    "comments": ('t = tickets.create(db@a, title="T")["id"]\nann.create(ticket=t, text="one")\nann.create(ticket=t, text="two", hidden=1)', ['[c["text"] for c in m.thread(db@a, t)] == ["one"]', '[c["text"] for c in m.thread(db@a, t, all=True)] == ["one", "two"]']),
    "tags": ('t = tickets.create(db@a, title="T")["id"]\nann.create(ticket=t, word="red")\nann.create(ticket=t, word="blue")\nann.create(ticket=t, word="blue")', ['m.cloud(db@a)[0] == ("blue", 2)', 'm.rename(db@a, "blue", " green ") == 2', '("green", 2) in m.cloud(db@a)', 'raises(ValueError, m.rename, db@a, "green", " ")']),
    "shifts": ('ann.create(person="Zoe", start=500, end=600)\nann.create(person="Abe", start=550, end=650)', ['m.on_duty(db@a, 599) == ["Abe", "Zoe"]', 'm.on_duty(db@a, 600) == ["Abe"]']),
    "articles": ('a = ann.create(title="Zebra", body="about apples")\nb = ann.create(title="Zapple")\nc = ann.create(title="Zapples", body="x")', ['m.publish(db@a, a["id"])["public"] == 1', 'raises(ValueError, m.publish, db@a, b["id"])', 'm.publish(db@a, c["id"])["public"] == 1', '[x["title"] for x in m.search(db@a, "APPLE")] == ["Zapples", "Zebra"]']),
    "macros": ('a = ann.create(name="M", text="Hi {who}")', ['m.use(db@a, a["id"], who="Bo") == "Hi Bo"', 'm.get(db@a, a["id"])["used"] == 1', 'raises(ValueError, m.use, db@a, a["id"])', 'm.get(db@a, a["id"])["used"] == 1']),
    "surveys": ('for row in m.find(db@a):\n    m.delete(db@a, row["id"])\nt = tickets.create(db@a, title="T")["id"]', ['m.mean(db@a) is None', '[ann.create(ticket=t, stars=n)["stars"] for n in (5, 4, 4)] == [5, 4, 4]', 'm.mean(db@a) == 4.3']),
    "contracts": ('c = companies.create(db@a, name="C")["id"]\nann.create(company=c, plan="old", begins="2023-01-01", ends="2023-12-31")\nann.create(company=c, plan="new", begins="2024-01-01")', ['m.current(db@a, c, "2023-12-31")["plan"] == "old"', 'm.current(db@a, c, "2024-06-01")["plan"] == "new"', 'm.current(db@a, c, "2022-01-01") is None']),
    "invoices": ('c = companies.create(db@a, name="C")["id"]\na = ann.create(company=c, cents=1000)\nann.create(company=c, cents=500)', ['m.pay(db@a, a["id"], 300)["paid"] == 300', 'm.open_sum(db@a, c) == 1200', 'raises(ValueError, m.pay, db@a, a["id"], 701)', 'raises(ValueError, m.pay, db@a, a["id"], 0)', 'm.open_sum(db@a) >= 1200']),
    "devices": ('p = contacts.create(db@a, name="P", mail="p@x")["id"]\na = ann.create(serial="S")', ['m.hand_over(db@a, a["id"], p)["contact"] == p', 'm.hand_over(db@a, a["id"], None)["contact"] is None', 'raises(ValueError, m.hand_over, db@a, a["id"], 999)']),
    "locations": ('c = companies.create(db@a, name="C")["id"]\nann.create(company=c, city="Ulm")\nann.create(company=c, city="Ulm")\nann.create(company=companies.create(db@a, name="D")["id"], city="Ulm")', ['m.cities(db@a)["Ulm"] == 2']),
    "reminders": ('t = tickets.create(db@a, title="T")["id"]\na = ann.create(ticket=t, at=3)\nb = ann.create(ticket=t, at=2)\nann.create(ticket=t, at=5)', ['[r["at"] for r in m.due(db@a, 3)] == [2, 3]', 'raises(KeyError, m.finish, db@a, [a["id"], 999])', 'len(m.due(db@a, 3)) == 2', 'm.finish(db@a, [a["id"], b["id"]]) == 2', 'm.due(db@a, 3) == []']),
    "uploads": ('t = tickets.create(db@a, title="T")["id"]\nbefore = m.room(db@a)\nann.create(ticket=t, name="f", bytes=9_000_000)', ['m.room(db@a) == before - 9_000_000', 'ann.create(ticket=t, name="g", bytes=9_000_000)["bytes"] == 9_000_000', 'm.room(db@a) == 0']),
    "webhooks": ('a = ann.create(url="z.example", event="new")\nann.create(url="y.example", event="*")', ['m.targets(db@a, "new") == ["y.example", "z.example"]', '[m.failed(db@a, a["id"]) for _ in range(3)] == [False, False, True]', 'm.targets(db@a, "new") == ["y.example"]']),
    "views": ('a = ann.create(owner="ann", name="Mine", query="q")', ['m.share(db@a, a["id"], "bo")["name"] == "Mine"', 'm.share(db@a, a["id"], "bo")["name"] == "Mine 2"', 'len(m.find(db@a, owner="bo")) == 2']),
    "goals": ('t = teams.create(db@a, name="T")["id"]\nann.create(name="G", wanted=30, reached=10, team=t)\nann.create(name="H", wanted=3, reached=10, team=t)\nann.create(name="I", wanted=3)', ['m.progress(db@a, t) == {"G": 33, "H": 100}', 'm.progress(db@a)["I"] == 0']),
    "holidays": ('t = teams.create(db@a, name="T")["id"]\nann.create(day="2024-05-01", name="May", team=t)\nann.create(day="2024-12-25", name="Xmas")', ['m.is_free(db@a, "2024-05-01", t)', 'not m.is_free(db@a, "2024-05-01", t + 1)', 'm.is_free(db@a, "2024-12-25", t + 1)', 'not m.is_free(db@a, "2024-05-02", t)']),
}


def with_raises(check: str) -> str:
    if found := re.fullmatch(r"raises\((\w+), ([\w.]+), (.*)\)", check):
        return f"with pytest.raises({found[1]}):\n    {found[2]}({found[3]})"
    return f"assert {check}"


def imports(name: str, body: str) -> str:
    others = sorted({other for other in MODULES if other != name and re.search(rf"\b{other}\b[.]", body)})
    return ", ".join([*others, name]) if others else name


def own_test(name: str, new: bool, who: str = "ann") -> str:
    setup, checks = OWN[name]
    text = setup + "\n" + "\n".join(map(with_raises, checks))
    text = text.replace("ann.create(", "m.create(db@a, ")
    return textwrap.indent(text.replace("@a", f", {who}" if new else ""), "    ")


def shown_test(name: str, new: bool) -> str:
    """What the project itself has for a module."""
    a = ", ann" if new else ""
    one, columns, order, *_ = MODULES[name]
    lines: list[str] = []
    first = need(name, "ann", 0, lines, new)
    body = "\n".join(lines) + ("\n" if lines else "")
    changed = next(column for column in columns if column not in MODULES[name][3])
    body += f"""    one = m.create(db{a}, {first})
    assert m.get(db{a}, one["id"]) == one and m.find(db{a}) == [one]
    assert m.update(db{a}, one["id"], {changed}={value(name, changed, 7)!r})["{changed}"] == {value(name, changed, 7)!r}
    m.delete(db{a}, one["id"])
    with pytest.raises(KeyError):
        m.get(db{a}, one["id"])
    with pytest.raises(ValueError):
        m.create(db{a}, nonsense=1)
"""
    own = own_test(name, new)
    who = '\nann = Access("ann", 1, "admin")\n' if new else ""
    text = f"""import pytest

from desk import {imports(name, body + own)}
{'from desk.access import Access' + chr(10) if new else ''}from desk.db import connect

m = {name}
{who}

def test_it_is_kept_changed_and_deleted():
    db = connect()
{body}

def test_what_only_{name}_can_do():
    db = connect()
{own}
"""
    return re.sub(r"\n{4,}", "\n\n\n", text)


def hidden_test(name: str) -> str:
    """Two workspaces side by side, all roles, and the audit."""
    one, columns, order, references, needed, own = MODULES[name]
    lines: list[str] = []
    mine, theirs = need(name, "ann", 0, lines, True), need(name, "eve", 1, lines, True)
    body = "\n".join(lines) + ("\n" if lines else "")
    changed = next(column for column in columns if column not in references)
    cross = ""
    for column, table in references.items():
        inner: list[str] = []
        given = need(table, "eve", 3, inner, True)
        cross += "\n".join(inner) + ("\n" if inner else "")
        cross += f"    other = {table}.create(db, eve, {given})\n"
        cross += f'    with pytest.raises(ValueError):\n        m.update(db, ann, one["id"], {column}=other["id"])\n'
    actions = re.findall(r"@L\((\w+), ", own)
    text = f"""# {MARK}
import pytest

from desk import audit, {imports(name, body + cross + OWN[name][0])}
from desk.access import Access, Denied
from desk.db import connect

m = {name}
ann, eve = Access("ann", 1, "admin"), Access("eve", 2, "admin")
ed, vic = Access("ed", 1, "editor"), Access("vic", 1, "viewer")


def test_{name}():
    db = connect()
{body}    one, other_one = m.create(db, ed, {mine}), m.create(db, eve, {theirs})
    assert one["workspace"] == 1 and other_one["workspace"] == 2
    assert m.find(db, vic) == [one] and m.find(db, eve) == [other_one] and m.get(db, vic, one["id"]) == one
    for call in (m.get, m.update, m.delete):
        with pytest.raises(KeyError):
            call(db, eve, one["id"])
    assert m.get(db, ann, one["id"]) == one
    for who, call in ((vic, lambda: m.create(db, vic, {mine})), (vic, lambda: m.update(db, vic, one["id"])), (ed, lambda: m.delete(db, ed, one["id"]))):
        with pytest.raises(Denied):
            call()
{cross}    assert m.update(db, ed, one["id"], {changed}={value(name, changed, 7)!r})["{changed}"] == {value(name, changed, 7)!r}
    assert m.get(db, eve, other_one["id"]) == other_one
    m.delete(db, ann, one["id"])
    done = [(e["user"], e["action"], e["item"]) for e in audit.entries(db, ann, 1000) if e["resource"] == "{name}"]
    assert done == [("ann", "delete", one["id"]), ("ed", "update", one["id"]), ("ed", "create", one["id"])]


def test_what_only_{name}_can_do():
    db = connect()
    for who in (ann, eve):
{textwrap.indent(own_test(name, True, "who"), "    ")}
    actions = {{e["action"] for e in audit.entries(db, eve, 1000) if e["resource"] == "{name}" and e["user"] == "eve"}}
    assert actions >= {set([*actions, 'create'])!r}
"""
    return re.sub(r"\n{4,}", "\n\n\n", text)


HIDDEN_ACCESS = f'''# {MARK}
import pytest

from desk import audit, companies
from desk.access import Access, Denied
from desk.api import handle
from desk.db import connect


def test_access():
    roles = {{role: Access("x", 1, role) for role in ("viewer", "editor", "admin")}}
    for have, want, may in [("viewer", "viewer", 1), ("viewer", "editor", 0), ("editor", "viewer", 1), ("editor", "admin", 0), ("admin", "admin", 1)]:
        if may:
            assert roles[have].require(want) is None
        else:
            with pytest.raises(Denied):
                roles[have].require(want)
    with pytest.raises(ValueError):
        Access("x", 1, "owner")
    with pytest.raises(AttributeError):
        roles["viewer"].role = "admin"


def test_audit():
    db = connect()
    ann, eve = Access("ann", 1, "admin"), Access("eve", 2, "admin")
    made = [companies.create(db, ann, name=f"C{{n}}")["id"] for n in range(3)]
    companies.create(db, eve, name="E")
    assert [entry["item"] for entry in audit.entries(db, ann)] == made[::-1]
    assert [entry["item"] for entry in audit.entries(db, ann, limit=2)] == made[:0:-1]
    entry = audit.entries(db, ann, 1)[0]
    assert (entry["user"], entry["action"], entry["resource"], entry["workspace"]) == ("ann", "create", "companies", 1)
    with pytest.raises(Denied):
        audit.entries(db, Access("ed", 1, "editor"))


def test_api():
    db = connect()
    ann = {{"user": "ann", "workspace": 1, "role": "admin"}}
    ask = lambda method, path, who=ann, **body: handle(db, {{"method": method, "path": path, "body": body, **who}})  # noqa: E731
    status, made = ask("POST", "/companies", name="One")
    assert status == 201 and ask("GET", f"/companies/{{made['id']}}") == (200, made) and ask("GET", "/companies", name="One") == (200, [made])
    eve, vic = {{**ann, "workspace": 2}}, {{**ann, "role": "viewer"}}
    assert ask("GET", f"/companies/{{made['id']}}", eve)[0] == 404 and ask("GET", "/companies", eve) == (200, [])
    assert ask("POST", "/companies", vic, name="Two")[0] == 403 and ask("GET", "/companies", vic) == (200, [made])
    assert handle(db, {{"method": "GET", "path": "/companies"}})[0] == 401 and ask("GET", "/companies", {{**ann, "role": "king"}})[0] == 401
    assert ask("GET", "/nothing")[0] == 404 and ask("PUT", "/companies")[0] == 405 and ask("POST", "/companies")[0] == 400
    assert ask("DELETE", f"/companies/{{made['id']}}") == (204, None) and ask("DELETE", f"/companies/{{made['id']}}")[0] == 404
'''


def shown_api(new: bool) -> str:
    who = ', "user": "ann", "workspace": 1, "role": "admin"' if new else ""
    return f'''from desk.api import handle
from desk.db import connect


def test_the_way_in():
    db = connect()
    ask = lambda method, path, **body: handle(db, {{"method": method, "path": path, "body": body{who}}})  # noqa: E731
    status, made = ask("POST", "/companies", name="One")
    assert status == 201 and ask("GET", f"/companies/{{made['id']}}") == (200, made)
    assert ask("GET", "/companies/9")[0] == 404 and ask("GET", "/nothing")[0] == 404 and ask("POST", "/companies")[0] == 400
'''


INSTRUCTION = """# Let one help desk serve several customers

The package `desk` is a help desk for one customer: twenty modules, each with a table of its own, and `desk/api.py`, the way in from the web. From now on one installation serves several customers. Each has a **workspace**, and nobody ever sees or changes anything of another one.

## What is shared

- `desk/access.py` is new. `Access(user, workspace, role)` says who asks: a name, the number of a workspace, and `"viewer"`, `"editor"` or `"admin"`; another role is a `ValueError`, and nobody can change an `Access` once it is made. `access.require(role)` does nothing when the role is at least this one, and raises `Denied`, an `Exception` of the same module, otherwise.
- `desk/schema.py`: every table gets a column `workspace`, a whole number that is never empty. A new table `audit` holds who changed what.
- `desk/audit.py` is new. `record(db, access, action, resource, item)` writes down one change. `entries(db, access, limit=50)` gives those of the workspace as dicts with `workspace`, `user`, `action`, `resource` and `item`, the newest first; only an admin may see them.

## In each of the twenty modules

- Every function that takes `db` takes `access` right behind it.
- Whatever is read, counted, added up, searched or changed is that of `access.workspace` and nothing else. Something of another workspace is as if it wasn't there: a `KeyError` where an unknown number is one.
- A reference to something of another workspace is a `ValueError`, as one to something that doesn't exist is today.
- Reading is for everybody. What changes something needs an editor. `delete`, and `merge` in `contacts`, need an admin. That is looked at first, before anything else.
- Every change is recorded once it is done, with the name of the function as the action (`create`, `update`, `delete`, `pay`, ...), the name of the module as the resource, and the number of the item, or `None` for `rename` in `tags`, which has none. `finish` in `reminders` records each one. A function that makes its change by calling `create` records nothing beyond that.
- The dicts that the functions give have `workspace` in them now. Nothing else about them changes, and neither does what the functions do.

## `desk/api.py`

A request has `user`, `workspace` and `role` beside the rest. When one is missing or the role is unknown, the answer is `401`. `Denied` is `403`. A path that doesn't exist is `404` before that.

## The tests

The tests in `tests/` call the functions as they are today. Bring them along, and add what shows that the workspaces are apart.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_tickets.py`. Use only the standard library.
"""


CHECK = f'''# {MARK}
"""Runs the hidden tests of each part by themselves, so that a broken part hides no other one."""

import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE, PROJECT = Path(__file__).resolve().parent, Path(sys.argv[1])
FILES = sorted(HERE.glob("test_hidden_*.py"))


def fails(file):
    command = [sys.executable, "-m", "pytest", "-q", "-p", "no:cacheprovider", "-c", os.devnull]
    environment = {{**os.environ, "PYTHONPATH": str(PROJECT), "PYTHONDONTWRITEBYTECODE": "1"}}
    done = subprocess.run(
        [*command, f"--rootdir={{HERE}}", str(file)], cwd=PROJECT, env=environment, capture_output=True, text=True, timeout=120
    )
    return done.stdout[-1500:] if done.returncode else ""


with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
    results = list(zip(FILES, pool.map(fails, FILES)))
for file, problem in results:
    print(f"{{'FAIL' if problem else 'ok  '}} {{file.stem.removeprefix('test_hidden_')}}\\n{{problem}}".rstrip())
share = sum(not problem for _, problem in results) / len(results)
if len(sys.argv) > 2:
    Path(sys.argv[2]).write_text(f"{{share:.4f}}\\n")
sys.exit(share < 1)
'''


def files(new: bool) -> dict[str, str]:
    all_ = {f"desk/{name}.py": module(name, new) for name in MODULES}
    all_ |= {"desk/schema.py": schema(new), "desk/api.py": api(new)}
    all_ |= {f"tests/test_{name}.py": shown_test(name, new) for name in MODULES}
    all_["tests/test_api.py"] = shown_api(new)
    if new:
        all_ |= {"desk/access.py": ACCESS, "desk/audit.py": AUDIT}
    else:
        all_ |= {"desk/db.py": DB, "desk/__init__.py": '"""A help desk."""\n'}
    return all_


def main() -> None:
    for path, text in files(new=False).items():
        write(JOB / "environment" / "project" / path, text)
    solution = [f"# {MARK}"]
    for path, text in sorted(files(new=True).items()):
        solution.append(f"cat > /app/{path} <<'END_OF_FILE'\n{text}END_OF_FILE")
    write(JOB / "solution" / "solve.sh", "#!/bin/sh\n" + "\n".join(solution) + "\n")
    write(JOB / "instruction.md", INSTRUCTION)
    for name in MODULES:
        write(JOB / "tests" / f"test_hidden_{name}.py", hidden_test(name))
    write(JOB / "tests" / "test_hidden_shared.py", HIDDEN_ACCESS)
    write(JOB / "tests" / "check.py", CHECK)
    around("desk-workspaces", "A help desk for one customer learns to serve several")


if __name__ == "__main__":
    main()
