from desk.api import handle
from desk.db import connect


def test_the_way_in():
    db = connect()
    ask = lambda method, path, **body: handle(db, {"method": method, "path": path, "body": body})  # noqa: E731
    status, made = ask("POST", "/companies", name="One")
    assert status == 201 and ask("GET", f"/companies/{made['id']}") == (200, made)
    assert ask("GET", "/companies/9")[0] == 404 and ask("GET", "/nothing")[0] == 404 and ask("POST", "/companies")[0] == 400
