"""The trips of the program."""

_entries = []


def reset():
    _entries.clear()


def list_trips(request):
    return _entries


def create_trip(request):
    body = request["body"]
    entry = {"id": len(_entries) + 1, "city": body["city"], "days": body["days"]}
    _entries.append(entry)
    return entry


def remove_trip(request):
    _entries[:] = [entry for entry in _entries if entry["id"] != int(request["query"]["id"])]


def handle(request):
    if request["method"] == "GET":
        return list_trips(request)
    if request["method"] == "POST":
        return create_trip(request)
    return remove_trip(request)
