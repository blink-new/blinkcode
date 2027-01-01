"""What does the program still know of a long session after it made room? 20 sessions, 200 questions.

python -m blinkcode_bench.recall --program path/to/blinkcode     # free, with a scripted model
python -m blinkcode_bench.recall --program … --model deepseek:deepseek-flash \
    --price deepseek-v4.1-flash-1214 --spend --limit 2     # asks a real model

Each session of `sets/recall` is written into a session file of the program. `/compact` makes room with the
program's own code, and then all questions are asked at once, with no tool at hand. A question counts when
one of its regular expressions is found in the answer. Without `--spend` no model is asked: that run says how
many answers the program carries itself, whatever the summary says.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import os
import re
import subprocess
import tempfile
import threading
import time
from collections.abc import Callable, Iterable, Iterator
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

from . import prices

ROOT = Path(__file__).resolve().parents[3]
SETS = ROOT / "bench" / "sets" / "recall"
#: Where the bulk of the results comes from: text like what a tool really gives.
_BULK = {"code": "crates/*/src/**/*.rs", "prose": "docs/*.md", "log": "docs/edge-cases/*.md"}
_KEY = "blnk_ak_" + "TEST" * 13
_ASK = (
    "Answer from what you know of this session, without calling a tool. One line for each question, with "
    "its number, in at most twelve words and in the language of the question. Write `unknown` when you "
    "don't know."
)
#: Tokens of a summary and of ten answers, to say beforehand what a run costs.
_WRITTEN = 2_500


@dataclass(frozen=True)
class Question:
    text: str
    answers: tuple[re.Pattern[str], ...]

    def is_in(self, text: str) -> bool:
        return any(answer.search(text) for answer in self.answers)


@dataclass
class Session:
    name: str
    #: ("person" or "model", words), or ("call", tool, argument, result, failed)
    lines: list[tuple[Any, ...]] = field(default_factory=list)
    questions: list[Question] = field(default_factory=list)

    def words(self) -> str:
        """What was said and what came of the calls, without the bulk."""
        return "\n".join(" ".join(str(part) for part in line[1:-1] if part) for line in self.lines)


def read(text: str) -> list[Session]:
    sessions: list[Session] = []
    for number, line in enumerate(text.splitlines(), 1):
        mark, _, rest = line.partition(" ")
        if not line.strip():
            continue
        if mark == "=":
            sessions.append(Session(rest.strip()))
        elif mark in ("P", "M"):
            sessions[-1].lines.append(("person" if mark == "P" else "model", rest, False))
        elif mark in ("T", "T!"):
            sessions[-1].lines.append(_call(rest, mark == "T!"))
        elif mark == "?":
            asked, *answers = (part.strip() for part in re.split(r"\s\|\s", rest))
            found = tuple(re.compile(answer, re.IGNORECASE) for answer in answers)
            sessions[-1].questions.append(Question(asked, found))
        else:
            raise ValueError(f"line {number} begins with {mark!r}")
    return sessions


def _call(rest: str, failed: bool) -> tuple[Any, ...]:
    call, literal, result = rest.partition(" := ")
    bulk = None if literal else re.search(r" @(\w+) (\d+)$", call)
    if not literal and not bulk:
        raise ValueError(f"no result: {rest}")
    tool, _, argument = (call[: bulk.start()] if bulk else call).partition(" ")
    made = result.replace("\\n", "\n") if literal else (bulk[1], int(bulk[2]))
    return "call", tool, argument, made, failed


def sessions() -> list[Session]:
    return [session for file in sorted(SETS.glob("*.txt")) for session in read(file.read_text("utf-8"))]


def bulk(kind: str, tokens: int, seed: str) -> str:
    """About so many tokens of this repository's own text, the same ones for the same seed."""
    files = sorted(ROOT.glob(_BULK[kind]))
    at = int(hashlib.sha256(seed.encode()).hexdigest(), 16)
    text = ""
    while len(text) < tokens * 4:
        content = files[at % len(files)].read_text("utf-8")
        start = (
            content.rfind("\n", 0, at % max(1, len(content) - tokens * 4)) + 1
            if len(content) > tokens * 4
            else 0
        )
        text += content[start:]
        at += 1
    return text[: tokens * 4]


