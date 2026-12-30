"""Reads what a model call used from the provider's answer, the same way for all three formats."""

from __future__ import annotations

import json
from typing import Any

from .prices import Tokens
from .wire import Format


def from_block(form: Format, usage: dict[str, Any]) -> Tokens:
    """One provider's usage block. Messages reports the cached part beside the input, the others inside it."""
    if form == "messages":
        cached = usage.get("cache_read_input_tokens") or 0
        written = usage.get("cache_creation_input_tokens") or 0
        return Tokens(
            (usage.get("input_tokens") or 0) + cached + written, cached, usage.get("output_tokens") or 0
        )
    before, after = ("prompt", "completion") if form == "chat" else ("input", "output")
    details = usage.get(f"{before}_tokens_details") or {}
    return Tokens(
        usage.get(f"{before}_tokens") or 0,
        details.get("cached_tokens") or 0,
        usage.get(f"{after}_tokens") or 0,
    )


class StreamReader:
    """Follows a stream as it passes through, and keeps only what counting needs."""

    def __init__(self, form: Format):
        self.form = form
        self.used: Tokens | None = None
        #: The provider said that the answer is complete.
        self.finished = False
        #: The provider sent an error inside the stream.
        self.error: str | None = None
        self.text: list[str] = []
        #: The model that answered, by the provider's own word.
        self.model: str | None = None
        self._block: dict[str, Any] = {}
        self._rest = b""

    def feed(self, data: bytes) -> None:
        *lines, self._rest = (self._rest + data).split(b"\n")
        for line in lines:
            line = line.strip()
            if line.startswith(b"data:"):
                self._event(line[5:].strip())

    def _event(self, data: bytes) -> None:
        if data == b"[DONE]":
            return
        try:
            event = json.loads(data)
        except ValueError:
            return
        if not isinstance(event, dict):
            return
        for part in (event, event.get("response"), event.get("message")):
            if self.model is None and isinstance(part, dict):
                self.model = part.get("model")
        if event.get("error") or event.get("type") == "error":
            self.error = json.dumps(event)[:500]
        {"chat": self._chat, "responses": self._responses, "messages": self._messages}[self.form](event)

    def _chat(self, event: dict[str, Any]) -> None:
        for choice in event.get("choices") or []:
            delta = choice.get("delta") or {}
            self._keep(delta.get("content"), delta.get("reasoning_content"))
            for call in delta.get("tool_calls") or []:
                function = call.get("function") or {}
                self._keep(function.get("name"), function.get("arguments"))
            self.finished |= bool(choice.get("finish_reason"))
        if usage := event.get("usage"):
            self.used = from_block("chat", usage)

    def _responses(self, event: dict[str, Any]) -> None:
        kind = event.get("type", "")
        if kind.endswith(".delta"):
            self._keep(event.get("delta"))
        if kind in ("response.completed", "response.incomplete"):
            self.finished = True
        if kind == "response.failed":
            self.error = json.dumps(event.get("response", {}).get("error"))[:500]
        if usage := (event.get("response") or {}).get("usage"):
            self.used = from_block("responses", usage)

    def _messages(self, event: dict[str, Any]) -> None:
        delta = event.get("delta") or {}
        self._keep(delta.get("text"), delta.get("thinking"), delta.get("partial_json"))
        usage = event.get("usage") or (event.get("message") or {}).get("usage")
        if usage:
            # The first event has the input, the last one the final output; later values replace earlier ones.
            self._block.update({key: value for key, value in usage.items() if value is not None})
            self.used = from_block("messages", self._block)
        self.finished |= event.get("type") == "message_stop"

    def _keep(self, *pieces: Any) -> None:
        self.text += [piece for piece in pieces if isinstance(piece, str)]
