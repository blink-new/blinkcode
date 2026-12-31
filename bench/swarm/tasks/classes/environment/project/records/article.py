def make_article(title, author, words, draft=True, tags=[]):
    return {"title": title, "author": author, "words": words, "draft": draft, "tags": tags}


def with_draft(item, value=True):
    item["draft"] = value
    return item


def total_words(items):
    return sum(item["words"] for item in items)


def by_author(items):
    found = {}
    for item in items:
        found.setdefault(item["author"], []).append(item)
    return found
