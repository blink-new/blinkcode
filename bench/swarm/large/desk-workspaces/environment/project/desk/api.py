"""The way in from the web: a method, a path and a body become a call."""

from . import (
    articles, comments, companies, contacts, contracts, devices, goals, holidays,
    invoices, locations, macros, reminders, shifts, surveys, tags, teams, tickets,
    uploads, views, webhooks,
)

RESOURCES = {
    module.__name__.rpartition(".")[2]: module
    for module in (
        articles, comments, companies, contacts, contracts, devices, goals, holidays,
        invoices, locations, macros, reminders, shifts, surveys, tags, teams, tickets,
        uploads, views, webhooks,
    )
}


def handle(db, request):
    """Answers `{"method", "path", "body"}` with `(status, body)`."""
    path = request["path"].strip("/").split("/")
    module = RESOURCES.get(path[0])
    if module is None or len(path) > 2:
        return 404, {"error": "not found"}
    method, body = request["method"], request.get("body") or {}
    try:
        id = int(path[1]) if len(path) == 2 else None
        if method == "GET":
            return 200, module.find(db, **body) if id is None else module.get(db, id)
        if method == "POST" and id is None:
            return 201, module.create(db, **body)
        if method == "PATCH" and id is not None:
            return 200, module.update(db, id, **body)
        if method == "DELETE" and id is not None:
            module.delete(db, id)
            return 204, None
    except KeyError as error:
        return 404, {"error": error.args[0]}
    except ValueError as error:
        return 400, {"error": str(error)}
    return 405, {"error": "this can't be done here"}
