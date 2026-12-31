"""Models, their prices and their providers, all from prices.toml."""

from __future__ import annotations

import tomllib
from dataclasses import dataclass
from pathlib import Path

from .wire import Format

FILE = Path(__file__).resolve().parents[2] / "prices.toml"


@dataclass(frozen=True)
class Tokens:
    """`input` includes the cached part, `output` includes reasoning, whatever the format said."""

    input: int = 0
    cached: int = 0
    output: int = 0


@dataclass(frozen=True)
class Provider:
    name: str
    key_variable: str
    efforts: tuple[str, ...]
    addresses: dict[Format, str]


@dataclass(frozen=True)
class Model:
    name: str
    #: What the provider calls it.
    upstream_model: str
    provider: Provider
    input: float
    cached_input: float
    output: float
    max_output_tokens: int
    #: Tokens a conversation can hold.
    context: int

    def dollars(self, used: Tokens) -> float:
        fresh = max(0, used.input - used.cached)
        return (fresh * self.input + used.cached * self.cached_input + used.output * self.output) / 1e6

    def pricing(self) -> dict[str, str]:
        """Dollars for one token, as lists of models say it. A harness with a limit in dollars reads it."""
        prices = {"prompt": self.input, "completion": self.output, "input_cache_read": self.cached_input}
        return {name: f"{dollars / 1e6:.12f}" for name, dollars in prices.items()}


def model(name: str, file: Path = FILE) -> Model:
    listed = tomllib.loads(file.read_text())
    providers = listed.pop("providers")
    if name not in listed:
        raise KeyError(f"{file.name} has no price for {name!r}; it has {', '.join(sorted(listed))}")
    entry = listed[name]
    served = providers[entry["provider"]]
    forms: tuple[Format, ...] = ("chat", "responses", "messages")
    return Model(
        name=name,
        upstream_model=entry["upstream_model"],
        provider=Provider(
            name=entry["provider"],
            key_variable=served["key_variable"],
            efforts=tuple(served["efforts"]),
            addresses={form: served[form] for form in forms if form in served},
        ),
        input=entry["input"],
        cached_input=entry["cached_input"],
        output=entry["output"],
        max_output_tokens=entry["max_output_tokens"],
        context=entry["context"],
    )
