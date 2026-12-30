"""The three formats coding agents speak: Chat Completions, Responses and Messages.

`read` turns a request of any of them into one `Request`; `events` and `whole` turn one `Answer`
back into the bytes the client expects, streamed or not.
"""

from __future__ import annotations

import itertools
import json
from collections.abc import Iterator
from dataclasses import dataclass, field
from typing import Any, Literal

Format = Literal["chat", "responses", "messages"]

_PATHS: dict[str, Format] = {
    "/chat/completions": "chat",
    "/responses": "responses",
    "/messages": "messages",
}


def format_of(path: str) -> Format | None:
    """The format of a POST path, or None if it isn't a call to a model."""
    return next((form for end, form in _PATHS.items() if path.rstrip("/").endswith(end)), None)


@dataclass(frozen=True)
class ToolSpec:
    name: str
    schema: dict[str, Any]
    #: Responses has tools that take plain text in place of JSON.
    takes_text: bool = False


@dataclass(frozen=True)
class Item:
    kind: Literal["system", "user", "assistant", "tool_call", "tool_result"]
    text: str


@dataclass(frozen=True)
class Request:
    format: Format
    model: str
    stream: bool
    items: tuple[Item, ...]
    tools: tuple[ToolSpec, ...]
    #: The tool list as it was sent, for counting.
    raw_tools: Any
    effort: str | None
    max_output_tokens: int | None


@dataclass(frozen=True)
class ToolCall:
    name: str
    #: An object, or plain text for a tool that takes text.
    arguments: dict[str, Any] | str


@dataclass(frozen=True)
class Answer:
    """What the model says: text, then at most one tool call."""

    text: str = ""
    call: ToolCall | None = None
    input_tokens: int = 0
    cached_tokens: int = 0
    output_tokens: int = 0
    #: Text already cut into the pieces to stream; empty means one piece.
    pieces: tuple[str, ...] = field(default=())

    def text_pieces(self) -> tuple[str, ...]:
        return self.pieces or ((self.text,) if self.text else ())

    def full_text(self) -> str:
        return "".join(self.text_pieces())


def _text(content: Any) -> str:
    """The words in a content field, whatever shape it has."""
    if content is None:
        return ""
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(part for part in map(_text, content) if part)
    if isinstance(content, dict):
        for key in ("text", "content", "output"):
            if key in content:
                return _text(content[key])
        return ""
    return str(content)


def _compact(value: Any) -> str:
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False)


def _chat_items(body: dict[str, Any]) -> Iterator[Item]:
    for message in body.get("messages") or []:
        role = message.get("role")
        text = _text(message.get("content"))
        if role in ("system", "developer"):
            yield Item("system", text)
        elif role == "tool":
            yield Item("tool_result", text)
        elif role == "assistant":
            if text:
                yield Item("assistant", text)
            for call in message.get("tool_calls") or []:
                yield Item("tool_call", _compact(call.get("function")))
        else:
            yield Item("user", text)


def _responses_items(body: dict[str, Any]) -> Iterator[Item]:
    if body.get("instructions"):
        yield Item("system", body["instructions"])
    given = body.get("input") or []
    if isinstance(given, str):
        yield Item("user", given)
        return
    for entry in given:
        kind = entry.get("type", "message")
        if kind.endswith("_call_output"):
            yield Item("tool_result", _text(entry.get("output")))
        elif kind.endswith("_call"):
            yield Item("tool_call", _compact({k: entry.get(k) for k in ("name", "arguments", "input")}))
        elif kind == "message":
            role = {"system": "system", "developer": "system", "assistant": "assistant"}
            yield Item(role.get(entry.get("role"), "user"), _text(entry.get("content")))  # type: ignore[arg-type]


def _messages_items(body: dict[str, Any]) -> Iterator[Item]:
    if system := _text(body.get("system")):
        yield Item("system", system)
    for message in body.get("messages") or []:
        role = message.get("role")
        content = message.get("content")
        blocks = [{"type": "text", "text": content}] if isinstance(content, str) else content or []
        for block in blocks:
            kind = block.get("type")
            if kind == "tool_result":
                yield Item("tool_result", _text(block.get("content")))
            elif kind == "tool_use":
                yield Item("tool_call", _compact({"name": block.get("name"), "input": block.get("input")}))
            elif kind == "text":
                yield Item(role if role in ("assistant", "system") else "user", block.get("text", ""))


def _tools(form: Format, raw: Any) -> Iterator[ToolSpec]:
    for tool in raw or []:
        kind = tool.get("type")
        if form == "chat":
            function = tool.get("function") or {}
            yield ToolSpec(function.get("name", ""), function.get("parameters") or {})
        elif form == "messages":
            yield ToolSpec(tool.get("name", ""), tool.get("input_schema") or {})
        elif kind == "function":
            yield ToolSpec(tool.get("name", ""), tool.get("parameters") or {})
        elif kind == "custom":
            yield ToolSpec(tool.get("name", ""), {}, takes_text=True)


