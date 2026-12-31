"""The metering proxy between the vendors' own clients and a scripted provider."""

from __future__ import annotations

import asyncio
import dataclasses
import json

import aiohttp
import anthropic
import openai
import pytest
from aiohttp import web

from blinkcode_bench import prices, wire
from blinkcode_bench.model_server import ModelServer
from blinkcode_bench.prices import Model, Provider, Tokens
from blinkcode_bench.proxy import Proxy, Purse, Served, read_log
from blinkcode_bench.script import Scene
from blinkcode_bench.wire import Answer

KEY = "sk-the-real-key"
ANSWER = Answer(text="four words are here", input_tokens=1000, cached_tokens=600, output_tokens=50)
#: 400 fresh, 600 cached and 50 output tokens at $1, $0.10 and $10 a million.
COST = (400 * 1 + 600 * 0.1 + 50 * 10) / 1e6
ASK = {"model": "open-model", "messages": [{"role": "user", "content": "hello"}]}


def a_model(url: str, **more) -> Model:
    addresses = {
        "chat": f"{url}/chat/completions",
        "responses": f"{url}/responses",
        "messages": f"{url}/anthropic/v1/messages",
    }
    provider = Provider(
        "scripted", "SCRIPTED_KEY", ("low", "high"), {**addresses, **more.pop("addresses", {})}
    )
    settings = {
        "input": 1.0,
        "cached_input": 0.1,
        "output": 10.0,
        "max_output_tokens": 1000,
        "context": 9000,
        **more,
    }
    return Model(name="open-model", upstream_model="open-model-v1", provider=provider, **settings)


class Upstream:
    """A provider that answers what the test says, and remembers what it was sent."""

    def __init__(self, answer):
        self.answer = answer
        self.seen: list[tuple[web.Request, dict]] = []

    async def handle(self, request: web.Request) -> web.StreamResponse:
        body = await request.json()
        self.seen.append((request, body))
        return await self.answer(request, body)


async def real_answer(request: web.Request, body: dict) -> web.StreamResponse:
    form = wire.format_of(request.path)
    if not body.get("stream"):
        return web.json_response(wire.whole(form, body["model"], ANSWER))
    response = web.StreamResponse(headers={"content-type": "text/event-stream"})
    await response.prepare(request)
    for event in wire.events(form, body["model"], ANSWER):
        # Cut in the middle, as networks do.
        await response.write(event[:7])
        await asyncio.sleep(0)
        await response.write(event[7:])
    return response


@pytest.fixture
def through(tmp_path):
    """Runs a test body with a proxy in front of a scripted provider."""

    def run(body, answer=real_answer, limit=1.0, trial_limit=1.0, timeout=5, **model):
        async def main():
            upstream = Upstream(answer)
            app = web.Application()
            app.router.add_post("/{path:.*}", upstream.handle)
            runner = web.AppRunner(app)
            await runner.setup()
            await web.TCPSite(runner, "127.0.0.1", 0).start()
            url = f"http://127.0.0.1:{runner.addresses[0][1]}"
            proxy = Proxy(a_model(url, **model), "high", KEY, limit, tmp_path / "calls.jsonl", timeout)
            await proxy.start()
            token = proxy.admit("task-1", "arm-a", trial_limit)
            try:
                return await body(proxy, upstream, f"http://127.0.0.1:{proxy.port}", token)
            finally:
                await proxy.stop()
                await runner.cleanup()

        return asyncio.run(main())

    return run


def lines(proxy: Proxy) -> list[dict]:
    return [json.loads(line) for line in proxy.log.read_text().splitlines()]


async def post(url: str, token: str, body: dict, path: str = "/chat/completions") -> tuple[int, str]:
    headers = {"authorization": f"Bearer {token}"}
    async with aiohttp.ClientSession(headers=headers) as http, http.post(url + path, json=body) as reply:
        return reply.status, await reply.text()


async def ask_chat(url, token, stream):
    client = openai.AsyncOpenAI(base_url=url, api_key=token, max_retries=0)
    if not stream:
        done = await client.chat.completions.create(**ASK)
        return done.choices[0].message.content
    pieces = [part async for part in await client.chat.completions.create(**ASK, stream=True)]
    assert all(part.usage is None for part in pieces), "the harness gets no usage it didn't ask for"
    return "".join(part.choices[0].delta.content or "" for part in pieces)


