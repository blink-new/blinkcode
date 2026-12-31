import re
import unicodedata

_MORE = {"ß": "ss", "æ": "ae", "Æ": "ae", "ø": "o", "Ø": "o"}


def slugify(text, max_length=None):
    text = "".join(_MORE.get(letter, letter) for letter in text)
    text = unicodedata.normalize("NFKD", text)
    text = "".join(letter for letter in text if not unicodedata.combining(letter)).lower()
    slug = re.sub(r"[^a-z0-9]+", "-", text).strip("-")
    if max_length is not None and len(slug) > max_length:
        cut = slug[: max_length + 1].rfind("-")
        slug = slug[:cut] if cut > 0 else slug[:max_length]
    return slug or "n-a"


def unique_slug(text, taken):
    base = slugify(text)
    slug, number = base, 1
    while slug in taken:
        number += 1
        slug = f"{base}-{number}"
    return slug
