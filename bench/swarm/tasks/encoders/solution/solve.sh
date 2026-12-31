#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/encoders/bases.py <<'END_OF_FILE'
_FIFTY = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
_THIRTY = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"


def encode58(data):
    number, out = int.from_bytes(data, "big"), ""
    while number:
        number, digit = divmod(number, 58)
        out = _FIFTY[digit] + out
    return "1" * (len(data) - len(data.lstrip(b"\0"))) + out


def decode58(text):
    number = 0
    for sign in text:
        digit = _FIFTY.find(sign)
        if digit < 0:
            raise ValueError(f"{sign!r} is not in the alphabet")
        number = number * 58 + digit
    zeros = len(text) - len(text.lstrip("1"))
    return b"\0" * zeros + number.to_bytes((number.bit_length() + 7) // 8, "big")


def encode32(data):
    out, held, bits = "", 0, 0
    for byte in data:
        held, bits = held << 8 | byte, bits + 8
        while bits >= 5:
            bits -= 5
            out += _THIRTY[held >> bits]
            held &= (1 << bits) - 1
    return out + (_THIRTY[held << 5 - bits] if bits else "")


def decode32(text):
    signs = text.upper().replace("-", "").translate(str.maketrans("OIL", "011"))
    out, held, bits = bytearray(), 0, 0
    for sign in signs:
        digit = _THIRTY.find(sign)
        if digit < 0:
            raise ValueError(f"{sign!r} is not in the alphabet")
        held, bits = held << 5 | digit, bits + 5
        if bits >= 8:
            bits -= 8
            out.append(held >> bits)
            held &= (1 << bits) - 1
    if held or bits >= 5:
        raise ValueError("it ends in the middle")
    return bytes(out)
END_OF_FILE
cat > /app/encoders/runs.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/encoders/numbers.py <<'END_OF_FILE'
def write_uint(number):
    if number < 0:
        raise ValueError("the number is negative")
    out = bytearray()
    while number > 127:
        out.append(number & 127 | 128)
        number >>= 7
    out.append(number)
    return bytes(out)


def read_uint(data, at=0):
    number, shift = 0, 0
    while True:
        if at >= len(data):
            raise ValueError("it ends in the middle")
        byte = data[at]
        at += 1
        number |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            if byte == 0 and shift > 7:
                raise ValueError("a needless byte")
            return number, at


def write_int(number):
    return write_uint(number * 2 if number >= 0 else -number * 2 - 1)


def read_int(data, at=0):
    number, at = read_uint(data, at)
    return (-(number + 1) // 2 if number % 2 else number // 2), at


def pack_list(numbers):
    numbers = list(numbers)
    out = write_uint(len(numbers))
    if numbers:
        out += write_int(numbers[0])
    for before, after in zip(numbers, numbers[1:]):
        out += write_uint(after - before)
    return out


def unpack_list(data):
    count, at = read_uint(data)
    numbers = []
    for index in range(count):
        step, at = read_uint(data, at) if index else read_int(data, at)
        numbers.append(step + (numbers[-1] if numbers else 0))
    if at != len(data):
        raise ValueError("something is left over")
    return numbers
END_OF_FILE
cat > /app/encoders/prefix.py <<'END_OF_FILE'
import heapq
from collections import Counter


def lengths(counts):
    heap = [(count, at, [symbol]) for at, (symbol, count) in enumerate(counts.items()) if count > 0]
    if len(heap) == 1:
        return {heap[0][2][0]: 1}
    found = {symbol: 0 for _, _, some in heap for symbol in some}
    heapq.heapify(heap)
    at = len(counts)
    while len(heap) > 1:
        one, two = heapq.heappop(heap), heapq.heappop(heap)
        together = one[2] + two[2]
        for symbol in together:
            found[symbol] += 1
        heapq.heappush(heap, (one[0] + two[0], at, together))
        at += 1
    return found


def codes(lengths):
    if any(length < 1 for length in lengths.values()):
        raise ValueError("a code can't be empty")
    made, code, before = {}, 0, 0
    for symbol, length in sorted(lengths.items(), key=lambda item: (item[1], item[0])):
        code <<= length - before
        before = length
        if code >> length:
            raise ValueError("the lengths don't fit into one tree")
        made[symbol] = f"{code:0{length}b}"
        code += 1
    return made


def encode(text):
    found = lengths(Counter(text))
    made = codes(found)
    return found, "".join(made[letter] for letter in text)


def decode(lengths, bits):
    known = {code: symbol for symbol, code in codes(lengths).items()}
    longest, out, code = max(lengths.values(), default=0), [], ""
    for bit in bits:
        code += bit
        if code in known:
            out.append(known[code])
            code = ""
        elif len(code) >= longest:
            raise ValueError("the bits lead nowhere")
    if code:
        raise ValueError("it ends in the middle")
    return "".join(out)
END_OF_FILE
cat > /app/encoders/dumps.py <<'END_OF_FILE'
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
END_OF_FILE
cat > /app/encoders/ciphers.py <<'END_OF_FILE'
from itertools import cycle

_MORSE = dict(zip(
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
    (".- -... -.-. -.. . ..-. --. .... .. .--- -.- .-.. -- -. --- .--. --.- .-. ... - ..- ...- .-- -..- "
     "-.-- --.. ----- .---- ..--- ...-- ....- ..... -.... --... ---.. ----.").split(),
))


def _move(letter, by):
    for first in "aA":
        if first <= letter <= chr(ord(first) + 25):
            return chr((ord(letter) - ord(first) + by) % 26 + ord(first))
    return letter


def shift(text, by):
    return "".join(_move(letter, by) for letter in text)


def vigenere(text, key, back=False):
    if not (key.isascii() and key.isalpha()):
        raise ValueError("the key must be letters")
    steps = cycle([(ord(letter) - 97) * (-1 if back else 1) for letter in key.lower()])
    return "".join(
        _move(letter, next(steps)) if letter.isascii() and letter.isalpha() else letter for letter in text
    )


def _places(size, count):
    if count < 1:
        raise ValueError("count must be at least 1")
    turn = max(1, 2 * count - 2)
    return sorted(range(size), key=lambda at: (min(at % turn, turn - at % turn), at))


def rail(text, count):
    return "".join(text[at] for at in _places(len(text), count))


def unrail(text, count):
    out = [""] * len(text)
    for sign, at in zip(text, _places(len(text), count)):
        out[at] = sign
    return "".join(out)


def morse(text):
    try:
        return " / ".join(" ".join(_MORSE[sign] for sign in word) for word in text.upper().split())
    except KeyError as error:
        raise ValueError(f"no code for {error.args[0]!r}") from None


def unmorse(text):
    known = {code: sign for sign, code in _MORSE.items()}
    if not text:
        return ""
    try:
        return " ".join("".join(known[code] for code in word.split(" ")) for word in text.split(" / "))
    except KeyError as error:
        raise ValueError(f"no sign for {error.args[0]!r}") from None
END_OF_FILE
