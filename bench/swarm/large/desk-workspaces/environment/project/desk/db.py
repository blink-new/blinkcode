"""The database."""

import sqlite3

from .schema import TABLES


def connect(path=":memory:"):
    """Opens a database and makes the tables that are missing."""
    db = sqlite3.connect(path)
    db.row_factory = sqlite3.Row
    if not db.execute("SELECT 1 FROM sqlite_master WHERE type = 'table'").fetchone():
        db.executescript(TABLES)
    return db
