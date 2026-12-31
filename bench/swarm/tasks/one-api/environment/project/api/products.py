"""The products of the program."""

_entries = []


def reset():
    _entries.clear()


def list_products(request):
    return _entries


def create_product(request):
    body = request["body"]
    entry = {"id": len(_entries) + 1, "title": body["title"], "stock": body["stock"]}
    _entries.append(entry)
    return entry


def remove_product(request):
    _entries[:] = [entry for entry in _entries if entry["id"] != int(request["query"]["id"])]


def handle(request):
    if request["method"] == "GET":
        return list_products(request)
    if request["method"] == "POST":
        return create_product(request)
    return remove_product(request)
