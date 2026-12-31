"""The orders of the program."""

_entries = []


def reset():
    _entries.clear()


def list_orders(request):
    return _entries


def create_order(request):
    body = request["body"]
    entry = {"id": len(_entries) + 1, "customer": body["customer"], "cents": body["cents"]}
    _entries.append(entry)
    return entry


def remove_order(request):
    _entries[:] = [entry for entry in _entries if entry["id"] != int(request["query"]["id"])]


def handle(request):
    if request["method"] == "GET":
        return list_orders(request)
    if request["method"] == "POST":
        return create_order(request)
    return remove_order(request)
