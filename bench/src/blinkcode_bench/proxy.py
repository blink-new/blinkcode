"""The only way from a harness to a model: it counts, holds every arm to the same terms, and stops at a limit.

    DEEPSEEK_API_KEY=... python -m blinkcode_bench.proxy --model deepseek-v4.1-flash-1214 --effort high \\
        --limit 50 --log calls.jsonl --listen 172.17.0.1:8500

It runs outside the containers. The real key is only here; a harness gets a token that is worth nothing
elsewhere and names the trial it belongs to. The answers themselves pass through as they are.
"""

from __future__ import annotations

import argparse
import asyncio
import contextlib
import dataclasses
import json
import os
import secrets
import time
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import aiohttp
from aiohttp import web

from . import prices, tokens, wire
from .prices import Model, Tokens
from .usage import StreamReader, from_block

#: What could make a call dearer than its longest answer, or let it live on at the provider.
_NOT_PASSED_ON = ("n", "best_of", "service_tier", "speed", "background")

#: Tools a provider runs on its own side, such as a web search. They would reach the open internet, where
#: the tasks and their answers are, from a container that has none.
_CLIENT_TOOLS = {"function", "custom", "local_shell", "shell", "apply_patch", "namespace", None}


class LimitReached(Exception):
    pass


@dataclass(frozen=True)
class Served:
    """A model, and the terms that every call to it gets."""

    model: Model
    effort: str
    #: Of the model's own provider. It is sent nowhere else.
    key: str = dataclasses.field(repr=False)

    def __post_init__(self) -> None:
        provider = self.model.provider
        if self.effort not in provider.efforts:
            raise ValueError(f"{provider.name} takes the efforts {', '.join(provider.efforts)}")
        if not self.key:
            raise ValueError(f"the key of {provider.name} is empty; set {provider.key_variable}")

    def longest_answer(self, asked: wire.Request) -> int:
        return min(asked.max_output_tokens or self.model.max_output_tokens, self.model.max_output_tokens)


@dataclass
class Trial:
    """One attempt of one arm at one task."""

    key: str
    arm: str
    #: Dollars this trial may use; crossing it is the agent's own doing.
    limit: float
    #: The models it may call.
    models: tuple[Served, ...]
    spent: float = 0.0


class Purse:
    """Never lets the calls under way cost more than what is left, even if all give their longest answer."""

    def __init__(self, limit: float, spent: float = 0.0):
        self.limit = limit
        self.spent = spent
        self.promised = 0.0

    def promise(self, most: float) -> None:
        if self.spent + self.promised + most > self.limit:
            raise LimitReached(
                f"${self.spent:.2f} of ${self.limit:.2f} is spent and ${self.promised:.2f} promised to calls "
                f"under way; this call could cost ${most:.2f}"
            )
        self.promised += most

    def settle(self, most: float, cost: float) -> None:
        self.promised -= most
        self.spent += cost


def read_log(log: Path) -> list[dict[str, Any]]:
    """Every call of earlier runs with this log, so that a restart goes on counting where it stopped."""
    if not log.exists():
        return []
    calls = []
    for number, line in enumerate(log.read_text(encoding="utf-8").splitlines(), 1):
        try:
            call = json.loads(line)
            float(call["cost_usd"])
        except (ValueError, KeyError) as error:
            raise RuntimeError(
                f"{log}:{number} can't be read, so what was spent is unknown: {error}"
            ) from error
        calls.append(call)
    return calls


