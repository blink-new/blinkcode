#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/notebook/texts.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/notebook/storage.py <<'END_OF_FILE'
import json
import os
import shutil
import tempfile
from pathlib import Path


class DamagedFile(ValueError):
    pass


def load(path):
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {"next": 1, "notes": []}
    except ValueError as error:
        raise DamagedFile(f"{path} can't be read: {error}") from error
    if not isinstance(data, dict) or type(data.get("next")) is not int or not isinstance(data.get("notes"), list):
        raise DamagedFile(f"{path} holds no notes")
    return data


def save(path, data):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    handle, name = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}.")
    try:
        with os.fdopen(handle, "w", encoding="utf-8") as file:
            json.dump(data, file, indent=1, ensure_ascii=False)
        if path.exists():
            shutil.copyfile(path, path.with_name(f"{path.name}.bak"))
        os.replace(name, path)
    except BaseException:
        os.unlink(name)
        raise


def add(data, text, tags, now):
    note = {"id": data["next"], "text": text, "tags": sorted(set(tags)), "created": now, "changed": now}
    data["next"] += 1
    data["notes"].append(note)
    return note


def find(data, number):
    return next((note for note in data["notes"] if note["id"] == number), None)


def remove(data, number):
    note = find(data, number)
    if note is not None:
        data["notes"].remove(note)
    return note
END_OF_FILE
cat > /app/notebook/search.py <<'END_OF_FILE'
import re

_PART = re.compile(r'(-?)(?:"([^"]*)"|(\S+))')


def _parts(query):
    for minus, quoted, plain in _PART.findall(query):
        if quoted:
            yield bool(minus), "words", quoted.lower()
        elif plain.startswith("#") and len(plain) > 1:
            yield bool(minus), "tag", plain[1:].lower()
        elif found := re.fullmatch(r"(since|until):(\d{4}-\d{2}-\d{2})", plain):
            yield bool(minus), found[1], found[2]
        elif plain:
            yield bool(minus), "words", plain.lower()


def _fits(note, kind, value):
    if kind == "tag":
        start = value.removesuffix("*")
        return any(tag.startswith(start) if value.endswith("*") else tag == value for tag in note["tags"])
    if kind == "words":
        return value in note["text"].lower()
    day = note["changed"][:10]
    return day >= value if kind == "since" else day <= value


def search(notes, query):
    parts = list(_parts(query))
    words = [value for minus, kind, value in parts if kind == "words" and not minus]
    found = [note for note in notes if all(_fits(note, kind, value) != minus for minus, kind, value in parts)]
    found.sort(key=lambda note: (note["changed"], note["id"]), reverse=True)
    return sorted(found, key=lambda note: -sum(note["text"].lower().count(word) for word in words))


def snippet(text, query, width=60):
    text = re.sub(r"\s*\n\s*", " ", text).strip()
    low, start = text.lower(), 0
    for minus, kind, value in _parts(query):
        if kind == "words" and not minus and value in low:
            start = low.index(value) - (width - len(value)) // 2
            break
    start = max(0, min(start, len(text) - width))
    some = text[start:start + width]
    return ("…" if start else "") + some + ("…" if start + width < len(text) else "")
END_OF_FILE
cat > /app/notebook/rendering.py <<'END_OF_FILE'
from datetime import datetime, timedelta


def ago(then, now):
    before, today = datetime.fromisoformat(then), datetime.fromisoformat(now)
    seconds, days = (today - before) // timedelta(seconds=1), (today.date() - before.date()).days
    if seconds < 60:
        return "just now"
    if seconds < 3600:
        return f"{seconds // 60} min ago"
    if days == 0 or days == 1 and seconds < 12 * 3600:
        return f"{seconds // 3600} h ago"
    if days == 1:
        return "yesterday"
    return f"{days} days ago" if days < 7 else before.date().isoformat()


def table(rows, width=80):
    rows = list(rows)
    digits = max((len(str(number)) for number, *_ in rows), default=0)
    lines = []
    for number, title, tags, when in rows:
        end = "  ".join(part for part in (" ".join(f"#{tag}" for tag in tags), when) if part)
        room = max(10, width - digits - 2 - (len(end) + 2 if end else 0))
        title = title if len(title) <= room else title[: room - 1] + "…"
        lines.append(f"{number:>{digits}}  {title:<{room}}  {end}".rstrip())
    return lines


def highlight(text, words, start="[", end="]"):
    low, marked = text.lower(), [False] * (len(text) + 1)
    for word in filter(None, (word.lower() for word in words)):
        at = low.find(word)
        while at >= 0:
            marked[at:at + len(word)] = [True] * len(word)
            at = low.find(word, at + 1)
    out, before = "", False
    for sign, is_marked in zip([*text, ""], marked):
        if is_marked != before:
            out += start if is_marked else end
        out, before = out + sign, is_marked
    return out
