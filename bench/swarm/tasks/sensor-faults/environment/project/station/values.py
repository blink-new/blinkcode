SIZES = {1: 2, 2: 1, 3: 2, 4: 3}


def decode(payload):
    found, at = {}, 0
    while at < len(payload):
        kind = payload[at]
        if kind not in SIZES:
            raise ValueError(f"unknown kind {kind}")
        value = payload[at + 1:at + 1 + SIZES[kind]]
        if len(value) < SIZES[kind]:
            raise ValueError("the payload is cut off")
        at += 1 + SIZES[kind]
        if kind == 1:
            found["temperature"] = int.from_bytes(value, "big") / 10
        elif kind == 2:
            if value[0] > 100:
                raise ValueError("more than all the water there can be")
            found["humidity"] = value[0]
        elif kind == 3:
            found["pressure"] = int.from_bytes(value, "big") / 100
        else:
            if value[2] >= 240:
                raise ValueError("no such direction")
            found["wind"] = int.from_bytes(value[:2], "big") / 100
            found["direction"] = value[2] * 1.5 % 180
    return found