class Proxy:
    def __init__(
        self,
        model: Model,
        effort: str,
        key: str,
        limit: float,
        log: Path,
        timeout: float = 600,
        more: Sequence[Served] = (),
    ):
        """`more` are models that a trial can use too, when it is admitted with them."""
        served = (Served(model, effort, key), *more)
        self.model = model
        self.served = {one.model.name: one for one in served}
        names = [name for one in served for name in {one.model.name, one.model.upstream_model}]
        if len(names) != len(set(names)):
            # A call couldn't be told apart, and its price would be a guess.
            raise ValueError(f"two models share a name: {', '.join(sorted(names))}")
        self.log = log
        self._calls: dict[str, list[dict[str, Any]]] = {}
        for call in read_log(log):
            self._calls.setdefault(call["trial"], []).append(call)
        self.purse = Purse(limit, sum(call["cost_usd"] for calls in self._calls.values() for call in calls))
        self.trials: dict[str, Trial] = {}
        self.port = 0
        self._timeout = timeout
        self._http: aiohttp.ClientSession | None = None
        self._runner: web.AppRunner | None = None

    def admit(self, key: str, arm: str, limit: float, models: Sequence[str] = ()) -> str:
        """Makes the token with which this trial's harness may call its models: the first, or those named."""
        token = f"bench-{secrets.token_urlsafe(24)}"
        chosen = tuple(self.served[name] for name in models or (self.model.name,))
        self.trials[token] = Trial(key, arm, limit, chosen)
        return token

    def dismiss(self, token: str) -> None:
        """After its trial a token opens nothing, so a process left behind can't spend."""
        self.trials.pop(token, None)

    def calls(self, trial: str) -> list[dict[str, Any]]:
        """Everything this trial asked of the model, in the order it ended."""
        return self._calls.get(trial, [])

    async def start(self, host: str = "127.0.0.1", port: int = 0) -> None:
        self.log.parent.mkdir(parents=True, exist_ok=True)
        limits = aiohttp.ClientTimeout(total=None, sock_connect=30, sock_read=self._timeout)
        self._http = aiohttp.ClientSession(
            timeout=limits, connector=aiohttp.TCPConnector(limit=0), auto_decompress=True
        )
        app = web.Application(client_max_size=512 * 1024 * 1024)
        app.router.add_route("*", "/{path:.*}", self._handle)
        self._runner = web.AppRunner(app, access_log=None)
        await self._runner.setup()
        await web.TCPSite(self._runner, host, port).start()
        self.port = self._runner.addresses[0][1]

    async def stop(self) -> None:
        if self._runner:
            await self._runner.cleanup()
        if self._http:
            await self._http.close()

    async def _handle(self, request: web.Request) -> web.StreamResponse:
        form = wire.format_of(request.path) if request.method == "POST" else None
        trial = self.trials.get(_token(request))
        if trial is None:
            return _refuse(form, 401, "This address needs the token of a running trial.")
        if form is None:
            return self._not_a_call(request, trial)
        raw = await request.read()
        try:
            body = json.loads(raw)
            asked = wire.read(form, body)
        except (ValueError, AttributeError, TypeError) as error:
            self._write(trial, form, 400, note=f"the harness sent a request that can't be read: {error}")
            return _refuse(form, 400, "The request can't be read as JSON of this format.")
        served = next((one for one in trial.models if asked.model in _names(one.model)), None)
        if served is None:
            self._write(trial, form, 400, asked=asked, note=f"asked for another model: {asked.model}")
            allowed = " or ".join(one.model.name for one in trial.models)
            return _refuse(form, 400, f"Only {allowed} may be used here, not {asked.model}.")
        address = served.model.provider.addresses.get(form)
        if address is None:
            note = "the provider doesn't speak this format"
            self._write(trial, form, 501, served, asked=asked, note=note)
            return _refuse(form, 501, f"{served.model.provider.name} doesn't speak the {form} format.")
        return await self._forward(request, trial, form, served, address, body, asked, len(raw))

    def _not_a_call(self, request: web.Request, trial: Trial) -> web.Response:
        if request.method == "GET" and request.path.rstrip("/").endswith("/models"):
            listed = [
                {"id": one.model.name, "object": "model", "pricing": one.model.pricing()}
                for one in trial.models
            ]
            return web.json_response({"object": "list", "data": listed})
        return web.Response(status=404 if request.method != "HEAD" else 200)

    async def _forward(
        self,
        request: web.Request,
        trial: Trial,
        form: wire.Format,
        served: Served,
        address: str,
        body: dict[str, Any],
        asked: wire.Request,
        size: int,
    ) -> web.StreamResponse:
        usage_wanted = bool((body.get("stream_options") or {}).get("include_usage"))
        removed = self._same_terms(form, served, body)
        # No token is shorter than a byte, so a request can't cost more than this.
        most = served.model.dollars(Tokens(input=size, output=served.longest_answer(asked)))
        try:
            if trial.spent >= trial.limit:
                raise LimitReached(f"this trial has used its ${trial.limit:.2f}")
            self.purse.promise(most)
        except LimitReached as reason:
            whose = "trial_limit" if trial.spent >= trial.limit else "run_limit"
            self._write(trial, form, 402, served, asked=asked, note=str(reason), stopped=whose)
            return _refuse(form, 402, "The spending limit of this run is reached.")
        call = _Call(self, trial, form, served, asked, removed)
        try:
            return await call.run(request, address, body, usage_wanted)
        finally:
            self.purse.settle(most, call.cost)
            trial.spent += call.cost

    def _same_terms(self, form: wire.Format, served: Served, body: dict[str, Any]) -> list[str]:
        """The same effort and tools for every arm with this model, whatever it wrote. Returns what was
        removed."""
        body["model"] = served.model.upstream_model
        for name in _NOT_PASSED_ON:
            body.pop(name, None)
        if form == "chat":
            body.pop("reasoning", None)
            body["reasoning_effort"] = served.effort
            body["thinking"] = {"type": "enabled"}
            if body.get("stream"):
                body["stream_options"] = {**(body.get("stream_options") or {}), "include_usage": True}
        elif form == "responses":
            body["reasoning"] = {**(body.get("reasoning") or {}), "effort": served.effort}
        else:
            body["thinking"] = {"type": "enabled"}
            body["output_config"] = {**(body.get("output_config") or {}), "effort": served.effort}
        given = body.get("tools") or []
        kept = [tool for tool in given if tool.get("type") in _CLIENT_TOOLS]
        if len(kept) == len(given):
            return []
        body["tools"] = kept
        if not kept:
            del body["tools"]
            body.pop("tool_choice", None)
        return [str(tool.get("type")) for tool in given if tool not in kept]

    @staticmethod
    def headers(form: wire.Format, served: Served, request: web.Request) -> dict[str, str]:
        passed = {
            name: value
            for name, value in request.headers.items()
            if name.lower() in ("accept", "anthropic-version", "anthropic-beta", "openai-beta")
        }
        messages = form == "messages"
        key = {"x-api-key": served.key} if messages else {"authorization": f"Bearer {served.key}"}
        return {**passed, **key, "content-type": "application/json", "accept-encoding": "identity"}

    def without_key(self, data: bytes) -> bytes:
        """Some providers repeat the key in an error."""
        for served in self.served.values():
            data = data.replace(served.key.encode(), b"***")
        return data

    def _write(
        self,
        trial: Trial,
        form: wire.Format,
        status: int,
        served: Served | None = None,
        asked: wire.Request | None = None,
        used: Tokens = Tokens(),  # noqa: B008
        **more: Any,
    ) -> None:
        # A request that names no model of the trial costs nothing, and is written down under its first.
        served = served or trial.models[0]
        line = {
            "at": time.time(),
            "trial": trial.key,
            "arm": trial.arm,
            "format": form,
            "model": served.model.name,
            "provider": served.model.provider.name,
            "effort": served.effort,
            "asked_effort": asked.effort if asked else None,
            "status": status,
            **{f"{name}_tokens": count for name, count in dataclasses.asdict(used).items()},
            "cost_usd": served.model.dollars(used),
            **more,
        }
        self._calls.setdefault(trial.key, []).append(line)
        with self.log.open("a", encoding="utf-8") as file:
            file.write(json.dumps(line) + "\n")
            file.flush()
            os.fsync(file.fileno())