async def ask_responses(url, token, stream):
    client = openai.AsyncOpenAI(base_url=url, api_key=token, max_retries=0)
    if not stream:
        return (await client.responses.create(model="open-model", input="hello")).output_text
    async with client.responses.stream(model="open-model", input="hello") as events:
        return (await events.get_final_response()).output_text


async def ask_messages(url, token, stream):
    client = anthropic.AsyncAnthropic(base_url=url, api_key=token, max_retries=0)
    ask = {**ASK, "max_tokens": 100}
    if not stream:
        return (await client.messages.create(**ask)).content[0].text
    async with client.messages.stream(**ask) as events:
        return (await events.get_final_message()).content[0].text


@pytest.mark.parametrize("stream", [True, False])
@pytest.mark.parametrize("ask", [ask_chat, ask_responses, ask_messages])
def test_every_format_gives_the_same_count(through, ask, stream):
    async def body(proxy, upstream, url, token):
        text = await ask(url, token, stream)
        return text, lines(proxy), proxy.purse, upstream.seen

    text, written, purse, seen = through(body)
    assert text == ANSWER.text
    [line] = written
    assert (line["input_tokens"], line["cached_tokens"], line["output_tokens"]) == (1000, 600, 50)
    assert line["counted_by"] == "provider"
    assert line["cost_usd"] == pytest.approx(COST)
    assert (line["arm"], line["trial"]) == ("arm-a", "task-1")
    assert purse.spent == pytest.approx(COST)
    assert purse.promised == pytest.approx(0)
    assert line["served_model"] == "open-model-v1"
    [(request, sent)] = seen
    assert sent["model"] == "open-model-v1"
    assert wire.read(wire.format_of(request.path), sent).effort == "high"


def test_the_real_key_goes_to_the_provider_and_nowhere_else(through):
    async def body(proxy, upstream, url, token):
        await ask_chat(url, token, True)
        await ask_messages(url, token, True)
        return [request.headers.copy() for request, _ in upstream.seen], token, proxy.log.read_text()

    (chat, messages), token, log = through(body)
    assert chat["authorization"] == f"Bearer {KEY}"
    assert messages["x-api-key"] == KEY
    assert token not in str(chat) + str(messages)
    assert KEY not in log and token not in log


def test_an_error_that_repeats_the_key_is_masked(through):
    """The harness never gets to see the key, not even in what a provider says about it."""

    async def angry(request, _):
        return web.json_response({"error": {"message": f"Incorrect API key provided: {KEY}"}}, status=401)

    async def body(proxy, upstream, url, token):
        return await post(url, token, ASK), lines(proxy)

    (status, text), [line] = through(body, angry)
    assert status == 401
    assert KEY not in text and "Incorrect API key" in text
    assert KEY not in str(line) and "provider_error" in line


def test_what_the_harness_wrote_about_effort_is_replaced_and_kept_in_the_log(through):
    async def body(proxy, upstream, url, token):
        await post(url, token, {**ASK, "reasoning_effort": "low", "reasoning": {"effort": "none"}})
        other = {
            "model": "open-model",
            "input": "hello",
            "reasoning": {"effort": "minimal", "summary": "auto"},
        }
        await post(url, token, other, "/responses")
        off = {**ASK, "max_tokens": 9, "thinking": {"type": "disabled"}}
        await post(url, token, off, "/v1/messages")
        return [sent for _, sent in upstream.seen], lines(proxy)

    (chat, responses, messages), written = through(body)
    assert chat["reasoning_effort"] == "high" and "reasoning" not in chat
    assert responses["reasoning"] == {"effort": "high", "summary": "auto"}
    assert messages["thinking"] == {"type": "enabled"} and messages["output_config"] == {"effort": "high"}
    assert [line["asked_effort"] for line in written] == ["low", "minimal", None]


def test_nothing_that_makes_a_call_dearer_is_passed_on(through):
    async def body(proxy, upstream, url, token):
        await post(url, token, {**ASK, "n": 8, "service_tier": "priority", "temperature": 1})
        return upstream.seen[0][1]

    sent = through(body)
    assert "n" not in sent and "service_tier" not in sent and sent["temperature"] == 1


@pytest.mark.parametrize("status", [401, 402, 403])
def test_a_key_the_provider_refuses_stops_the_run(through, status):
    async def refusing(request, _):
        return web.json_response({"error": {"message": "no"}}, status=status)

    async def body(proxy, upstream, url, token):
        await post(url, token, ASK)
        return lines(proxy)

    assert through(body, refusing)[0]["stopped"] == "provider_refused"


