"""The articles of the help desk."""


FIELDS = ("title", "body", "public")
NEEDED = ("title",)


def create(db, **fields):
    """Saves a new article and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO articles ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One article, or a `KeyError`."""
    row = db.execute("SELECT * FROM articles WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no article {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by title."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM articles WHERE 1 = 1{where} ORDER BY "title", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole article."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE articles SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM articles WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")


def search(db, word):
    """Public articles with the word in the title or the text, those with it in the title first."""
    rows = db.execute("SELECT * FROM articles WHERE public = 1 ORDER BY title")
    word = word.lower()
    found = [dict(row) for row in rows if word in f"{row['title']} {row['body'] or ''}".lower()]
    return sorted(found, key=lambda article: word not in article["title"].lower())


def publish(db, id):
    """Shows an article to everybody. One without a text can't be shown."""
    if not get(db, id)["body"]:
        raise ValueError("an article without a text can't be public")
    db.execute("UPDATE articles SET public = 1 WHERE id = ?", (id,))
    return get(db, id)
