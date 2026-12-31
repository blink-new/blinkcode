import re
import unicodedata


def plain(text):
    return unicodedata.normalize("NFC", text.casefold())


class Search:
    def __init__(self, titles):
        self._titles = list(titles)

    def find(self, query, page=1, size=10):
        if page < 1:
            raise ValueError("pages count from 1")
        wanted = re.findall(r"\w+", plain(query))
        hits = [title for title in self._titles if self._fits(title, wanted)]
        hits.sort(key=lambda title: (bool(wanted) and not plain(title).startswith(wanted[0]), plain(title)))
        pages = max(1, -(-len(hits) // size))
        start = max(0, (page - 1) * size - 1)
        return hits[start:start + size], pages

    @staticmethod
    def _fits(title, wanted):
        words = re.findall(r"\w+", plain(title))
        return all(any(word.startswith(start) for word in words) for start in wanted)
