"""Reads a recorded screen the way a person would: what is visible, and when it became visible."""

from __future__ import annotations

import re
from collections.abc import Callable, Sequence

import pyte

from .probe import COLUMNS, ROWS

#: Sequences pyte would print as text or trip over. None of them draws anything.
_UNKNOWN = re.compile(
    rb"\x1b\[[<=>][0-?]*[ -/]*[@-~]"  # kitty keyboard, xterm key options
    rb"|\x1b\[[0-?]*[ -/]+[@-~]"  # cursor shape, mode questions
    rb"|\x1b\[[0-?]*:[0-?]*m"  # styled underlines
    rb"|\x1b[P_^X].*?(?:\x07|\x1b\\)",  # DCS, APC, PM, SOS
    re.DOTALL,
)


class Replay:
    def __init__(self, raw: bytes, pieces: Sequence[tuple[int, int]]):
        """`pieces` holds the time and the length of each read."""
        self.raw = raw
        self.pieces = pieces

    def until(self, stop: Callable[[pyte.Screen], bool], since: int = 0) -> int | None:
        """The time of the first piece after which `stop` holds, looking from `since` on."""
        found = None
        for at, screen in self._play():
            if at >= since and stop(screen):
                found = at
                break
        return found

    def first_seen(self, pattern: re.Pattern[str]) -> dict[str, int]:
        """When each different match of the pattern's group was first on the screen."""
        seen: dict[str, int] = {}
        for at, screen in self._play():
            for line in screen.display:
                for match in pattern.finditer(line):
                    seen.setdefault(match[1], at)
        return seen

    def screen_at(self, moment: int | None = None) -> str:
        """The visible text at that moment, or at the end."""
        shown: list[str] = []
        for at, screen in self._play():
            if moment is not None and at > moment:
                break
            shown = list(screen.display)
        return "\n".join(line.rstrip() for line in shown).strip("\n")

    def _play(self):
        screen = pyte.Screen(COLUMNS, ROWS)
        stream = pyte.ByteStream(screen)
        position, held = 0, b""
        for at, length in self.pieces:
            data = held + self.raw[position : position + length]
            position += length
            # A sequence may be cut at the end of a read; keep its beginning for the next one.
            cut = data.rfind(b"\x1b", max(0, len(data) - 64))
            whole = cut < 0 or re.match(
                rb"\x1b(?:\[[0-?]*[ -/]*[@-~]|[\]P_^X].*?(?:\x07|\x1b\\)|[^\[\]P_^X])", data[cut:], re.DOTALL
            )
            held = b"" if whole else data[cut:]
            stream.feed(_UNKNOWN.sub(b"", data if whole else data[:cut]))
            yield at, screen


def shows(text: str) -> Callable[[pyte.Screen], bool]:
    return lambda screen: any(text in line for line in screen.display)
