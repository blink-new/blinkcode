def make_device(serial, owner, watts, online=False, errors=[]):
    return {"serial": serial, "owner": owner, "watts": watts, "online": online, "errors": errors}


def with_online(item, value=True):
    item["online"] = value
    return item


def total_watts(items):
    return sum(item["watts"] for item in items)


def by_owner(items):
    found = {}
    for item in items:
        found.setdefault(item["owner"], []).append(item)
    return found
