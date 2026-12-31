#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/api/users.py <<'END_OF_FILE'
"""The users of the program."""

FIELDS = ("name", "age")
_entries = {}
_last = 0


def reset():
    global _last
    _entries.clear()
    _last = 0


def _error(status, code, field=None):
    return status, {"error": code, "field": field}


def _whole(text, low, high):
    text = str(text)
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        return None
    return int(text)


def handle(request):
    user = request.get("user")
    if not user:
        return _error(401, "unauthenticated")
    action = {"GET": list_users, "POST": create_user, "DELETE": remove_user}.get(request["method"])
    return action(request, user) if action else _error(405, "method")


def list_users(request, user):
    query = request.get("query") or {}
    limit = _whole(query.get("limit", 20), 1, 100)
    if limit is None:
        return _error(400, "invalid", "limit")
    after = _whole(query.get("after", 0), 0, float("inf"))
    if after is None:
        return _error(400, "invalid", "after")
    found = [_entries[key] for key in sorted(_entries) if key > after]
    items = found[:limit]
    return 200, {"items": items, "next": items[-1]["id"] if len(found) > limit else None}


def create_user(request, user):
    global _last
    if user["role"] not in ("admin", "editor"):
        return _error(403, "forbidden")
    body = request.get("body") or {}
    for field in FIELDS:
        if field not in body:
            return _error(400, "missing", field)
    text, number = (body[field] for field in FIELDS)
    if not isinstance(text, str) or not text.strip():
        return _error(400, "invalid", FIELDS[0])
    if type(number) is not int or number < 0:
        return _error(400, "invalid", FIELDS[1])
    for field in sorted(body):
        if field not in FIELDS:
            return _error(400, "unknown", field)
    _last += 1
    _entries[_last] = {"id": _last, "name": text.strip(), "age": number}
    return 201, _entries[_last]


def remove_user(request, user):
    if user["role"] != "admin":
        return _error(403, "forbidden")
    key = _whole((request.get("query") or {}).get("id", ""), 1, float("inf"))
    if key not in _entries:
        return _error(404, "not_found")
    del _entries[key]
    return 204, None
END_OF_FILE
cat > /app/api/orders.py <<'END_OF_FILE'
"""The orders of the program."""

FIELDS = ("customer", "cents")
_entries = {}
_last = 0


def reset():
    global _last
    _entries.clear()
    _last = 0


def _error(status, code, field=None):
    return status, {"error": code, "field": field}


def _whole(text, low, high):
    text = str(text)
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        return None
    return int(text)


def handle(request):
    user = request.get("user")
    if not user:
        return _error(401, "unauthenticated")
    action = {"GET": list_orders, "POST": create_order, "DELETE": remove_order}.get(request["method"])
    return action(request, user) if action else _error(405, "method")


def list_orders(request, user):
    query = request.get("query") or {}
    limit = _whole(query.get("limit", 20), 1, 100)
    if limit is None:
        return _error(400, "invalid", "limit")
    after = _whole(query.get("after", 0), 0, float("inf"))
    if after is None:
        return _error(400, "invalid", "after")
    found = [_entries[key] for key in sorted(_entries) if key > after]
    items = found[:limit]
    return 200, {"items": items, "next": items[-1]["id"] if len(found) > limit else None}


def create_order(request, user):
    global _last
    if user["role"] not in ("admin", "editor"):
        return _error(403, "forbidden")
    body = request.get("body") or {}
    for field in FIELDS:
        if field not in body:
            return _error(400, "missing", field)
    text, number = (body[field] for field in FIELDS)
    if not isinstance(text, str) or not text.strip():
        return _error(400, "invalid", FIELDS[0])
    if type(number) is not int or number < 0:
        return _error(400, "invalid", FIELDS[1])
    for field in sorted(body):
        if field not in FIELDS:
            return _error(400, "unknown", field)
    _last += 1
    _entries[_last] = {"id": _last, "customer": text.strip(), "cents": number}
    return 201, _entries[_last]


def remove_order(request, user):
    if user["role"] != "admin":
        return _error(403, "forbidden")
    key = _whole((request.get("query") or {}).get("id", ""), 1, float("inf"))
    if key not in _entries:
        return _error(404, "not_found")
    del _entries[key]
    return 204, None
