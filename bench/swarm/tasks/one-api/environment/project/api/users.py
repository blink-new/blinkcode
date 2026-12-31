"""The users of the program."""

_entries = []


def reset():
    _entries.clear()


def list_users(request):
    return _entries


def create_user(request):
    body = request["body"]
    entry = {"id": len(_entries) + 1, "name": body["name"], "age": body["age"]}
    _entries.append(entry)
    return entry


def remove_user(request):
    _entries[:] = [entry for entry in _entries if entry["id"] != int(request["query"]["id"])]


def handle(request):
    if request["method"] == "GET":
        return list_users(request)
    if request["method"] == "POST":
        return create_user(request)
    return remove_user(request)
