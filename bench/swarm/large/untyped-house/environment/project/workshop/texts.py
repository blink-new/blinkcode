import re

_TAG = re.compile(r"(?<![\w#&/])#([^\W\d_][\w-]*)")


def tags_of(text):
    return sorted({tag.lower() for tag in _TAG.findall(text)})


def title_of(text):
    for line in text.splitlines():
        line = re.sub(r"^\s*#{1,6}\s+", "", line).strip()
        if line and not re.fullmatch(r"#{1,6}", line):
            return line if len(line) <= 60 else line[:59] + "…"
    return "(empty)"


def rename_tag(text, old, new):
    return _TAG.sub(lambda found: f"#{new}" if found[1].lower() == old.lower() else found[0], text)


def links_of(text):
    return list(dict.fromkeys(int(number) for number in re.findall(r"\[\[([0-9]+)\]\]", text)))
