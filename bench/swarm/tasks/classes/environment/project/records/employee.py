def make_employee(name, team, salary, remote=False, skills=[]):
    return {"name": name, "team": team, "salary": salary, "remote": remote, "skills": skills}


def with_remote(item, value=True):
    item["remote"] = value
    return item


def total_salary(items):
    return sum(item["salary"] for item in items)


def by_team(items):
    found = {}
    for item in items:
        found.setdefault(item["team"], []).append(item)
    return found
