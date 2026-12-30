"""A small OpenAI-compatible forwarding proxy with one metering path.

The proxy is intentionally outside the harness process. Every arm must use its
URL, so request usage, response usage, and provider spend are recorded alike.
"""
from __future__ import annotations

import argparse
import json
import time
from urllib.parse import parse_qs, urlparse, urlunparse
import urllib.error
import urllib.request
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any


def _tokens(value: Any) -> int:
    if isinstance(value, int):
        return value
    if isinstance(value, float):
        return int(value)
    return 0


def _estimate(text: str) -> int:
    return max(1, (len(text.encode("utf-8")) + 3) // 4)


class Meter:
    def __init__(self, path: str | Path, input_price: float, cached_price: float, output_price: float):
        self.path = Path(path)
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.input_price = input_price
        self.cached_price = cached_price
        self.output_price = output_price

    def record(self, row: dict[str, Any]) -> None:
        input_tokens = _tokens(row.get("input_tokens"))
        output_tokens = _tokens(row.get("output_tokens"))
        cached_tokens = _tokens(row.get("cached_input_tokens"))
        billable_input = max(0, input_tokens - cached_tokens)
        cost = (billable_input * self.input_price + cached_tokens * self.cached_price + output_tokens * self.output_price) / 1_000_000
        row.update({"cost_usd": cost, "recorded_at": time.time()})
        with self.path.open("a", encoding="utf-8") as handle:
            handle.write(json.dumps(row, sort_keys=True) + "\n")


class ProxyHandler(BaseHTTPRequestHandler):
    server_version = "blinkcode-meter/1"

    def do_POST(self) -> None:  # noqa: N802
        proxy = self.server  # type: ignore[assignment]
        length = int(self.headers.get("content-length", "0"))
        body = self.rfile.read(length)
        request_id = uuid.uuid4().hex
        try:
            payload = json.loads(body)
        except json.JSONDecodeError:
            self.send_error(400, "request body is not JSON")
            return
        text = json.dumps(payload.get("messages", payload), ensure_ascii=False)
        query = parse_qs(urlparse(self.path).query)
        arm = self.headers.get("x-benchmark-arm") or (query.get("arm", ["unknown"])[0])
        if proxy.expected_model and payload.get("model") != proxy.expected_model:
            self.send_error(400, "model does not match the registered run")
            return
        if proxy.expected_effort and payload.get("effort") not in {None, proxy.expected_effort}:
            self.send_error(400, "effort does not match the registered run")
            return
        parsed_path = urlparse(self.path)
        upstream = urlparse(proxy.upstream)
        request_path = parsed_path.path or "/"
        upstream_path = upstream.path.rstrip("/")
        if upstream_path and not (request_path == upstream_path or request_path.startswith(upstream_path + "/")):
            request_path = upstream_path + request_path
        target = urlunparse((upstream.scheme, upstream.netloc, request_path, "", parsed_path.query, ""))
        request = urllib.request.Request(target, data=body, method="POST", headers={
            key: value for key, value in self.headers.items() if key.lower() in {"authorization", "content-type", "accept"}
        })
        started = time.monotonic()
        streamed = False
        try:
            with urllib.request.urlopen(request, timeout=proxy.timeout) as response:
                status = response.status
                content_type = response.headers.get("content-type", "application/json")
                self.send_response(status)
                self.send_header("content-type", content_type)
                if response.headers.get("content-length"):
                    self.send_header("content-length", response.headers["content-length"])
                self.end_headers()
                chunks: list[bytes] = []
                while True:
                    chunk = response.read(16_384)
                    if not chunk:
                        break
                    chunks.append(chunk)
                    self.wfile.write(chunk)
                    self.wfile.flush()
                data = b"".join(chunks)
                streamed = True
        except urllib.error.HTTPError as error:
            data = error.read()
            status = error.code
            content_type = error.headers.get("content-type", "application/json")
        except (urllib.error.URLError, TimeoutError) as error:
            proxy.meter.record({"request_id": request_id, "arm": arm, "model": payload.get("model"), "effort": payload.get("effort"), "status": "infrastructure_failure", "error": str(error), "input_tokens": _estimate(text), "output_tokens": 0})
            self.send_error(502, "upstream provider failed")
            return
        usage: dict[str, Any] = {}
        try:
            parsed = json.loads(data)
            usage = parsed.get("usage", {}) if isinstance(parsed, dict) else {}
        except json.JSONDecodeError:
            # OpenAI-compatible stream usage is sent in a final data event.
            for raw_line in data.decode("utf-8", errors="replace").splitlines():
                if not raw_line.startswith("data:"):
                    continue
                try:
                    event = json.loads(raw_line[5:].lstrip())
                except json.JSONDecodeError:
                    continue
                if isinstance(event, dict) and isinstance(event.get("usage"), dict):
                    usage.update(event["usage"])
        proxy.meter.record({
            "request_id": request_id,
            "arm": arm,
            "model": payload.get("model"),
            "effort": payload.get("effort"),
            "status": status,
            "latency_ms": round((time.monotonic() - started) * 1000, 3),
            "input_tokens": _tokens(usage.get("prompt_tokens")) or _estimate(text),
            "cached_input_tokens": _tokens(usage.get("prompt_tokens_details", {}).get("cached_tokens")) if isinstance(usage.get("prompt_tokens_details"), dict) else 0,
            "output_tokens": _tokens(usage.get("completion_tokens")),
        })
        if not streamed:
            self.send_response(status)
            self.send_header("content-type", content_type)
            self.send_header("content-length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    def log_message(self, fmt: str, *args: Any) -> None:
        return


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--listen", default="127.0.0.1:8787")
    parser.add_argument("--upstream", required=True)
    parser.add_argument("--meter", required=True)
    parser.add_argument("--input-price", type=float, default=0.25)
    parser.add_argument("--cached-price", type=float, default=0.005)
    parser.add_argument("--output-price", type=float, default=1.0)
    parser.add_argument("--timeout", type=float, default=3600)
    parser.add_argument("--model")
    parser.add_argument("--effort")
    args = parser.parse_args()
    host, port = args.listen.rsplit(":", 1)
    server = ThreadingHTTPServer((host, int(port)), ProxyHandler)
    server.upstream = args.upstream
    server.timeout = args.timeout
    server.meter = Meter(args.meter, args.input_price, args.cached_price, args.output_price)
    server.expected_model = args.model
    server.expected_effort = args.effort
    print(f"metering proxy listening on http://{args.listen}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        return 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
