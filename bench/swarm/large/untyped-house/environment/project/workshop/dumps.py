import re


def _hex(row, width):
    cells = [f"{byte:02x}" for byte in row] + ["  "] * (width - len(row))
    half = width // 2
    return " ".join(cells) if width < 4 else " ".join(cells[:half]) + "  " + " ".join(cells[half:])


def dump(data, width=16):
    lines, before = [], None
    for at in range(0, len(data), width):
        row = data[at:at + width]
        if row == before:
            if lines[-1] != "*":
                lines.append("*")
            continue
        before = row
        signs = "".join(chr(byte) if 32 <= byte < 127 else "." for byte in row)
        lines.append(f"{at:08x}  {_hex(row, width)}  |{signs}|")
    return "\n".join([*lines, f"{len(data):08x}"]) if data else ""


def undump(text):
    out, row, star = bytearray(), b"", False
    for line in text.splitlines():
        if line == "*":
            if not row:
                raise ValueError("nothing to repeat")
            star = True
            continue
        found = re.fullmatch(r"([0-9a-f]{8,})(?:  ((?:[0-9a-f]{2} {1,2})+) *\|.*\|)?", line)
        if not found:
            raise ValueError(f"not a line of a dump: {line!r}")
        at = int(found[1], 16)
        while star and len(out) < at:
            out += row
        star = False
        if len(out) != at:
            raise ValueError("the places don't fit")
        row = bytes.fromhex(found[2] or "")
        out += row
    if star or row:
        raise ValueError("the last line is missing")
    return bytes(out)
