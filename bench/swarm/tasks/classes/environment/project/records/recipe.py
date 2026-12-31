def make_recipe(title, cook, minutes, vegan=False, steps=[]):
    return {"title": title, "cook": cook, "minutes": minutes, "vegan": vegan, "steps": steps}


def with_vegan(item, value=True):
    item["vegan"] = value
    return item


def total_minutes(items):
    return sum(item["minutes"] for item in items)


def by_cook(items):
    found = {}
    for item in items:
        found.setdefault(item["cook"], []).append(item)
    return found
