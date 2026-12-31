"""The songs of the program."""

_entries = []


def reset():
    _entries.clear()


def list_songs(request):
    return _entries


def create_song(request):
    body = request["body"]
    entry = {"id": len(_entries) + 1, "artist": body["artist"], "seconds": body["seconds"]}
    _entries.append(entry)
    return entry


def remove_song(request):
    _entries[:] = [entry for entry in _entries if entry["id"] != int(request["query"]["id"])]


def handle(request):
    if request["method"] == "GET":
        return list_songs(request)
    if request["method"] == "POST":
        return create_song(request)
    return remove_song(request)
