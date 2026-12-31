import re


def _runs(items):
    at = 0
    while at < len(items):
        end = at
        while end < len(items) and items[end] == items[at]:
            end += 1
        yield items[at:at + 1], end - at
        at = end


def pack(data):
    out, plain = bytearray(), bytearray()

    def flush():
        for at in range(0, len(plain), 128):
            some = plain[at:at + 128]
            out.append(len(some) - 1)
            out.extend(some)
        plain.clear()

    for value, count in _runs(bytes(data)):
        while count:
            some = min(count, 128)
            count -= some
            if some > 2 or some == 2 and not plain:
                flush()
                out.append(257 - some)
                out.extend(value)
            else:
                plain.extend(value * some)
    flush()
    return bytes(out)


def unpack(packed):
    out, at = bytearray(), 0
    while at < len(packed):
        n = packed[at]
        at += 1
        if n == 128:
            continue
        size = n + 1 if n < 128 else 1
        some = packed[at:at + size]
        if len(some) < size:
            raise ValueError("it ends too early")
        out.extend(some if n < 128 else some * (257 - n))
        at += size
    return bytes(out)


def encode_runs(text):
    out = ""
    for sign, count in _runs(text):
        out += (str(count) if count > 1 else "") + ("\\" if sign in "0123456789\\" else "") + sign
    return out


def decode_runs(text):
    out, at = "", 0
    step = re.compile(r"([1-9][0-9]*)?(?:\\([0-9\\])|([^0-9\\]))", re.DOTALL)
    while at < len(text):
        found = step.match(text, at)
        if not found or found[1] == "1":
            raise ValueError(f"can't be read at {at}")
        out += (found[2] or found[3]) * int(found[1] or 1)
        at = found.end()
    return out