class _Call:
    """One request on its way to the provider and back."""

    def __init__(
        self,
        proxy: Proxy,
        trial: Trial,
        form: wire.Format,
        served: Served,
        asked: wire.Request,
        removed: list[str],
    ):
        self.proxy = proxy
        self.trial = trial
        self.form = form
        self.served = served
        self.asked = asked
        self.removed = removed
        self.cost = 0.0
        self.started = time.monotonic()
        self.first_byte: float | None = None

    async def run(
        self, request: web.Request, address: str, body: dict[str, Any], usage_wanted: bool
    ) -> web.StreamResponse:
        assert self.proxy._http is not None
        headers = self.proxy.headers(self.form, self.served, request)
        try:
            async with self.proxy._http.post(address, json=body, headers=headers) as upstream:
                self.first_byte = time.monotonic()
                streamed = "text/event-stream" in upstream.headers.get("content-type", "")
                if upstream.status >= 400 or not streamed:
                    return await self._whole(upstream)
                return await self._stream(request, upstream, usage_wanted)
        except (aiohttp.ClientError, TimeoutError) as error:
            await self._done(502, None, provider_error=f"{type(error).__name__}: {error}"[:500])
            return _refuse(self.form, 502, "The provider could not be reached.")

    async def _whole(self, upstream: aiohttp.ClientResponse) -> web.Response:
        data = self.proxy.without_key(await upstream.read())
        used, note = None, {}
        with contextlib.suppress(ValueError, AttributeError):
            answer = json.loads(data)
            note["served_model"] = answer.get("model")
            if usage := answer.get("usage"):
                used = from_block(self.form, usage)
        if upstream.status >= 400:
            note = {_whose(upstream.status): _short(data)}
            if upstream.status in (401, 402, 403):
                # Our key, not a passing trouble: every further trial would fail the same way.
                note["stopped"] = "provider_refused"
            await self._done(upstream.status, used or Tokens(), **note)
        else:
            await self._done(upstream.status, used, answer=data.decode(errors="replace"), **note)
        kept = {
            name: upstream.headers[name]
            for name in ("content-type", "retry-after")
            if name in upstream.headers
        }
        return web.Response(status=upstream.status, body=data, headers=kept)

    async def _stream(
        self, request: web.Request, upstream: aiohttp.ClientResponse, usage_wanted: bool
    ) -> web.StreamResponse:
        reader = StreamReader(self.form)
        response = web.StreamResponse(
            status=upstream.status, headers={"content-type": "text/event-stream", "cache-control": "no-cache"}
        )
        hide_usage = self.form == "chat" and not usage_wanted
        note: dict[str, Any] = {}
        try:
            # In here too the harness can have hung up already, which is no failure of the provider.
            await response.prepare(request)
            async for event in _events(upstream.content):
                reader.feed(event)
                if not (hide_usage and _only_usage(event)):
                    await response.write(event)
            if not reader.finished and not reader.error:
                note["provider_error"] = "the stream ended before the answer did"
        except (aiohttp.ClientError, TimeoutError) as error:
            if isinstance(error, aiohttp.ClientConnectionResetError):
                note["harness_left"] = True
            else:
                note["provider_error"] = f"{type(error).__name__}: {error}"[:500]
        except (ConnectionError, asyncio.CancelledError) as error:
            await self._done(upstream.status, reader.used, answer="".join(reader.text), harness_left=True)
            if isinstance(error, asyncio.CancelledError):
                raise
            return response
        if reader.error:
            note["provider_error"] = reader.error
        await self._done(
            upstream.status, reader.used, answer="".join(reader.text), served_model=reader.model, **note
        )
        if "provider_error" in note and not reader.error and request.transport:
            # The harness must see a cut stream as a cut stream, not as a clean end.
            request.transport.abort()
            return response
        with contextlib.suppress(ConnectionError, aiohttp.ClientError):
            await response.write_eof()
        return response

    async def _done(self, status: int, used: Tokens | None, answer: str = "", **note: Any) -> None:
        """Writes the call down. Without the provider's own count we count ourselves, and say so."""
        counted_by = "provider"
        if used is None or (used.input == 0 and used.output == 0 and status < 400):
            counted_by = "us"
            # Slow for a long conversation, so it must not hold up the other trials.
            sent = await asyncio.to_thread(tokens.count_request, self.asked) if status < 400 else 0
            used = Tokens(input=sent, output=await asyncio.to_thread(tokens.count, answer))
        self.cost = self.served.model.dollars(used)
        now = time.monotonic()
        self.proxy._write(
            self.trial,
            self.form,
            status,
            self.served,
            self.asked,
            used,
            counted_by=counted_by,
            first_byte_seconds=round(self.first_byte - self.started, 3) if self.first_byte else None,
            seconds=round(now - self.started, 3),
            **({"removed_tools": self.removed} if self.removed else {}),
            **note,
        )