def test_another_model_is_refused(through):
    async def body(proxy, upstream, url, token):
        return await post(url, token, {**ASK, "model": "a-stronger-model"}), upstream.seen, lines(proxy)

    (status, text), seen, [line] = through(body)
    assert status == 400 and "Only open-model" in text
    assert not seen and line["cost_usd"] == 0
    assert "a-stronger-model" in line["note"]


def test_tools_that_run_at_the_provider_are_taken_out(through):
    """A web search there would reach the answers from a container that has no network."""

    async def body(proxy, upstream, url, token):
        mine = {"type": "function", "name": "shell", "parameters": {}}
        ask = {"model": "open-model", "input": "hello"}
        await post(url, token, {**ask, "tools": [mine, {"type": "web_search"}]}, "/responses")
        search = {"type": "web_search_20250305", "name": "web_search"}
        only = {**ASK, "max_tokens": 9, "tools": [search], "tool_choice": {"type": "any"}}
        await post(url, token, only, "/v1/messages")
        return [sent for _, sent in upstream.seen], lines(proxy), mine

    (responses, messages), written, mine = through(body)
    assert responses["tools"] == [mine]
    assert "tools" not in messages and "tool_choice" not in messages
    assert [line["removed_tools"] for line in written] == [["web_search"], ["web_search_20250305"]]


def test_a_token_opens_only_its_own_trial_and_only_while_it_runs(through):
    async def body(proxy, upstream, url, token):
        stranger = await post(url, "bench-made-up", ASK)
        proxy.dismiss(token)
        late = await post(url, token, ASK)
        return stranger[0], late[0], upstream.seen

    assert through(body) == (401, 401, [])


def test_a_format_the_provider_lacks_says_so(through):
    async def body(proxy, upstream, url, token):
        del proxy.model.provider.addresses["responses"]
        return await post(url, token, {"model": "open-model", "input": "hello"}, "/responses")

    status, text = through(body)
    assert status == 501 and "doesn't speak the responses format" in text


def test_many_calls_at_once_never_cost_more_than_the_limit(through):
    """Each call may cost up to its longest answer, so the last ones are refused before they start."""

    async def slow(request, body):
        await asyncio.sleep(0.05)
        return await real_answer(request, body)

    async def body(proxy, upstream, url, token):
        found = await asyncio.gather(*(post(url, token, ASK) for _ in range(40)))
        return [status for status, _ in found], proxy.purse, len(upstream.seen)

    limit = 0.045
    statuses, purse, sent = through(body, slow, limit=limit)
    assert purse.spent <= limit
    assert purse.promised == pytest.approx(0)
    assert statuses.count(200) == sent > 0
    assert statuses.count(402) == 40 - sent > 0


def test_a_trial_that_used_its_share_is_stopped_and_the_others_go_on(through):
    async def body(proxy, upstream, url, token):
        first, second = [await post(url, token, ASK) for _ in range(2)]
        other = await post(url, proxy.admit("task-2", "arm-b", 1.0), ASK)
        return first[0], second[0], other[0], lines(proxy)

    first, second, other, written = through(body, trial_limit=COST / 2)
    assert (first, second, other) == (200, 402, 200)
    assert written[1]["stopped"] == "trial_limit"


def test_a_restart_goes_on_counting_where_it_stopped(through, tmp_path):
    async def body(proxy, upstream, url, token):
        await post(url, token, ASK)
        return proxy.purse.spent

    assert through(body) == pytest.approx(COST)
    assert through(body) == pytest.approx(2 * COST)
    (tmp_path / "calls.jsonl").write_text('{"cost_usd": 1}\n{"cost_')
    with pytest.raises(RuntimeError, match=r"calls.jsonl:2 can't be read"):
        read_log(tmp_path / "calls.jsonl")


def test_a_cut_stream_reaches_the_harness_as_cut_and_is_the_providers_doing(through):
    async def cut(request, body):
        response = web.StreamResponse(headers={"content-type": "text/event-stream"})
        await response.prepare(request)
        for event in list(wire.events("chat", "m", ANSWER))[:2]:
            await response.write(event)
        await asyncio.sleep(0.05)
        request.transport.abort()
        return response

    async def body(proxy, upstream, url, token):
        with pytest.raises((aiohttp.ClientError, openai.APIError)):
            await post(url, token, {**ASK, "stream": True})
        return lines(proxy)

    [line] = through(body, cut)
    assert "provider_error" in line
    assert line["counted_by"] == "us" and line["output_tokens"] == 4
    assert 0 < line["input_tokens"] < 20