def messages(session: Session) -> Iterator[dict[str, Any]]:
    """The session as the program keeps it. The first prompt is left out: a real turn has written it."""
    arguments = {"Bash": "command", "Grep": "pattern", "WebFetch": "url"}
    said: list[dict[str, Any]] = []
    for number, line in enumerate(session.lines[1:]):
        if line[0] == "person":
            if said:
                yield {"role": "assistant", "parts": said}
            said = []
            yield {"role": "user", "parts": [{"type": "text", "text": line[1]}]}
        elif line[0] == "model":
            if said:
                yield {"role": "assistant", "parts": said}
            said = [{"type": "text", "text": line[1]}]
        else:
            _, tool, argument, result, failed = line
            text = result if isinstance(result, str) else bulk(*result, seed=f"{session.name} {number}")
            call = {"id": f"call_{number}", "name": tool}
            call["arguments"] = json.dumps({arguments.get(tool, "file_path"): argument}, ensure_ascii=False)
            yield {"role": "assistant", "parts": [*said, {"type": "tool_call", **call}]}
            said = []
            content = [{"type": "text", "text": text or "(no output)"}]
            answer = {"type": "tool_result", "call_id": call["id"], "content": content}
            yield {"role": "tool", "parts": [answer | ({"is_error": True} if failed else {})]}
    if said:
        yield {"role": "assistant", "parts": said}


def append(file: Path, session: Session) -> None:
    events = [json.loads(line) for line in file.read_text("utf-8").splitlines()]
    number = max(event.get("seq", 0) for event in events)
    now = int(time.time() * 1000)
    with file.open("a", encoding="utf-8") as out:
        for message in messages(session):
            number += 1
            event = {"seq": number, "at": now, "type": "message_added", "message": message}
            out.write(json.dumps(event, ensure_ascii=False) + "\n")


