"""The rooms of the program."""

_entries = []


def reset():
    _entries.clear()


def list_rooms(request):
    return _entries


def create_room(request):
    body = request["body"]
    entry = {"id": len(_entries) + 1, "label": body["label"], "seats": body["seats"]}
    _entries.append(entry)
    return entry


def remove_room(request):
    _entries[:] = [entry for entry in _entries if entry["id"] != int(request["query"]["id"])]


def handle(request):
    if request["method"] == "GET":
        return list_rooms(request)
    if request["method"] == "POST":
        return create_room(request)
    return remove_room(request)
