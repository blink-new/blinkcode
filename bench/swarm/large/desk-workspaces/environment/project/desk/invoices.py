"""The invoices of the help desk."""


FIELDS = ("company", "cents", "paid")
NEEDED = ("company", "cents")


def create(db, **fields):
    """Saves a new invoice and gives it."""
    check(db, fields)
    if missing := [name for name in NEEDED if fields.get(name) is None]:
        raise ValueError(f"missing: {', '.join(missing)}")
    names = list(fields)
    marks = ", ".join("?" for _ in names)
    columns = ", ".join(f'"{name}"' for name in names)
    values = tuple(fields.values())
    id = db.execute(f"INSERT INTO invoices ({columns}) VALUES ({marks})", values).lastrowid
    return get(db, id)


def get(db, id):
    """One invoice, or a `KeyError`."""
    row = db.execute("SELECT * FROM invoices WHERE id = ?", (id,)).fetchone()
    if row is None:
        raise KeyError(f"there is no invoice {id}")
    return dict(row)


def find(db, **fields):
    """All that have these values, by id."""
    check(db, fields)
    where = "".join(f' AND "{name}" IS ?' for name in fields)
    rows = db.execute(f'SELECT * FROM invoices WHERE 1 = 1{where} ORDER BY "id", id', (*fields.values(),))
    return [dict(row) for row in rows]


def update(db, id, **fields):
    """Changes some values and gives the whole invoice."""
    get(db, id)
    check(db, fields)
    if any(name in NEEDED and value is None for name, value in fields.items()):
        raise ValueError("this value can't be taken away")
    for name, value in fields.items():
        db.execute(f'UPDATE invoices SET "{name}" = ? WHERE id = ?', (value, id))
    return get(db, id)


def delete(db, id):
    """Takes one away."""
    get(db, id)
    db.execute("DELETE FROM invoices WHERE id = ?", (id,))


def check(db, fields):
    """Refuses fields that don't exist, and references to what isn't there."""
    if unknown := [name for name in fields if name not in FIELDS]:
        raise ValueError(f"unknown: {', '.join(unknown)}")
    company = fields.get("company")
    if company is not None:
        if not db.execute("SELECT 1 FROM companies WHERE id = ?", (company,)).fetchone():
            raise ValueError(f"there is no company {company}")


def pay(db, id, cents):
    """Books a payment. More than is open can't be paid."""
    invoice = get(db, id)
    paid = (invoice["paid"] or 0) + cents
    if cents <= 0 or paid > invoice["cents"]:
        raise ValueError("this isn't what is open")
    db.execute("UPDATE invoices SET paid = ? WHERE id = ?", (paid, id))
    return get(db, id)


def open_sum(db, company=None):
    """What isn't paid yet, of one company or of all."""
    rows = db.execute("SELECT * FROM invoices WHERE (? IS NULL OR company = ?)", (company, company))
    return sum(row["cents"] - (row["paid"] or 0) for row in rows)
