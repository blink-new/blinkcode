"""The scripted server, read by the vendors' own client libraries: they decide whether the format is right."""

from __future__ import annotations

import asyncio
import time
from pathlib import Path

import aiohttp
import anthropic
import openai
import pytest

from blinkcode_bench.model_server import ModelServer
from blinkcode_bench.script import REVIEWS, Scene, streamed_words

SCENES = [
    Scene(when="two files", commands=("cat a.txt", "cat b.txt"), say="Both read."),
    Scene(when="talk", stream_words=1500, words_per_second=1000, say="THE-END"),
]
SCHEMA = {
    "type": "object",
    "properties": {"command": {"type": "string"}, "description": {"type": "string"}},
    "required": ["command", "description"],
}


@pytest.fixture
def served():
    """Runs an async test body against a fresh server."""

    def run(body):
        async def main():
            server = ModelServer(SCENES)
            await server.start()
            try:
                return await body(server, f"http://127.0.0.1:{server.port}")
            finally:
                await server.stop()

        return asyncio.run(main())

    return run


def test_chat_completions_play_the_scene(served):
    async def body(server, url):
        client = openai.AsyncOpenAI(base_url=f"{url}/v1", api_key="k", max_retries=0)
        # The library only collects the pieces of a call for a strict tool.
        strict = {"name": "bash", "strict": True, "parameters": SCHEMA}
        tools = [{"type": "function", "function": strict}]
        messages = [{"role": "system", "content": "be good"}, {"role": "user", "content": "read two files"}]
        commands = []
        while True:
            stream = client.chat.completions.stream(model="m", messages=messages, tools=tools)
            async with stream as events:
                done = (await events.get_final_completion()).choices[0]
            if done.finish_reason == "stop":
                return commands, done.message.content
            call = done.message.tool_calls[0]
            commands.append(call.function.arguments)
            messages.append(done.message.model_dump(exclude_none=True, include={"role", "tool_calls"}))
            messages.append({"role": "tool", "tool_call_id": call.id, "content": "text"})

    commands, last = served(body)
    assert ["cat a.txt" in commands[0], "cat b.txt" in commands[1], len(commands)] == [True, True, 2]
    assert last == "Both read."


def test_messages_play_the_scene(served):
    async def body(server, url):
        client = anthropic.AsyncAnthropic(base_url=url, api_key="k", max_retries=0)
        tools = [{"name": "Bash", "input_schema": SCHEMA}]
        messages = [{"role": "user", "content": [{"type": "text", "text": "read two files"}]}]
        commands = []
        while True:
            stream = client.messages.stream(model="m", max_tokens=99, messages=messages, tools=tools)
            async with stream as events:
                done = await events.get_final_message()
            if done.stop_reason == "end_turn":
                return commands, done.content[0].text
            call = done.content[0]
            commands.append(call.input)
            messages.append(
                {"role": "assistant", "content": [call.model_dump(include={"type", "id", "name", "input"})]}
            )
            result = {"type": "tool_result", "tool_use_id": call.id, "content": "text"}
            messages.append({"role": "user", "content": [result]})

    commands, last = served(body)
    assert [c["command"] for c in commands] == ["cat a.txt", "cat b.txt"]
    assert all(c["description"] for c in commands), "a required argument is filled in"
    assert last == "Both read."


def test_the_reviewer_of_a_change_is_played_too(served):
    """It is told the task in the same words, and would do the whole scene again without a tool to write."""

    async def body(server, url):
        client = anthropic.AsyncAnthropic(base_url=url, api_key="k", max_retries=0)
        asked = f"<task>\nread two files\n</task>\n\n<change>\n+1\n</change>\n\n{REVIEWS}"
        done = await client.messages.create(
            model="m",
            max_tokens=99,
            messages=[{"role": "user", "content": asked}],
            tools=[{"name": "Read", "input_schema": SCHEMA}],
        )
        return done.content[0].text

    assert served(body).endswith("\nVERDICT: ok")
    review = Path(__file__).parents[2] / "crates/engine/src/review.rs"
    assert f'{REVIEWS}",' in review.read_text(), "the program asks its reviewer in other words now"


def test_responses_play_the_scene(served):
    async def body(server, url):
        client = openai.AsyncOpenAI(base_url=f"{url}/v1", api_key="k", max_retries=0)
        tools = [{"type": "function", "name": "exec_command", "strict": False, "parameters": SCHEMA}]
        given = [{"type": "message", "role": "user", "content": "read two files"}]
        commands = []
        while True:
            stream = client.responses.stream(model="m", instructions="be good", input=given, tools=tools)
            async with stream as events:
                done = await events.get_final_response()
            item = done.output[0]
            if item.type == "message":
                return commands, done.output_text
            commands.append(item.arguments)
            keep = {"type", "call_id", "name", "arguments"}
            given.append(item.model_dump(include=keep))
            given.append({"type": "function_call_output", "call_id": item.call_id, "output": "text"})

    commands, last = served(body)
    assert ["cat a.txt" in commands[0], "cat b.txt" in commands[1], len(commands)] == [True, True, 2]
    assert last == "Both read."


def test_a_side_call_without_tools_gets_a_short_answer(served):
    async def body(server, url):
        client = openai.AsyncOpenAI(base_url=url, api_key="k", max_retries=0)
        answer = await client.chat.completions.create(
            model="m", messages=[{"role": "user", "content": "a title for: read two files"}]
        )
        return answer.choices[0].message.content, server.records[0].get("scene")

    assert served(body) == ("Scripted work", None)


def test_an_agent_without_a_shell_is_told_so(served):
    async def body(server, url):
        ask = {"model": "m", "messages": [{"role": "user", "content": "two files"}]}
        ask["tools"] = [{"type": "function", "function": {"name": "look", "parameters": {}}}]
        async with aiohttp.ClientSession() as http, http.post(f"{url}/chat/completions", json=ask) as reply:
            return reply.status, (await reply.json())["error"]["message"]

    status, message = served(body)
    assert status == 500
    assert "no shell" in message and "look" in message


def test_the_stream_holds_its_rate_and_its_length(served):
    async def body(server, url):
        client = openai.AsyncOpenAI(base_url=url, api_key="k", max_retries=0)
        tools = [{"type": "function", "function": {"name": "bash", "parameters": SCHEMA}}]
        started, pieces = time.monotonic(), []
        stream = await client.chat.completions.create(
            model="m", stream=True, tools=tools, messages=[{"role": "user", "content": "talk"}]
        )
        async for chunk in stream:
            if chunk.choices and chunk.choices[0].delta.content:
                pieces.append(chunk.choices[0].delta.content)
        return time.monotonic() - started, pieces

    seconds, pieces = served(body)
    assert tuple(pieces[:-1]) == streamed_words(1500)
    assert pieces[-1].endswith("THE-END")
    assert 1.4 < seconds < 1.8


def test_keys_are_not_written_down(served):
    async def body(server, url):
        async with aiohttp.ClientSession(
            headers={"authorization": "Bearer s3cret", "x-api-key": "s3cret"}
        ) as http:
            await http.get(f"{url}/models")
        return str(server.records)

    assert "s3cret" not in served(body)
