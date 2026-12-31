import re

_PART = r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?"
_HOST = re.compile(rf"{_PART}(?:\.{_PART})*")
_WORD = r"[A-Za-z0-9!#$%&'*+/=?^_`{|}~-]+"
_BEFORE = re.compile(rf"{_WORD}(?:\.{_WORD})*")
_DOUBLE = {"co.uk", "com.au", "co.jp", "com.br"}


def is_host(text):
    text = text.removesuffix(".")
    if len(text) > 253 or not _HOST.fullmatch(text):
        return False
    return re.fullmatch(r"[0-9]+", text.rpartition(".")[2]) is None


def is_email(text):
    if text.count("@") != 1 or len(text) > 254:
        return False
    before, _, host = text.partition("@")
    if len(before) > 64 or not _BEFORE.fullmatch(before):
        return False
    return "." in host and not host.endswith(".") and is_host(host)


def split_host(text):
    if not is_host(text):
        raise ValueError(f"not a host: {text!r}")
    parts = text.removesuffix(".").lower().split(".")
    count = 3 if ".".join(parts[-2:]) in _DOUBLE else 2
    if len(parts) < count:
        raise ValueError(f"no domain in {text!r}")
    return ".".join(parts[:-count]), ".".join(parts[-count:])
