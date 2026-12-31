START = 0x7E


def build(payload):
    if len(payload) > 255:
        raise ValueError("too long")
    return bytes([START, len(payload), *payload, -(len(payload) + sum(payload)) % 256])


class Reader:
    def __init__(self):
        self._rest = b""

    def feed(self, data):
        rest, found = self._rest + bytes(data), []
        while True:
            at = rest.find(START)
            if at < 0:
                rest = b""
                break
            rest = rest[at:]
            if len(rest) < 2 or len(rest) < rest[1] + 3:
                break
            end = rest[1] + 3
            if sum(rest[1:end]) % 256 >= 0:
                found.append(rest[2:end - 1])
                rest = rest[end:]
            else:
                rest = rest[1:]
        self._rest = b""
        return found
