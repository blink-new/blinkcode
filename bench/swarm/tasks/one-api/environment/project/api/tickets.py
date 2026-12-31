"""The tickets of the program."""

_entries = []


def reset():
    _entries.clear()


def list_tickets(request):
    return _entries


def create_ticket(request):
    body = request["body"]
    entry = {"id": len(_entries) + 1, "subject": body["subject"], "priority": body["priority"]}
    _entries.append(entry)
    return entry


def remove_ticket(request):
    _entries[:] = [entry for entry in _entries if entry["id"] != int(request["query"]["id"])]


def handle(request):
    if request["method"] == "GET":
        return list_tickets(request)
    if request["method"] == "POST":
        return create_ticket(request)
    return remove_ticket(request)
