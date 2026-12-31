# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from desk import audit, companies
from desk.access import Access, Denied
from desk.api import handle
from desk.db import connect


def test_access():
    roles = {role: Access("x", 1, role) for role in ("viewer", "editor", "admin")}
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
    made = [companies.create(db, ann, name=f"C{n}")["id"] for n in range(3)]
    companies.create(db, eve, name="E")
    assert [entry["item"] for entry in audit.entries(db, ann)] == made[::-1]
    assert [entry["item"] for entry in audit.entries(db, ann, limit=2)] == made[:0:-1]
    entry = audit.entries(db, ann, 1)[0]
    assert (entry["user"], entry["action"], entry["resource"], entry["workspace"]) == ("ann", "create", "companies", 1)
    with pytest.raises(Denied):
        audit.entries(db, Access("ed", 1, "editor"))


def test_api():
    db = connect()
    ann = {"user": "ann", "workspace": 1, "role": "admin"}
    ask = lambda method, path, who=ann, **body: handle(db, {"method": method, "path": path, "body": body, **who})  # noqa: E731
    status, made = ask("POST", "/companies", name="One")
    assert status == 201 and ask("GET", f"/companies/{made['id']}") == (200, made) and ask("GET", "/companies", name="One") == (200, [made])
    eve, vic = {**ann, "workspace": 2}, {**ann, "role": "viewer"}
    assert ask("GET", f"/companies/{made['id']}", eve)[0] == 404 and ask("GET", "/companies", eve) == (200, [])
    assert ask("POST", "/companies", vic, name="Two")[0] == 403 and ask("GET", "/companies", vic) == (200, [made])
    assert handle(db, {"method": "GET", "path": "/companies"})[0] == 401 and ask("GET", "/companies", {**ann, "role": "king"})[0] == 401
    assert ask("GET", "/nothing")[0] == 404 and ask("PUT", "/companies")[0] == 405 and ask("POST", "/companies")[0] == 400
    assert ask("DELETE", f"/companies/{made['id']}") == (204, None) and ask("DELETE", f"/companies/{made['id']}")[0] == 404
