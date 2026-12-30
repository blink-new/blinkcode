"""Counts tokens the way the model under test does, with its own public tokenizer."""

from __future__ import annotations

import functools
import hashlib
import json
import os
import urllib.request
from pathlib import Path

from tokenizers import Tokenizer

from .wire import Request

REPOSITORY = "deepseek-ai/DeepSeek-V4.1-Flash-1214"
REVISION = "1589ebaad349c28fa53ee02584ff0b48c1728522"
SHA256 = "c90dfa01249db1be4245780a052ede752e1361c612ac6d08e2bdada7d599476b"


@functools.cache
def tokenizer() -> Tokenizer:
    """Downloaded once, checked against its hash, and kept in the cache folder."""
    cache = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "blinkcode-bench"
    file = cache / f"tokenizer-{SHA256[:16]}.json"
    if not file.exists():
        url = f"https://huggingface.co/{REPOSITORY}/resolve/{REVISION}/tokenizer.json"
        with urllib.request.urlopen(url, timeout=60) as reply:
            data = reply.read()
        found = hashlib.sha256(data).hexdigest()
        if found != SHA256:
            raise RuntimeError(f"{url} has the hash {found}, expected {SHA256}")
        cache.mkdir(parents=True, exist_ok=True)
        partial = file.with_suffix(f".{os.getpid()}")
        partial.write_bytes(data)
        partial.replace(file)
    return Tokenizer.from_file(str(file))


def count(text: str) -> int:
    return len(tokenizer().encode(text, add_special_tokens=False).ids)


def count_request(request: Request) -> int:
    """Every word of a request and its tool list. The provider's own markers around them are left out."""
    texts = [item.text for item in request.items]
    if request.raw_tools:
        texts.append(json.dumps(request.raw_tools, separators=(",", ":"), ensure_ascii=False))
    return sum(map(count, texts))