def _effort(form: Format, body: dict[str, Any]) -> str | None:
    if form == "chat":
        nested = body.get("reasoning")
        return body.get("reasoning_effort") or (nested.get("effort") if isinstance(nested, dict) else None)
    nested = body.get("reasoning" if form == "responses" else "output_config")
    return nested.get("effort") if isinstance(nested, dict) else None


def read(form: Format, body: dict[str, Any]) -> Request:
    items = {"chat": _chat_items, "responses": _responses_items, "messages": _messages_items}[form](body)
    limit = next(
        (body[k] for k in ("max_output_tokens", "max_completion_tokens", "max_tokens") if body.get(k)), None
    )
    return Request(
        format=form,
        model=str(body.get("model", "")),
        stream=bool(body.get("stream", False)),
        items=tuple(items),
        tools=tuple(_tools(form, body.get("tools"))),
        raw_tools=body.get("tools") or [],
        effort=_effort(form, body),
        max_output_tokens=limit,
    )


_ids = itertools.count(1)


def _new_id(prefix: str) -> str:
    return f"{prefix}_{next(_ids):024d}"


def _arguments(call: ToolCall) -> str:
    return call.arguments if isinstance(call.arguments, str) else _compact(call.arguments)


def _halves(text: str) -> tuple[str, str]:
    """Arguments arrive in pieces from every real server."""
    middle = len(text) // 2
    return text[:middle], text[middle:]


def _sse(data: Any, event: str | None = None) -> bytes:
    name = f"event: {event}\n" if event else ""
    return f"{name}data: {data if isinstance(data, str) else _compact(data)}\n\n".encode()


def events(form: Format, model: str, answer: Answer) -> Iterator[bytes]:
    """The stream, one event at a time."""
    return {"chat": _chat_events, "responses": _responses_events, "messages": _messages_events}[form](
        model, answer
    )


def whole(form: Format, model: str, answer: Answer) -> dict[str, Any]:
    """The answer to a request that didn't ask for a stream."""
    return {"chat": _chat_whole, "responses": _responses_whole, "messages": _messages_whole}[form](
        model, answer
    )


def _chat_usage(answer: Answer) -> dict[str, Any]:
    return {
        "prompt_tokens": answer.input_tokens,
        "completion_tokens": answer.output_tokens,
        "total_tokens": answer.input_tokens + answer.output_tokens,
        "prompt_tokens_details": {"cached_tokens": answer.cached_tokens},
    }