def test_a_stream_that_ends_without_a_finish_is_not_a_clean_end(through):
    async def silent_end(request, body):
        response = web.StreamResponse(headers={"content-type": "text/event-stream"})
        await response.prepare(request)
        await response.write(list(wire.events("chat", "m", ANSWER))[1])
        return response

    async def body(proxy, upstream, url, token):
        with pytest.raises(aiohttp.ClientError):
            await post(url, token, {**ASK, "stream": True})
        return lines(proxy)

    assert "ended before the answer did" in through(body, silent_end)[0]["provider_error"]


def test_a_harness_that_hangs_up_still_pays_for_what_it_got(through):
    async def endless(request, body):
        response = web.StreamResponse(headers={"content-type": "text/event-stream"})
        await response.prepare(request)
        piece = list(wire.events("chat", "m", Answer(text="word ")))[1]
        with pytest.raises((ConnectionError, aiohttp.ClientError)):
            while True:
                await response.write(piece)
                await asyncio.sleep(0.002)
        return response

    async def body(proxy, upstream, url, token):
        headers = {"authorization": f"Bearer {token}"}
        async with (
            aiohttp.ClientSession(headers=headers) as http,
            http.post(f"{url}/chat/completions", json={**ASK, "stream": True}) as reply,
        ):
            await reply.content.readany()
        for _ in range(200):
            if proxy.log.exists():
                break
            await asyncio.sleep(0.01)
        return lines(proxy), proxy.purse.promised

    [line], promised = through(body, endless)
    assert line["harness_left"] and "provider_error" not in line
    assert line["counted_by"] == "us" and line["output_tokens"] > 0
    assert promised == pytest.approx(0)


def test_a_harness_that_hangs_up_before_the_first_word_is_not_the_providers_failure(through):
    async def slow(request, body):
        arrived.set()
        await gone.wait()
        return await real_answer(request, body)

    async def body(proxy, upstream, url, token):
        call = asyncio.create_task(post(url, token, {**ASK, "stream": True}))
        await arrived.wait()
        call.cancel()
        with pytest.raises(asyncio.CancelledError):
            await call
        while any(connection.transport for connection in proxy._runner.server.connections):
            await asyncio.sleep(0.01)
        gone.set()
        while not proxy.log.exists():
            await asyncio.sleep(0.01)
        return lines(proxy), proxy.purse.promised

    arrived, gone = asyncio.Event(), asyncio.Event()
    [line], promised = through(body, slow)
    assert line["harness_left"] and "provider_error" not in line
    assert line["counted_by"] == "us" and line["input_tokens"] > 0
    assert promised == pytest.approx(0)


@pytest.mark.parametrize(
    ("status", "whose"),
    [(429, "provider_error"), (500, "provider_error"), (529, "provider_error"), (400, "harness_error")],
)
def test_an_error_says_whose_it_is(through, status, whose):
    async def failing(request, _):
        return web.json_response({"error": {"message": "no"}}, status=status, headers={"retry-after": "7"})

    async def body(proxy, upstream, url, token):
        return await post(url, token, ASK), lines(proxy)

    (got, _), [line] = through(body, failing)
    assert got == status
    assert whose in line and line["cost_usd"] == 0


def test_a_provider_that_is_not_there(through):
    async def body(proxy, upstream, url, token):
        proxy.model.provider.addresses["chat"] = "http://127.0.0.1:9/chat/completions"
        return (await post(url, token, ASK))[0], lines(proxy)

    status, [line] = through(body)
    assert status == 502 and "provider_error" in line


def test_the_whole_scene_of_a_harness_passes_through(through, tmp_path):
    """The scripted model behind the proxy, as every proof without a paid model runs."""

    async def main():
        server = ModelServer([Scene(when="hello", say="Hi.")])
        await server.start()
        model = a_model(f"http://127.0.0.1:{server.port}")
        proxy = Proxy(model, "low", KEY, 1.0, tmp_path / "log.jsonl")
        await proxy.start()
        try:
            url, token = f"http://127.0.0.1:{proxy.port}", proxy.admit("t", "a", 1.0)
            tools = [{"type": "function", "function": {"name": "bash", "parameters": {}}}]
            client = openai.AsyncOpenAI(base_url=url, api_key=token)
            return (await client.chat.completions.create(**ASK, tools=tools)).choices[0].message.content
        finally:
            await proxy.stop()
            await server.stop()

    assert asyncio.run(main()) == "Hi."


