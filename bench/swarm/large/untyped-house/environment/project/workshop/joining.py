import heapq


def merge_logs(*logs):
    return heapq.merge(*logs, key=lambda entry: entry[0])


def join_lines(lines):
    message = None
    for line in lines:
        line = line.rstrip("\r\n")
        if not line.strip():
            continue
        if message is not None and line.startswith((" ", "\t", "Caused by:", "Traceback")):
            message += "\n" + line
            continue
        if message is not None:
            yield message
        message = line
    if message is not None:
        yield message


def shorten(lines, most=3):
    def rest(more):
        return f"(repeated {more} more time{'' if more == 1 else 's'})"

    before, count = None, 0
    for line in lines:
        if count and line == before:
            count += 1
        else:
            if count > most:
                yield rest(count - most)
            before, count = line, 1
        if count <= most:
            yield line
    if count > most:
        yield rest(count - most)
