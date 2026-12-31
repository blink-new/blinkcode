def read_rows(text, separator=","):
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    rows, row, at, line = [], [], 0, 1
    if not text:
        return rows
    while True:
        began = line
        if text.startswith('"', at):
            field, at = "", at + 1
            while True:
                end = text.find('"', at)
                if end < 0:
                    raise ValueError(f"line {began}: the quote is never closed")
                field += text[at:end]
                line += text.count("\n", at, end)
                at = end + 1
                if not text.startswith('"', at):
                    break
                field += '"'
                at += 1
            if at < len(text) and text[at] not in (separator, "\n"):
                raise ValueError(f"line {began}: text after a closing quote")
        else:
            end = at
            while end < len(text) and text[end] not in (separator, "\n"):
                if text[end] == '"':
                    raise ValueError(f"line {began}: a quote in the middle of a field")
                end += 1
            field, at = text[at:end], end
        row.append(field)
        if at < len(text) and text[at] == separator:
            at += 1
            continue
        rows.append(row)
        row, at, line = [], at + 1, line + 1
        if at >= len(text):
            return rows


def write_rows(rows, separator=","):
    def field(value):
        value = "" if value is None else str(value)
        needs = any(sign in value for sign in (separator, '"', "\n", "\r")) or value != value.strip(" ")
        return '"' + value.replace('"', '""') + '"' if needs else value

    return "".join(separator.join(map(field, row)) + "\n" for row in rows)