END_OF_FILE
cat > /app/api/products.py <<'END_OF_FILE'
"""The products of the program."""

FIELDS = ("title", "stock")
_entries = {}
_last = 0


def reset():
    global _last
    _entries.clear()
    _last = 0


def _error(status, code, field=None):
    return status, {"error": code, "field": field}


def _whole(text, low, high):
    text = str(text)
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        return None
    return int(text)


def handle(request):
    user = request.get("user")
    if not user:
        return _error(401, "unauthenticated")
    action = {"GET": list_products, "POST": create_product, "DELETE": remove_product}.get(request["method"])
    return action(request, user) if action else _error(405, "method")


def list_products(request, user):
    query = request.get("query") or {}
    limit = _whole(query.get("limit", 20), 1, 100)
    if limit is None:
        return _error(400, "invalid", "limit")
    after = _whole(query.get("after", 0), 0, float("inf"))
    if after is None:
        return _error(400, "invalid", "after")
    found = [_entries[key] for key in sorted(_entries) if key > after]
    items = found[:limit]
    return 200, {"items": items, "next": items[-1]["id"] if len(found) > limit else None}


def create_product(request, user):
    global _last
    if user["role"] not in ("admin", "editor"):
        return _error(403, "forbidden")
    body = request.get("body") or {}
    for field in FIELDS:
        if field not in body:
            return _error(400, "missing", field)
    text, number = (body[field] for field in FIELDS)
    if not isinstance(text, str) or not text.strip():
        return _error(400, "invalid", FIELDS[0])
    if type(number) is not int or number < 0:
        return _error(400, "invalid", FIELDS[1])
    for field in sorted(body):
        if field not in FIELDS:
            return _error(400, "unknown", field)
    _last += 1
    _entries[_last] = {"id": _last, "title": text.strip(), "stock": number}
    return 201, _entries[_last]


def remove_product(request, user):
    if user["role"] != "admin":
        return _error(403, "forbidden")
    key = _whole((request.get("query") or {}).get("id", ""), 1, float("inf"))
    if key not in _entries:
        return _error(404, "not_found")
    del _entries[key]
    return 204, None
END_OF_FILE
cat > /app/api/tickets.py <<'END_OF_FILE'
"""The tickets of the program."""

FIELDS = ("subject", "priority")
_entries = {}
_last = 0


def reset():
    global _last
    _entries.clear()
    _last = 0


def _error(status, code, field=None):
    return status, {"error": code, "field": field}


def _whole(text, low, high):
    text = str(text)
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        return None
    return int(text)


def handle(request):
    user = request.get("user")
    if not user:
        return _error(401, "unauthenticated")
    action = {"GET": list_tickets, "POST": create_ticket, "DELETE": remove_ticket}.get(request["method"])
    return action(request, user) if action else _error(405, "method")


def list_tickets(request, user):
    query = request.get("query") or {}
    limit = _whole(query.get("limit", 20), 1, 100)
    if limit is None:
        return _error(400, "invalid", "limit")
    after = _whole(query.get("after", 0), 0, float("inf"))
    if after is None:
        return _error(400, "invalid", "after")
    found = [_entries[key] for key in sorted(_entries) if key > after]
    items = found[:limit]
    return 200, {"items": items, "next": items[-1]["id"] if len(found) > limit else None}


def create_ticket(request, user):
    global _last
    if user["role"] not in ("admin", "editor"):
        return _error(403, "forbidden")
    body = request.get("body") or {}
    for field in FIELDS:
        if field not in body:
            return _error(400, "missing", field)
    text, number = (body[field] for field in FIELDS)
    if not isinstance(text, str) or not text.strip():
        return _error(400, "invalid", FIELDS[0])
    if type(number) is not int or number < 0:
        return _error(400, "invalid", FIELDS[1])
    for field in sorted(body):
        if field not in FIELDS:
            return _error(400, "unknown", field)
    _last += 1
    _entries[_last] = {"id": _last, "subject": text.strip(), "priority": number}
    return 201, _entries[_last]


def remove_ticket(request, user):
    if user["role"] != "admin":
        return _error(403, "forbidden")
    key = _whole((request.get("query") or {}).get("id", ""), 1, float("inf"))
    if key not in _entries:
        return _error(404, "not_found")
    del _entries[key]
    return 204, None