def test_two_models_each_with_its_own_key_effort_and_price(tmp_path):
    """A trial uses the models it was admitted with. No provider ever sees the key of the other one, and
    no answer shows one to the harness."""

    async def leaks(request, body):
        both = {"error": {"message": f"{request.headers['authorization']}, not {KEY} or other-key"}}
        return web.json_response(both, status=400) if body.get("user") else await real_answer(request, body)

    async def main():
        upstreams, models = [Upstream(leaks), Upstream(leaks)], []
        runners = []
        for number, upstream in enumerate(upstreams):
            app = web.Application()
            app.router.add_post("/{path:.*}", upstream.handle)
            runner = web.AppRunner(app)
            await runner.setup()
            await web.TCPSite(runner, "127.0.0.1", 0).start()
            runners.append(runner)
            model = a_model(f"http://127.0.0.1:{runner.addresses[0][1]}", output=10.0 * (number + 1))
            models.append(dataclasses.replace(model, name=f"model-{number}", upstream_model=f"up-{number}"))
        first, other = models
        proxy = Proxy(
            first, "high", KEY, 9.0, tmp_path / "calls.jsonl", more=[Served(other, "low", "other-key")]
        )
        await proxy.start()
        url = f"http://127.0.0.1:{proxy.port}"
        try:
            both = proxy.admit("t1", "swarm", 1.0, [other.name, first.name])
            alone = proxy.admit("t2", "alone", 1.0)
            for name in (first.name, other.name):
                assert (await post(url, both, {**ASK, "model": name}))[0] == 200
            status, said = await post(url, alone, {**ASK, "model": other.name})
            assert status == 400 and f"Only {first.name} may" in said
            _, said = await post(url, both, {**ASK, "model": other.name, "user": "x"})
            assert KEY not in said and "other-key" not in said and "***" in said
            headers = {"authorization": f"Bearer {both}"}
            async with aiohttp.ClientSession(headers=headers) as http, http.get(url + "/models") as reply:
                listed = [one["id"] for one in (await reply.json())["data"]]
            assert listed == [other.name, first.name]
        finally:
            await proxy.stop()
            for runner in runners:
                await runner.cleanup()
        keys = [[request.headers["authorization"] for request, _ in upstream.seen] for upstream in upstreams]
        assert set(keys[0]) == {f"Bearer {KEY}"} and set(keys[1]) == {"Bearer other-key"}
        assert [body["reasoning_effort"] for _, body in upstreams[1].seen] == ["low", "low"]
        written = lines(proxy)
        costs = {line["model"]: line["cost_usd"] for line in written if line["status"] == 200}
        used = {line["model"]: line for line in written if line["status"] == 200}[other.name]
        count = Tokens(used["input_tokens"], used["cached_tokens"], used["output_tokens"])
        assert costs[other.name] == other.dollars(count) != first.dollars(count)
        assert {line["effort"] for line in written if line["model"] == other.name} == {"low"}

    asyncio.run(main())


def test_two_models_that_can_not_be_told_apart_are_refused(tmp_path):
    model = a_model("http://nowhere")
    twin = dataclasses.replace(model, name="another-name")
    with pytest.raises(ValueError, match="share a name"):
        Proxy(model, "high", KEY, 1.0, tmp_path / "log.jsonl", more=[Served(twin, "high", KEY)])
    with pytest.raises(ValueError, match="takes the efforts"):
        Served(model, "enormous", KEY)
    with pytest.raises(ValueError, match="is empty"):
        Served(model, "high", "")
    assert KEY not in repr(Served(model, "high", KEY))


def test_the_purse_counts_promises():
    purse = Purse(1.0)
    purse.promise(0.6)
    with pytest.raises(Exception, match="could cost"):
        purse.promise(0.5)
    purse.settle(0.6, 0.1)
    purse.promise(0.9)


def test_the_price_file_is_whole():
    model = prices.model("deepseek-v4.1-flash-1214")
    assert set(model.provider.addresses) == {"chat", "responses", "messages"}
    assert model.dollars(Tokens(input=1_000_000, cached=0, output=1_000_000)) == pytest.approx(1.5)
    assert 0 < model.cached_input < model.input < model.output
    with pytest.raises(KeyError, match="has no price for"):
        prices.model("made-up")