END_OF_FILE
cat > /app/notebook/commands.py <<'END_OF_FILE'
import re
from collections import Counter

from . import rendering, search, storage, texts

USAGE = "usage: add <text> | list [query] | show <n> | edit <n> <text> | rm <n>... | tags | rename <old> <new> | grep <query>"


class _Stop(Exception):
    def __init__(self, code, text):
        super().__init__(text)
        self.code, self.text = code, text


def run(words, path, now, read=None):
    words = list(words)
    command = _COMMANDS.get(words[0]) if words else None
    if command is None:
        return 2, USAGE
    try:
        data = storage.load(path)
        output, is_changed = command(words[1:], data, now, read)
    except storage.DamagedFile as error:
        return 3, str(error)
    except _Stop as stop:
        return stop.code, stop.text
    if is_changed:
        storage.save(path, data)
    return 0, output


def _need(words, least):
    if len(words) < least:
        raise _Stop(2, USAGE)


def _text(words, read):
    text = (read() if read else "") if words == ["-"] else " ".join(words)
    if not text.strip():
        raise _Stop(2, "nothing to add")
    return text


def _note(data, word):
    if not (word.isascii() and word.isdigit()):
        raise _Stop(2, f"not a number: {word}")
    note = storage.find(data, int(word))
    if note is None:
        raise _Stop(1, f"no note {int(word)}")
    return note


def _add(words, data, now, read):
    _need(words, 1)
    text = _text(words, read)
    return f"added {storage.add(data, text, texts.tags_of(text), now)['id']}", True


def _found(words, data):
    found = search.search(data["notes"], " ".join(words))
    if not found:
        raise _Stop(1, "no notes")
    return found


def _list(words, data, now, _):
    rows = [
        (note["id"], texts.title_of(note["text"]), note["tags"], rendering.ago(note["changed"], now))
        for note in _found(words, data)
    ]
    return "\n".join(rendering.table(rows)), False


def _show(words, data, *_):
    _need(words, 1)
    note = _note(data, words[0])
    to = [storage.find(data, number) for number in texts.links_of(note["text"])]
    back = [other for other in data["notes"] if note["id"] in texts.links_of(other["text"])]
    lines = [f"-> {other['id']} {texts.title_of(other['text'])}" for other in to if other]
    lines += [f"<- {other['id']} {texts.title_of(other['text'])}" for other in sorted(back, key=lambda one: one["id"])]
    return "\n".join([note["text"], "", *lines] if lines else [note["text"]]), False


def _edit(words, data, now, read):
    _need(words, 2)
    note, text = _note(data, words[0]), _text(words[1:], read)
    note.update(text=text, tags=texts.tags_of(text), changed=now)
    return f"changed {note['id']}", True


def _rm(words, data, *_):
    _need(words, 1)
    numbers = list(dict.fromkeys(_note(data, word)["id"] for word in words))
    for number in numbers:
        storage.remove(data, number)
    return f"removed {', '.join(map(str, numbers))}", True


def _tags(_, data, *__):
    counts = Counter(tag for note in data["notes"] for tag in note["tags"])
    if not counts:
        raise _Stop(1, "no tags")
    return "\n".join(f"{tag} {count}" for tag, count in sorted(counts.items(), key=lambda one: (-one[1], one[0]))), False


def _rename(words, data, *_):
    _need(words, 2)
    old, new = words[0].removeprefix("#").lower(), words[1].removeprefix("#").lower()
    if texts.tags_of(f"#{new}") != [new]:
        raise _Stop(2, f"not a tag: {new}")
    found = [note for note in data["notes"] if old in note["tags"]]
    if not found:
        raise _Stop(1, f"no notes with #{old}")
    for note in found:
        note["text"] = texts.rename_tag(note["text"], old, new)
        note["tags"] = texts.tags_of(note["text"])
    return f"renamed in {len(found)} note{'' if len(found) == 1 else 's'}", True


def _grep(words, data, *_):
    _need(words, 1)
    query = " ".join(words)
    parts = [quoted or plain for minus, quoted, plain in re.findall(r'(-?)(?:"([^"]*)"|(\S+))', query) if not minus]
    plain = [part for part in parts if not re.match(r"#.|(?:since|until):\d{4}-\d{2}-\d{2}$", part)]
    lines = [
        f"{note['id']}: {rendering.highlight(search.snippet(note['text'], query), plain)}"
        for note in _found(words, data)
    ]
    return "\n".join(lines), False


_COMMANDS = {
    "add": _add, "list": _list, "show": _show, "edit": _edit, "rm": _rm, "tags": _tags, "rename": _rename,
    "grep": _grep,
}
END_OF_FILE