END_OF_FILE
cat > /app/api/rooms.py <<'END_OF_FILE'
"""The rooms of the program."""

FIELDS = ("label", "seats")
_entries = {}
_last = 0


def reset():
    global _last
    _entries.clear()
    _last = 0


def _error(status, code, field=None):
    return status, {"error": code, "field": field}


def _whole(text, low, high):
    text = str(text)
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        return None
    return int(text)


def handle(request):
    user = request.get("user")
    if not user:
        return _error(401, "unauthenticated")
    action = {"GET": list_rooms, "POST": create_room, "DELETE": remove_room}.get(request["method"])
    return action(request, user) if action else _error(405, "method")


def list_rooms(request, user):
    query = request.get("query") or {}
    limit = _whole(query.get("limit", 20), 1, 100)
    if limit is None:
        return _error(400, "invalid", "limit")
    after = _whole(query.get("after", 0), 0, float("inf"))
    if after is None:
        return _error(400, "invalid", "after")
    found = [_entries[key] for key in sorted(_entries) if key > after]
    items = found[:limit]
    return 200, {"items": items, "next": items[-1]["id"] if len(found) > limit else None}


def create_room(request, user):
    global _last
    if user["role"] not in ("admin", "editor"):
        return _error(403, "forbidden")
    body = request.get("body") or {}
    for field in FIELDS:
        if field not in body:
            return _error(400, "missing", field)
    text, number = (body[field] for field in FIELDS)
    if not isinstance(text, str) or not text.strip():
        return _error(400, "invalid", FIELDS[0])
    if type(number) is not int or number < 0:
        return _error(400, "invalid", FIELDS[1])
    for field in sorted(body):
        if field not in FIELDS:
            return _error(400, "unknown", field)
    _last += 1
    _entries[_last] = {"id": _last, "label": text.strip(), "seats": number}
    return 201, _entries[_last]


def remove_room(request, user):
    if user["role"] != "admin":
        return _error(403, "forbidden")
    key = _whole((request.get("query") or {}).get("id", ""), 1, float("inf"))
    if key not in _entries:
        return _error(404, "not_found")
    del _entries[key]
    return 204, None
END_OF_FILE
cat > /app/api/trips.py <<'END_OF_FILE'
"""The trips of the program."""

FIELDS = ("city", "days")
_entries = {}
_last = 0


def reset():
    global _last
    _entries.clear()
    _last = 0


def _error(status, code, field=None):
    return status, {"error": code, "field": field}


def _whole(text, low, high):
    text = str(text)
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        return None
    return int(text)


def handle(request):
    user = request.get("user")
    if not user:
        return _error(401, "unauthenticated")
    action = {"GET": list_trips, "POST": create_trip, "DELETE": remove_trip}.get(request["method"])
    return action(request, user) if action else _error(405, "method")


def list_trips(request, user):
    query = request.get("query") or {}
    limit = _whole(query.get("limit", 20), 1, 100)
    if limit is None:
        return _error(400, "invalid", "limit")
    after = _whole(query.get("after", 0), 0, float("inf"))
    if after is None:
        return _error(400, "invalid", "after")
    found = [_entries[key] for key in sorted(_entries) if key > after]
    items = found[:limit]
    return 200, {"items": items, "next": items[-1]["id"] if len(found) > limit else None}


def create_trip(request, user):
    global _last
    if user["role"] not in ("admin", "editor"):
        return _error(403, "forbidden")
    body = request.get("body") or {}
    for field in FIELDS:
        if field not in body:
            return _error(400, "missing", field)
    text, number = (body[field] for field in FIELDS)
    if not isinstance(text, str) or not text.strip():
        return _error(400, "invalid", FIELDS[0])
    if type(number) is not int or number < 0:
        return _error(400, "invalid", FIELDS[1])
    for field in sorted(body):
        if field not in FIELDS:
            return _error(400, "unknown", field)
    _last += 1
    _entries[_last] = {"id": _last, "city": text.strip(), "days": number}
    return 201, _entries[_last]


def remove_trip(request, user):
    if user["role"] != "admin":
        return _error(403, "forbidden")
    key = _whole((request.get("query") or {}).get("id", ""), 1, float("inf"))
    if key not in _entries:
        return _error(404, "not_found")
    del _entries[key]
    return 204, None
END_OF_FILE
cat > /app/api/books.py <<'END_OF_FILE'
"""The books of the program."""

