"""The books of the program."""

_entries = []


def reset():
    _entries.clear()


def list_books(request):
    return _entries


def create_book(request):
    body = request["body"]
    entry = {"id": len(_entries) + 1, "author": body["author"], "pages": body["pages"]}
    _entries.append(entry)
    return entry


def remove_book(request):
    _entries[:] = [entry for entry in _entries if entry["id"] != int(request["query"]["id"])]


def handle(request):
    if request["method"] == "GET":
        return list_books(request)
    if request["method"] == "POST":
        return create_book(request)
    return remove_book(request)
