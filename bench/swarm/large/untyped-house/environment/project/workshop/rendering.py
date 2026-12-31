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