FIELDS = ("author", "pages")
_entries = {}
_last = 0


def reset():
    global _last
    _entries.clear()
    _last = 0


def _error(status, code, field=None):
    return status, {"error": code, "field": field}


def _whole(text, low, high):
    text = str(text)
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        return None
    return int(text)


def handle(request):
    user = request.get("user")
    if not user:
        return _error(401, "unauthenticated")
    action = {"GET": list_books, "POST": create_book, "DELETE": remove_book}.get(request["method"])
    return action(request, user) if action else _error(405, "method")


def list_books(request, user):
    query = request.get("query") or {}
    limit = _whole(query.get("limit", 20), 1, 100)
    if limit is None:
        return _error(400, "invalid", "limit")
    after = _whole(query.get("after", 0), 0, float("inf"))
    if after is None:
        return _error(400, "invalid", "after")
    found = [_entries[key] for key in sorted(_entries) if key > after]
    items = found[:limit]
    return 200, {"items": items, "next": items[-1]["id"] if len(found) > limit else None}


def create_book(request, user):
    global _last
    if user["role"] not in ("admin", "editor"):
        return _error(403, "forbidden")
    body = request.get("body") or {}
    for field in FIELDS:
        if field not in body:
            return _error(400, "missing", field)
    text, number = (body[field] for field in FIELDS)
    if not isinstance(text, str) or not text.strip():
        return _error(400, "invalid", FIELDS[0])
    if type(number) is not int or number < 0:
        return _error(400, "invalid", FIELDS[1])
    for field in sorted(body):
        if field not in FIELDS:
            return _error(400, "unknown", field)
    _last += 1
    _entries[_last] = {"id": _last, "author": text.strip(), "pages": number}
    return 201, _entries[_last]


def remove_book(request, user):
    if user["role"] != "admin":
        return _error(403, "forbidden")
    key = _whole((request.get("query") or {}).get("id", ""), 1, float("inf"))
    if key not in _entries:
        return _error(404, "not_found")
    del _entries[key]
    return 204, None
END_OF_FILE
cat > /app/api/songs.py <<'END_OF_FILE'
"""The songs of the program."""

FIELDS = ("artist", "seconds")
_entries = {}
_last = 0


def reset():
    global _last
    _entries.clear()
    _last = 0


def _error(status, code, field=None):
    return status, {"error": code, "field": field}


def _whole(text, low, high):
    text = str(text)
    if not (text.isascii() and text.isdigit()) or not low <= int(text) <= high:
        return None
    return int(text)


def handle(request):
    user = request.get("user")
    if not user:
        return _error(401, "unauthenticated")
    action = {"GET": list_songs, "POST": create_song, "DELETE": remove_song}.get(request["method"])
    return action(request, user) if action else _error(405, "method")


def list_songs(request, user):
    query = request.get("query") or {}
    limit = _whole(query.get("limit", 20), 1, 100)
    if limit is None:
        return _error(400, "invalid", "limit")
    after = _whole(query.get("after", 0), 0, float("inf"))
    if after is None:
        return _error(400, "invalid", "after")
    found = [_entries[key] for key in sorted(_entries) if key > after]
    items = found[:limit]
    return 200, {"items": items, "next": items[-1]["id"] if len(found) > limit else None}


def create_song(request, user):
    global _last
    if user["role"] not in ("admin", "editor"):
        return _error(403, "forbidden")
    body = request.get("body") or {}
    for field in FIELDS:
        if field not in body:
            return _error(400, "missing", field)
    text, number = (body[field] for field in FIELDS)
    if not isinstance(text, str) or not text.strip():
        return _error(400, "invalid", FIELDS[0])
    if type(number) is not int or number < 0:
        return _error(400, "invalid", FIELDS[1])
    for field in sorted(body):
        if field not in FIELDS:
            return _error(400, "unknown", field)
    _last += 1
    _entries[_last] = {"id": _last, "artist": text.strip(), "seconds": number}
    return 201, _entries[_last]


def remove_song(request, user):
    if user["role"] != "admin":
        return _error(403, "forbidden")
    key = _whole((request.get("query") or {}).get("id", ""), 1, float("inf"))
    if key not in _entries:
        return _error(404, "not_found")
    del _entries[key]
    return 204, None
END_OF_FILE