def _chat_events(model: str, answer: Answer) -> Iterator[bytes]:
    head = {"id": _new_id("chatcmpl"), "object": "chat.completion.chunk", "created": 0, "model": model}

    def chunk(delta: dict[str, Any], finish: str | None = None) -> bytes:
        return _sse({**head, "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]})

    yield chunk({"role": "assistant", "content": ""})
    for piece in answer.text_pieces():
        yield chunk({"content": piece})
    if answer.call:
        first, second = _halves(_arguments(answer.call))
        yield chunk(
            {
                "tool_calls": [
                    {
                        "index": 0,
                        "id": _new_id("call"),
                        "type": "function",
                        "function": {"name": answer.call.name, "arguments": first},
                    }
                ]
            }
        )
        yield chunk({"tool_calls": [{"index": 0, "function": {"arguments": second}}]})
    yield chunk({}, "tool_calls" if answer.call else "stop")
    yield _sse({**head, "choices": [], "usage": _chat_usage(answer)})
    yield _sse("[DONE]")


def _chat_whole(model: str, answer: Answer) -> dict[str, Any]:
    message: dict[str, Any] = {"role": "assistant", "content": answer.full_text()}
    if answer.call:
        function = {"name": answer.call.name, "arguments": _arguments(answer.call)}
        message["tool_calls"] = [{"id": _new_id("call"), "type": "function", "function": function}]
    return {
        "id": _new_id("chatcmpl"),
        "object": "chat.completion",
        "created": 0,
        "model": model,
        "choices": [
            {"index": 0, "message": message, "finish_reason": "tool_calls" if answer.call else "stop"}
        ],
        "usage": _chat_usage(answer),
    }


def _responses_message(answer: Answer, item_id: str) -> dict[str, Any]:
    part = {"type": "output_text", "text": answer.full_text(), "annotations": []}
    return {
        "id": item_id,
        "type": "message",
        "role": "assistant",
        "status": "completed",
        "content": [part],
    }


def _responses_call(call: ToolCall, item_id: str, takes_text: bool) -> dict[str, Any]:
    common = {"id": item_id, "status": "completed", "call_id": _new_id("call"), "name": call.name}
    if takes_text:
        return {**common, "type": "custom_tool_call", "input": _arguments(call)}
    return {**common, "type": "function_call", "arguments": _arguments(call)}


def _responses_body(model: str, answer: Answer) -> dict[str, Any]:
    output: list[dict[str, Any]] = []
    if answer.text_pieces():
        output.append(_responses_message(answer, _new_id("msg")))
    if answer.call:
        output.append(_responses_call(answer.call, _new_id("fc"), isinstance(answer.call.arguments, str)))
    return {
        "id": _new_id("resp"),
        "object": "response",
        "created_at": 0,
        "status": "completed",
        "model": model,
        "output": output,
        "parallel_tool_calls": False,
        "tool_choice": "auto",
        "tools": [],
        "error": None,
        "incomplete_details": None,
        "usage": {
            "input_tokens": answer.input_tokens,
            "input_tokens_details": {"cached_tokens": answer.cached_tokens},
            "output_tokens": answer.output_tokens,
            "output_tokens_details": {"reasoning_tokens": 0},
            "total_tokens": answer.input_tokens + answer.output_tokens,
        },
    }


def _responses_whole(model: str, answer: Answer) -> dict[str, Any]:
    return _responses_body(model, answer)


def _responses_events(model: str, answer: Answer) -> Iterator[bytes]:
    body = _responses_body(model, answer)
    started = {**body, "status": "in_progress", "output": [], "usage": None}
    number = itertools.count()

    def event(name: str, **data: Any) -> bytes:
        return _sse({"type": name, "sequence_number": next(number), **data}, name)

    yield event("response.created", response=started)
    yield event("response.in_progress", response=started)
    for index, item in enumerate(body["output"]):
        place = {"output_index": index, "item_id": item["id"]}
        if item["type"] == "message":
            part = {**place, "content_index": 0}
            empty = {"type": "output_text", "text": "", "annotations": []}
            yield event(
                "response.output_item.added",
                output_index=index,
                item={**item, "status": "in_progress", "content": []},
            )
            yield event("response.content_part.added", **part, part=empty)
            for piece in answer.text_pieces():
                yield event("response.output_text.delta", **part, delta=piece, logprobs=[])
            yield event("response.output_text.done", **part, text=answer.full_text(), logprobs=[])
            yield event("response.content_part.done", **part, part=item["content"][0])
        else:
            custom = item["type"] == "custom_tool_call"
            key = "input" if custom else "arguments"
            name = "response.custom_tool_call_input" if custom else "response.function_call_arguments"
            yield event(
                "response.output_item.added",
                output_index=index,
                item={**item, "status": "in_progress", key: ""},
            )
            for piece in _halves(item[key]):
                yield event(f"{name}.delta", **place, delta=piece)
            yield event(f"{name}.done", **place, **{key: item[key]})
        yield event("response.output_item.done", output_index=index, item=item)
    yield event("response.completed", response=body)


def _messages_usage(answer: Answer) -> dict[str, Any]:
    return {
        "input_tokens": answer.input_tokens - answer.cached_tokens,
        "cache_creation_input_tokens": 0,
        "cache_read_input_tokens": answer.cached_tokens,
        "output_tokens": answer.output_tokens,
    }


def _messages_whole(model: str, answer: Answer) -> dict[str, Any]:
    content: list[dict[str, Any]] = []
    if answer.text_pieces():
        content.append({"type": "text", "text": answer.full_text()})
    if answer.call:
        content.append(
            {
                "type": "tool_use",
                "id": _new_id("toolu"),
                "name": answer.call.name,
                "input": answer.call.arguments,
            }
        )
    return {
        "id": _new_id("msg"),
        "type": "message",
        "role": "assistant",
        "model": model,
        "content": content,
        "stop_reason": "tool_use" if answer.call else "end_turn",
        "stop_sequence": None,
        "usage": _messages_usage(answer),
    }


def _messages_events(model: str, answer: Answer) -> Iterator[bytes]:
    body = _messages_whole(model, answer)

    def event(name: str, **data: Any) -> bytes:
        return _sse({"type": name, **data}, name)

    first_usage = {**body["usage"], "output_tokens": 1}
    yield event("message_start", message={**body, "content": [], "stop_reason": None, "usage": first_usage})
    for index, block in enumerate(body["content"]):
        if block["type"] == "text":
            yield event("content_block_start", index=index, content_block={"type": "text", "text": ""})
            for piece in answer.text_pieces():
                yield event("content_block_delta", index=index, delta={"type": "text_delta", "text": piece})
        else:
            yield event("content_block_start", index=index, content_block={**block, "input": {}})
            for piece in _halves(_compact(block["input"])):
                delta = {"type": "input_json_delta", "partial_json": piece}
                yield event("content_block_delta", index=index, delta=delta)
        yield event("content_block_stop", index=index)
    yield event(
        "message_delta",
        delta={"stop_reason": body["stop_reason"], "stop_sequence": None},
        usage={"output_tokens": answer.output_tokens},
    )
    yield event("message_stop")
