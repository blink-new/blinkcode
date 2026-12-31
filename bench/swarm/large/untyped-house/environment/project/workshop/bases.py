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
