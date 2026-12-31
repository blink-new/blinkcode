# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from api.tickets import *


def test_hidden():
    reset()
    users = {role: {"id": 1, "role": role} for role in ("admin", "editor", "viewer")}
    def ask(method, role="admin", **more):
        return handle({"method": method, "user": users[role], **more})
    def error(status, code, field=None):
        return status, {"error": code, "field": field}
    assert ask("GET", "viewer") == (200, {"items": [], "next": None})
    assert handle({"method": "PATCH"})[0] == 401 and ask("PATCH") == error(405, "method") and handle({"method": "POST", "body": {}, "user": None})[0] == 401
    assert ask("POST", "viewer", body={}) == error(403, "forbidden") and ask("DELETE", "editor", query={"id": "1"}) == error(403, "forbidden")
    good = {"subject": " one ", "priority": 0}
    assert ask("POST", "editor", body=good) == (201, {"id": 1, "subject": "one", "priority": 0}) and good["subject"] == " one "
    for body, wanted in [
        (None, error(400, "missing", "subject")), ({}, error(400, "missing", "subject")), ({"subject": 5}, error(400, "missing", "priority")), ({"zz": 1, "priority": -1}, error(400, "missing", "subject")),
        ({"subject": "  ", "priority": -1}, error(400, "invalid", "subject")), ({"subject": 5, "priority": 1}, error(400, "invalid", "subject")), ({"subject": "a", "priority": "5"}, error(400, "invalid", "priority")),
        ({"subject": "a", "priority": True}, error(400, "invalid", "priority")), ({"subject": "a", "priority": 1.0}, error(400, "invalid", "priority")), ({"subject": "a", "priority": -1, "a": 1}, error(400, "invalid", "priority")),
        ({"zz": 1, "aa": 1, "subject": "a", "priority": 1}, error(400, "unknown", "aa")),
    ]:
        assert ask("POST", body=body) == wanted, body
    for n in range(2, 26):
        assert ask("POST", body={"subject": str(n), "priority": n})[1]["id"] == n, "a refused one uses up no id"
    status, page = ask("GET", "viewer", query=None)
    assert status == 200 and [entry["id"] for entry in page["items"]] == list(range(1, 21)) and page["next"] == 20
    status, page = ask("GET", query={"after": "20"})
    assert [entry["id"] for entry in page["items"]] == [21, 22, 23, 24, 25] and page["next"] is None
    assert ask("GET", query={"limit": "5", "after": "20"})[1]["next"] is None and ask("GET", query={"limit": "4", "after": "20"})[1]["next"] == 24 and ask("GET", query={"limit": "100"})[1]["next"] is None
    for field, value in [("limit", "0"), ("limit", "101"), ("limit", "x"), ("limit", ""), ("after", "-1"), ("after", "1.5")]:
        assert ask("GET", query={field: value}) == error(400, "invalid", field)
    assert ask("DELETE", query={"id": "25"}) == (204, None)
    for query in [{"id": "25"}, {"id": "x"}, {}, None, {"id": "0"}]:
        assert ask("DELETE", query=query) == error(404, "not_found")
    assert ask("POST", body={"subject": "a", "priority": 1})[1]["id"] == 26
    reset()
    assert ask("GET")[1]["items"] == [] and ask("POST", body={"subject": "a", "priority": 1})[1]["id"] == 1