async def _events(content: aiohttp.StreamReader):
    """Whole events, so that one can be left out. What follows the last empty line is passed on too."""
    waiting = b""
    async for data in content.iter_any():
        waiting += data
        while (end := _end_of_event(waiting)) >= 0:
            yield waiting[:end]
            waiting = waiting[end:]
    if waiting:
        yield waiting


def _end_of_event(data: bytes) -> int:
    ends = [at + len(mark) for mark in (b"\n\n", b"\r\n\r\n") if (at := data.find(mark)) >= 0]
    return min(ends, default=-1)


def _only_usage(event: bytes) -> bool:
    """The extra piece that was asked for by us and not by the harness."""
    if not event.startswith(b"data: {"):
        return False
    with contextlib.suppress(ValueError):
        found = json.loads(event[6:])
        return bool(found.get("usage")) and found.get("choices") == []
    return False


def _names(model: Model) -> tuple[str, str]:
    return model.name, model.upstream_model


def _token(request: web.Request) -> str:
    given = request.headers.get("authorization", "")
    return given.removeprefix("Bearer ").strip() if given else request.headers.get("x-api-key", "")


def _whose(status: int) -> str:
    """A request the provider finds wrong is the harness's doing; anything else is the provider's."""
    return "harness_error" if status in (400, 404, 405, 413, 415, 422) else "provider_error"