class Scripted:
    """A model that says nothing of use, and keeps what it was sent last."""

    def __init__(self, answer: Callable[[str], str] = lambda _: "1. unknown") -> None:
        outer = self
        self.last = ""
        self.answer = answer

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_: Any) -> None: ...

            def do_GET(self) -> None:
                self._send("application/json", b'{"data": []}')

            def do_POST(self) -> None:
                sent = self.rfile.read(int(self.headers["content-length"]))
                # The program packs its requests to Blink, and the real service unpacks them.
                packed = self.headers.get("content-encoding") == "gzip"
                body = json.loads(gzip.decompress(sent) if packed else sent)
                outer.last = "\n".join(_texts(body["messages"]))
                chunks: list[dict[str, Any]] = [
                    {"choices": [{"index": 0, "delta": {"content": outer.answer(outer.last)}}]},
                    {"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]},
                ]
                lines = [f"data: {json.dumps(chunk)}\n\n" for chunk in chunks]
                self._send("text/event-stream", ("".join(lines) + "data: [DONE]\n\n").encode())

            def _send(self, kind: str, body: bytes) -> None:
                self.send_response(200)
                self.send_header("content-type", kind)
                self.send_header("content-length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        self._server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.address = f"http://127.0.0.1:{self._server.server_port}"
        threading.Thread(target=self._server.serve_forever, daemon=True).start()

    def close(self) -> None:
        self._server.shutdown()


def _texts(sent: Iterable[dict[str, Any]]) -> Iterator[str]:
    for message in sent:
        content = message.get("content") or ""
        yield content if isinstance(content, str) else "\n".join(part.get("text", "") for part in content)


@dataclass(frozen=True)
class Model:
    #: As the program names it. `None` asks nobody.
    name: str | None = None
    #: The environment variable with the key.
    key: str | None = None


@dataclass
class Result:
    name: str
    known: list[bool]
    answer: str
    before: int
    after: int
    usd: float


def measure(program: Path, session: Session, model: Model, limit: float) -> Result:
    scripted = Scripted()
    with tempfile.TemporaryDirectory(prefix="recall-") as folder:
        home, project = Path(folder, "home"), Path(folder, "project")
        home.mkdir()
        project.mkdir()
        free = {
            "BLINK_APIS_URL": scripted.address,
            "BLINK_API_KEY": _KEY,
            "BLINKCODE_MODEL": "scripted/model",
        }
        base = {"PATH": os.environ["PATH"], "HOME": str(home), "BLINKCODE_HOME": str(home / "blinkcode")}
        paid = {model.key: os.environ[model.key]} if model.key else {}
        spent = 0.0

        def run(prompt: str, real: bool, *more: str) -> dict[str, Any]:
            nonlocal spent
            env = base | (paid if real and model.name else free)
            if real and model.name:
                more = ("--model", model.name, "--max-budget-usd", f"{limit - spent:.4f}", *more)
            command = [str(program), "-p", prompt, "--output-format", "json", "--tools", "", *more]
            # The scripted model answers at once, so whoever waits longer waits for something else.
            limit_s = 600 if real and model.name else 60
            done = subprocess.run(
                command, cwd=project, env=env, capture_output=True, text=True, timeout=limit_s
            )
            if done.returncode:
                raise RuntimeError(f"{session.name}: {done.stderr.strip() or done.stdout[-500:]}")
            result = json.loads(done.stdout)
            spent += result.get("total_cost_usd") or 0.0
            return result

        started = run(session.lines[0][1], real=False)["session_id"]
        file = next(home.rglob(f"{started}.jsonl"))
        append(file, session)
        run("/compact", True, "--resume", started)
        made = [json.loads(line) for line in file.read_text("utf-8").splitlines() if '"compacted"' in line]
        asked = "\n".join(f"{n}. {question.text}" for n, question in enumerate(session.questions, 1))
        answer = run(f"{_ASK}\n\n{asked}", True, "--resume", started)["result"]
        record = scripted.last.partition(_ASK)[0]
        scripted.close()
        if model.name:
            known = grade(session, answer)
        else:
            known = [question.is_in(record) for question in session.questions]
        sizes = (made[-1]["before_tokens"], made[-1]["after_tokens"]) if made else (0, 0)
        return Result(session.name, known, answer, *sizes, spent)


def grade(session: Session, answer: str) -> list[bool]:
    lines = {int(n): text for n, text in re.findall(r"^\W*(\d+)[.):]\s*(.*)$", answer, re.MULTILINE)}
    return [question.is_in(lines.get(n, "")) for n, question in enumerate(session.questions, 1)]


def tokens(session: Session) -> int:
    sizes = (
        line[3][1] if line[0] == "call" and not isinstance(line[3], str) else 60 for line in session.lines
    )
    return sum(sizes)


def estimate(chosen: list[Session], price: prices.Model) -> float:
    """Dollars at the full price: the summary reads each session once, the questions a tenth of it."""
    read = sum(tokens(session) for session in chosen) * 1.3
    return (read * price.input + len(chosen) * 2 * _WRITTEN * price.output) / 1e6


def main() -> None:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n")[0])
    parser.add_argument("--program", type=Path, required=True)
    parser.add_argument("--only", help="the sessions whose name holds this")
    parser.add_argument("--model", help="as the program names it, such as deepseek:deepseek-flash")
    parser.add_argument("--price", help="its name in prices.toml")
    parser.add_argument("--spend", action="store_true", help="really ask the model")
    parser.add_argument("--limit", type=float, default=2.0, help="dollars for all of it")
    parser.add_argument("--out", type=Path, help="write the answers here")
    options = parser.parse_args()
    chosen = [session for session in sessions() if (options.only or "") in session.name]
    model = Model()
    if options.model:
        if not options.price:
            parser.error("a real model needs --price")
        price = prices.model(options.price)
        if options.spend:
            model = Model(options.model, price.provider.key_variable)
        expected = estimate(chosen, price)
        print(f"About ${expected:.2f} at the full price, at most ${options.limit:.2f}.")
        if options.spend and expected > options.limit:
            parser.error("that is more than the limit")
    results: list[Result] = []
    for session in chosen:
        left = options.limit - sum(result.usd for result in results)
        if model.name and left <= 0:
            print("The limit is reached.")
            break
        result = measure(options.program.resolve(), session, model, left)
        results.append(result)
        missed = [str(n) for n, known in enumerate(result.known, 1) if not known]
        sizes = f"{result.before:>7} → {result.after:<6} ${result.usd:.3f}"
        print(f"{sum(result.known):3} of {len(result.known)}  {result.name:22} {sizes}", end="")
        print(f"  missed {', '.join(missed)}" if missed else "")
    known, asked = sum(sum(result.known) for result in results), sum(len(result.known) for result in results)
    what = "answered" if model.name else "in the record without any summary"
    print(f"{known} of {asked} {what}, ${sum(result.usd for result in results):.2f}")
    if options.out:
        lines = [json.dumps(vars(result), ensure_ascii=False) for result in results]
        options.out.write_text("\n".join(lines) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
