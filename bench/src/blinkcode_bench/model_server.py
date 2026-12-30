"""A model server that costs nothing: it plays a script in all three formats and records what it was asked.

python -m blinkcode_bench.model_server --script scenes.json --log requests.jsonl --listen 0.0.0.0:8400
"""

from __future__ import annotations

import argparse
import asyncio
import contextlib
import json
import time
from collections.abc import Iterable, Sequence
from pathlib import Path
from typing import Any

from aiohttp import web

from . import wire
from .script import Scene, ScriptError, Turn, load, play

_HIDDEN = {"authorization", "x-api-key", "cookie", "proxy-authorization"}
#: Real servers flush a few tokens at a time.
_FLUSH_EVERY = 0.01


class ModelServer:
    def __init__(self, scenes: Sequence[Scene], log: Path | None = None):
        self.scenes = tuple(scenes)
        self.log = log
        self.records: list[dict[str, Any]] = []
        self._runner: web.AppRunner | None = None
        self.port = 0

    async def start(self, host: str = "127.0.0.1", port: int = 0) -> None:
        app = web.Application(client_max_size=256 * 1024 * 1024)
        app.router.add_get("/_bench/state", self._state)
        app.router.add_route("*", "/{path:.*}", self._handle)
        self._runner = web.AppRunner(app, access_log=None)
        await self._runner.setup()
        site = web.TCPSite(self._runner, host, port)
        await site.start()
        self.port = self._runner.addresses[0][1]

    async def stop(self) -> None:
        if self._runner:
            await self._runner.cleanup()

    def forget(self) -> None:
        """Start a fresh record, for the next run against the same server."""
        self.records = []

    def _record(self, request: web.Request, body: Any) -> dict[str, Any]:
        record = {
            "at": time.monotonic(),
            "method": request.method,
            "path": request.path_qs,
            "headers": {k: "hidden" if k.lower() in _HIDDEN else v for k, v in request.headers.items()},
            "body": body,
            "answered_at": None,
        }
        self.records.append(record)
        return record

    def _finish(self, record: dict[str, Any], **more: Any) -> None:
        record.update(answered_at=time.monotonic(), **more)
        if self.log:
            with self.log.open("a", encoding="utf-8") as file:
                file.write(json.dumps(record, ensure_ascii=False) + "\n")

    async def _state(self, _: web.Request) -> web.Response:
        """What a probe needs to know: which scene is at which turn, without the texts."""
        turns = [
            {key: record.get(key) for key in ("scene", "last", "streaming", "answered_at")}
            for record in self.records
            if record.get("scene")
        ]
        return web.json_response({"now": time.monotonic(), "turns": turns})

    async def _handle(self, request: web.Request) -> web.StreamResponse:
        raw = await request.read()
        try:
            body = json.loads(raw) if raw else None
        except ValueError:
            body = {"not_json": len(raw)}
        record = self._record(request, body)
        form = wire.format_of(request.path) if request.method == "POST" else None
        if request.path.endswith("/count_tokens"):
            self._finish(record, status=200)
            return web.json_response({"input_tokens": len(raw) // 4})
        if form is None or not isinstance(body, dict) or "model" not in body:
            return self._other(request, record)
        asked = wire.read(form, body)
        try:
            turn = play(self.scenes, asked)
        except ScriptError as error:
            self._finish(record, status=500, error=str(error))
            # As a mistake of the request: after a 500 a harness would ask the same thing again, for minutes.
            return web.json_response({"error": {"type": "script_error", "message": str(error)}}, status=400)
        record["format"] = form
        if turn.scene:
            record["scene"] = turn.scene.when
            record["last"] = turn.answer.call is None
        if not asked.stream:
            self._finish(record, status=200)
            return web.json_response(wire.whole(form, asked.model, turn.answer))
        return await self._stream(request, record, wire.events(form, asked.model, turn.answer), turn)

    def _other(self, request: web.Request, record: dict[str, Any]) -> web.Response:
        if request.method == "GET" and request.path.rstrip("/").endswith("/models"):
            self._finish(record, status=200)
            return web.json_response({"object": "list", "data": []})
        status = 200 if request.method == "HEAD" else 404
        self._finish(record, status=status)
        return web.Response(status=status)

    async def _stream(
        self, request: web.Request, record: dict[str, Any], events: Iterable[bytes], turn: Turn
    ) -> web.StreamResponse:
        response = web.StreamResponse(
            headers={"content-type": "text/event-stream", "cache-control": "no-cache"}
        )
        await response.prepare(request)
        record["streaming"] = time.monotonic()
        try:
            if turn.pieces_per_second:
                await _pace(response, events, turn.pieces_per_second)
            else:
                for event in events:
                    await response.write(event)
            await response.write_eof()
        except (ConnectionError, asyncio.CancelledError) as error:
            # A client that hangs up is a fact to record, and nothing more.
            self._finish(record, status=200, error=f"client left: {type(error).__name__}")
            raise
        self._finish(record, status=200)
        return response


async def _pace(response: web.StreamResponse, events: Iterable[bytes], per_second: int) -> None:
    """Holds the rate over the whole stream: a late flush is made up by the next one."""
    started = time.monotonic()
    waiting: list[bytes] = []
    for number, event in enumerate(events, 1):
        waiting.append(event)
        ahead = started + number / per_second - time.monotonic()
        if ahead >= _FLUSH_EVERY:
            await response.write(b"".join(waiting))
            waiting.clear()
            await asyncio.sleep(ahead)
    await response.write(b"".join(waiting))


async def _serve(options: argparse.Namespace) -> None:
    host, port = options.listen.rsplit(":", 1)
    server = ModelServer(load(options.script), options.log)
    await server.start(host, int(port))
    print(f"scripted model on http://{host}:{server.port}", flush=True)
    await asyncio.Event().wait()


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--script", type=Path, required=True, help="JSON list of scenes")
    parser.add_argument("--log", type=Path, help="write every request here, one JSON object a line")
    parser.add_argument("--listen", default="127.0.0.1:8400")
    with contextlib.suppress(KeyboardInterrupt):
        asyncio.run(_serve(parser.parse_args()))


if __name__ == "__main__":
    main()