def _short(data: bytes) -> str:
    return data[:500].decode(errors="replace")


def _refuse(form: wire.Format | None, status: int, message: str) -> web.Response:
    error: dict[str, Any] = {"type": "bench_proxy", "message": message}
    if form == "messages":
        return web.json_response({"type": "error", "error": error}, status=status)
    return web.json_response({"error": error}, status=status)


async def _serve(options: argparse.Namespace) -> None:
    chosen = prices.model(options.model)
    key = os.environ.pop(chosen.provider.key_variable, "")
    proxy = Proxy(chosen, options.effort, key, options.limit, options.log)
    host, port = options.listen.rsplit(":", 1)
    await proxy.start(host, int(port))
    token = proxy.admit("by-hand", options.arm, options.limit)
    print(f"http://{host}:{proxy.port} with the token {token}, up to ${options.limit:.2f}", flush=True)
    await asyncio.Event().wait()


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--model", required=True)
    parser.add_argument("--effort", required=True)
    parser.add_argument("--limit", type=float, required=True, help="dollars")
    parser.add_argument("--log", type=Path, required=True)
    parser.add_argument("--arm", default="by-hand")
    parser.add_argument("--listen", default="127.0.0.1:8500")
    with contextlib.suppress(KeyboardInterrupt):
        asyncio.run(_serve(parser.parse_args()))


if __name__ == "__main__":
    main()
