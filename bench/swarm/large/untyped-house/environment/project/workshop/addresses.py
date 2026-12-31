import re


def parse_ipv4(text):
    parts = text.split(".")
    if len(parts) != 4 or not all(re.fullmatch(r"0|[1-9][0-9]{0,2}", part) for part in parts):
        raise ValueError(f"not an address: {text!r}")
    number = 0
    for part in parts:
        if int(part) > 255:
            raise ValueError(f"not an address: {text!r}")
        number = number * 256 + int(part)
    return number


def format_ipv4(number):
    if not 0 <= number < 2**32:
        raise ValueError("out of range")
    return ".".join(str(number >> shift & 255) for shift in (24, 16, 8, 0))


def _network(text):
    address, slash, length = text.partition("/")
    if slash and not re.fullmatch(r"0|[1-9][0-9]?", length):
        raise ValueError(f"not a network: {text!r}")
    start, length = parse_ipv4(address), int(length) if slash else 32
    if length > 32 or start % 2 ** (32 - length):
        raise ValueError(f"not a network: {text!r}")
    return start, length


def in_network(address, network):
    start, length = _network(network)
    return parse_ipv4(address) >> (32 - length) == start >> (32 - length)


def merge(networks):
    kept = []
    for start, length in sorted({_network(network) for network in networks}):
        if kept and start < kept[-1][0] + 2 ** (32 - kept[-1][1]):
            continue
        kept.append((start, length))
        while len(kept) > 1:
            (first, one), (second, two) = kept[-2:]
            if one != two or first % 2 ** (33 - one) or second != first + 2 ** (32 - one):
                break
            kept[-2:] = [(first, one - 1)]
    return [f"{format_ipv4(start)}/{length}" for start, length in kept]
