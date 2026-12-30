"""What the scripted model answers.

A script is a list of scenes. The scene whose `when` appears in the person's words plays its turns
in order: one shell command each, then a last text. Which turn comes next follows from the
conversation alone (how many tool results it already holds), so a retried request gets the same answer.
"""

from __future__ import annotations

import json
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .wire import Answer, Request, ToolCall, ToolSpec

#: Names under which coding agents offer their shell, most specific first.
SHELL_TOOLS = (
    "exec_command",
    "shell_command",
    "local_shell",
    "container.exec",
    "bash",
    "shell",
    "execute",
    "exec",
)


class ScriptError(RuntimeError):
    """The script can't go on with this request. The client gets a 500 that says why."""


@dataclass(frozen=True)
class Scene:
    when: str
    #: The person's words must hold this, too. The agents of a swarm are told apart by it.
    also: str = ""
    commands: tuple[str, ...] = ()
    #: (path, content), written after the commands with the harness's own tool for writing a file.
    files: tuple[tuple[str, str], ...] = ()
    #: (tool, arguments), called last: tools that only one agent has, such as the plan of a swarm.
    calls: tuple[tuple[str, dict[str, Any]], ...] = ()
    say: str = "Done."
    #: Streams this many short words in place of `say`, at `words_per_second`.
    stream_words: int = 0
    words_per_second: int = 1000


@dataclass(frozen=True)
class Turn:
    answer: Answer
    scene: Scene | None
    #: 0 streams as fast as the client reads.
    pieces_per_second: int = 0


def load(path: Path) -> tuple[Scene, ...]:
    return tuple(
        Scene(**{**scene, "commands": tuple(scene.get("commands", ()))})
        for scene in json.loads(path.read_text())
    )


def _shell(tools: Sequence[ToolSpec]) -> ToolSpec:
    by_name = {tool.name.lower(): tool for tool in tools}
    for name in SHELL_TOOLS:
        if name in by_name:
            return by_name[name]
    raise ScriptError(f"no shell among the tools of this request: {sorted(by_name)}")


def write_call(tools: Sequence[ToolSpec], path: str, content: str) -> ToolCall:
    """A call of the agent's own tool that writes a whole file."""
    tool = next((tool for tool in tools if tool.name.lower() in ("write", "write_file", "create_file")), None)
    if tool is None:
        raise ScriptError(f"no tool that writes a file among {sorted(tool.name for tool in tools)}")
    properties = tool.schema.get("properties") or {}
    names = {
        next((name for name in choices if name in properties), choices[0]): value
        for choices, value in ((("file_path", "filePath", "path"), path), (("content", "contents"), content))
    }
    return ToolCall(tool.name, names)


def _filler(schema: dict[str, Any]) -> Any:
    if "enum" in schema:
        return schema["enum"][0]
    kind = schema.get("type")
    return {"string": "scripted", "number": 1, "integer": 1, "boolean": False, "array": [], "object": {}}.get(
        kind if isinstance(kind, str) else "string", "scripted"
    )


#: Codex can offer one tool that runs JavaScript, from which its shell is called.
_FROM_JAVASCRIPT = """const command = %s;
const found = await (tools.shell_command
  ? tools.shell_command({ command })
  : tools.exec_command({ cmd: command }));
text(typeof found === "string" ? found : found.output ?? found);"""


def shell_call(tools: Sequence[ToolSpec], command: str) -> ToolCall:
    """A call of the agent's own shell tool, with every argument its schema requires."""
    tool = _shell(tools)
    if tool.takes_text:
        javascript = tool.name == "exec"
        return ToolCall(tool.name, _FROM_JAVASCRIPT % json.dumps(command) if javascript else command)
    properties = tool.schema.get("properties") or {}
    key = next((name for name in ("command", "cmd", "script") if name in properties), None)
    if key is None:
        raise ScriptError(f"the shell tool {tool.name!r} has no argument for a command: {sorted(properties)}")
    arguments = {name: _filler(properties.get(name, {})) for name in tool.schema.get("required", [])}
    arguments[key] = ["bash", "-lc", command] if properties[key].get("type") == "array" else command
    return ToolCall(tool.name, arguments)


_WORDS = (
    "the test now reads each line of the file and keeps only what it needs so the next step can run on "
    "its own with no extra work and the result is the same as before but it takes less time to finish"
).split()


def streamed_words(count: int) -> tuple[str, ...]:
    """Markdown as models write it: paragraphs, lists and code. Every piece is one short word."""
    pieces: list[str] = []
    block = 0
    while len(pieces) < count:
        block += 1
        kind = block % 4
        if kind == 1:
            pieces += ["##", " Step", f" {block}", "\n\n"]
        elif kind == 2:
            pieces += [f" {word}" for word in _WORDS] + [".", "\n\n"]
        elif kind == 3:
            for start in range(0, 24, 6):
                pieces += ["-", *(f" {word}" for word in _WORDS[start : start + 6]), "\n"]
            pieces.append("\n")
        else:
            pieces += ["```", "python", "\n"]
            for line in range(6):
                pieces += ["value", f"_{line}", " =", " load", "(", f"{line}", ")", "\n"]
            pieces += ["```", "\n\n"]
    return tuple(pieces[:count])


def _size(request: Request) -> int:
    """About as many tokens as a real provider would report; only the agent's own display uses it."""
    return sum(len(item.text) for item in request.items) // 4 + len(json.dumps(request.raw_tools)) // 4


#: The end of what Blink Code asks a reviewer, in `crates/engine/src/review.rs`.
REVIEWS = "Check the change against the task."


def play(scenes: Sequence[Scene], request: Request) -> Turn:
    """The answer to this request."""
    size = _size(request)

    def say(text: str) -> Turn:
        return Turn(Answer(text=text, input_tokens=size, output_tokens=max(1, len(text) // 4)), None)

    # Titles, summaries and other side calls come without tools.
    if not request.tools:
        return say("Scripted work")

    # Blink Code lets a fresh agent review what was done. It is told the task, and can't write.
    if any(item.kind == "user" and item.text.rstrip().endswith(REVIEWS) for item in request.items):
        return say("The change does what was asked.\n\nVERDICT: ok")

    last = scene = None
    for index, item in enumerate(request.items):
        if item.kind == "user":
            found = next((one for one in scenes if one.when in item.text and one.also in item.text), None)
            if found:
                last, scene = index, found
    if scene is None or last is None:
        return say("Ready.")

    done = sum(item.kind == "tool_result" for item in request.items[last:])
    if done < len(scene.commands):
        call = shell_call(request.tools, scene.commands[done])
        return Turn(Answer(call=call, input_tokens=size, output_tokens=30), scene)
    if done < len(scene.commands) + len(scene.files):
        call = write_call(request.tools, *scene.files[done - len(scene.commands)])
        return Turn(Answer(call=call, input_tokens=size, output_tokens=30), scene)
    if (at := done - len(scene.commands) - len(scene.files)) < len(scene.calls):
        name, arguments = scene.calls[at]
        if name not in {tool.name for tool in request.tools}:
            raise ScriptError(f"no tool {name} among {sorted(tool.name for tool in request.tools)}")
        return Turn(Answer(call=ToolCall(name, arguments), input_tokens=size, output_tokens=30), scene)
    if scene.stream_words:
        pieces = (*streamed_words(scene.stream_words), f"\n\n{scene.say}")
        answer = Answer(pieces=pieces, input_tokens=size, output_tokens=len(pieces))
        return Turn(answer, scene, scene.words_per_second)
    return Turn(Answer(text=scene.say, input_tokens=size, output_tokens=max(1, len(scene.say) // 4)), scene)
