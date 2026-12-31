"""What a trial is worth, and that no finished trial is paid for twice."""

from __future__ import annotations

import asyncio
import dataclasses
import datetime
import json
import os
from collections import Counter
from pathlib import Path

import pytest

from blinkcode_bench import harbor_job, prices, sets, trials
from blinkcode_bench.harbor_job import Arm, Finished
from blinkcode_bench.proxy import Proxy, Served
from blinkcode_bench.sets import Task

OK = {"cost_usd": 0.01, "input_tokens": 10, "cached_tokens": 5, "output_tokens": 1}
BROKEN = {**OK, "provider_error": "503"}


def finished(reward=1.0, exception=None, ran=True) -> Finished:
    return Finished(reward, exception, "", ran, 60.0, 10.0, 20.0, None)


@pytest.mark.parametrize(
    ("result", "calls", "outcome"),
    [
        (finished(1.0), [OK], "solved"),
        (finished(0.0), [OK], "failed"),
        # Part of the reward is not a solved task.
        (finished(0.5), [OK], "failed"),
        # A harness that crashes or runs out of time gets 0, even if the grader would have been kind.
        (finished(1.0, "NonZeroAgentExitCodeError"), [OK], "harness_failed"),
        (finished(1.0, "AgentTimeoutError"), [OK], "timed_out"),
        # The container was gone, so the end of the harness says nothing about the harness.
        (finished(None, "NonZeroAgentExitCodeError"), [OK], "machine_failed"),
        (finished(None, "AgentTimeoutError"), [OK], "machine_failed"),
        # A harness that crashes before its first call doesn't get another try for it.
        (finished(0.0, "NonZeroAgentExitCodeError"), [], "harness_failed"),
        (finished(None, "SandboxLikelyOutOfMemoryError"), [OK], "harness_failed"),
        # What the harness prints about its provider doesn't count; what the proxy saw does.
        (finished(0.0, "ApiInternalServerError"), [OK], "harness_failed"),
        (finished(0.0, "ApiInternalServerError"), [OK, BROKEN], "provider_failed"),
        # The grade plays no part in whether a trial is repeated.
        (finished(1.0), [OK, BROKEN], "provider_failed"),
        (finished(0.0), [BROKEN, OK], "failed"),
        (finished(1.0), [BROKEN, OK], "solved"),
        # Trouble of the machine.
        (None, [], "machine_failed"),
        (finished(None, "EnvironmentStartTimeoutError", ran=False), [], "machine_failed"),
        (finished(None, "VerifierTimeoutError"), [OK], "machine_failed"),
        (finished(None), [OK], "machine_failed"),
        (finished(None, "SomethingNobodyKnows"), [OK], "machine_failed"),
        # The limit of the run ends a trial without a verdict.
        (finished(0.0), [OK, {**OK, "stopped": "run_limit"}], "stopped"),
        (finished(0.0), [{**OK, "stopped": "provider_refused", "provider_error": "401"}], "stopped"),
        # A trial that used up its own share is judged like any other.
        (finished(0.0), [OK, {**OK, "stopped": "trial_limit"}], "failed"),
    ],
)
def test_what_a_trial_is_worth(result, calls, outcome):
    assert trials.judge(result, calls)[0] == outcome


def test_harbor_knows_no_other_name_for_a_failed_harness():
    base = pytest.importorskip("harbor.agents.installed.base", reason="needs the group `harbor`")

    def names(kind):
        return {kind.__name__}.union(*(names(child) for child in kind.__subclasses__()))

    assert names(base.NonZeroAgentExitCodeError) == trials.HARNESS_ERRORS


ARMS = [
    Arm(key=key, label=key, agent=key, version="1", unattended="-", format="chat") for key in ("a", "b", "c")
]
TASKS = [Task("terminal-bench-2.1", f"t{number}", "sha256:0") for number in range(4)]


def test_arms_take_turns_side_by_side():
    planned = trials.plan(ARMS, TASKS, 2)
    assert len({trial.key for trial in planned}) == len(planned) == 3 * 4 * 2
    rounds = [planned[at : at + 3] for at in range(0, len(planned), 3)]
    assert all(len({(trial.task, trial.repeat) for trial in side_by_side}) == 1 for side_by_side in rounds)
    first = Counter(side_by_side[0].arm.key for side_by_side in rounds)
    assert max(first.values()) - min(first.values()) <= 1


class Died(BaseException):
    """The bench itself is killed."""


class Scripted:
    """Stands where Harbor starts, and gives the results the test wants."""

    def __init__(self, results):
        self.results = results
        self.started: list[str] = []

    async def __call__(self, job, home, token):
        name = job["job_name"]
        self.started.append(name)
        result = self.results(name)
        if isinstance(result, BaseException):
            raise result
        return result


async def fetch_nothing(package, home):
    pass


async def as_it_is(trial, home):
    return trial.arm


def a_bench(folder: Path, start) -> trials.Bench:
    model = prices.model("deepseek-v4.1-flash-1214")
    proxy = Proxy(model, "high", "key", 1.0, folder / "calls.jsonl")
    return trials.Bench(
        folder, proxy, "http://proxy", model.name, "high", 1.0, pause=0, start=start, fetch=fetch_nothing
    )


def work(bench: trials.Bench, arms=ARMS, repeats=1, hours=1.0) -> None:
    asyncio.run(bench.run(trials.plan(arms, TASKS, repeats), at_once=3, hours=hours))


def test_a_restart_runs_nothing_that_has_a_score(tmp_path):
    first = Scripted(lambda name: finished(1.0 if name.startswith("a") else 0.0))
    work(a_bench(tmp_path, first))
    assert len(first.started) == 12
    again = Scripted(lambda name: finished())
    work(a_bench(tmp_path, again))
    assert again.started == []


@pytest.mark.parametrize(("died_after", "taken_in"), [(61, True), (59, False)])
def test_a_trial_that_ended_while_nobody_looked(tmp_path, died_after, taken_in):
    """The bench died before the line that says how the trial ended. If it was there until the harness was
    done, the result counts and nothing is paid twice. If not, the harness lost its model through us.
    """
    died = Scripted(lambda name: Died())
    with pytest.raises((Died, BaseExceptionGroup)):
        asyncio.run(a_bench(tmp_path, died).run(trials.plan(ARMS[:1], TASKS[:1], 1), at_once=1, hours=1))
    began = datetime.datetime(2026, 1, 1, tzinfo=datetime.UTC)
    os.utime(tmp_path / "alive", times=(began.timestamp() + died_after,) * 2)
    result = tmp_path / "jobs" / "a--terminal-bench-2.1--t0--0--1" / "t0__x" / "result.json"
    result.parent.mkdir(parents=True)
    span = {"started_at": "2026-01-01T00:00:00Z", "finished_at": "2026-01-01T00:01:00Z"}
    grade = {"verifier_result": {"rewards": {"reward": 0.0}}}
    result.write_text(json.dumps({**span, "agent_execution": span, **grade}))
    again = Scripted(lambda name: finished(1.0))
    bench = a_bench(tmp_path, again)
    asyncio.run(bench.run(trials.plan(ARMS[:1], TASKS[:1], 1), at_once=1, hours=1))
    [lines] = bench.ledger.ended.values()
    if taken_in:
        assert again.started == [] and lines[0]["outcome"] == "failed" and lines[0]["agent_seconds"] == 60
    else:
        assert again.started == ["a--terminal-bench-2.1--t0--0--2"]
        assert [line["outcome"] for line in lines] == ["stopped", "solved"]


def test_a_second_crash_doesnt_let_a_broken_result_in(tmp_path):
    """The first crash broke the trial. The bench lived on for a while and crashed before its turn came."""
    died = Scripted(lambda name: Died())
    planned = trials.plan(ARMS[:1], TASKS[:1], 1)
    with pytest.raises((Died, BaseExceptionGroup)):
        asyncio.run(a_bench(tmp_path, died).run(planned, at_once=1, hours=1))
    asyncio.run(a_bench(tmp_path, died).run(planned, at_once=1, hours=0))
    ledger = a_bench(tmp_path, died).ledger
    assert ledger.cut_off(planned[0].key) is None and ledger.next_attempt(planned[0].key) == 2


def test_a_trial_that_was_cut_off_is_run_again(tmp_path):
    died = Scripted(lambda name: Died())
    with pytest.raises((Died, BaseExceptionGroup)):
        asyncio.run(a_bench(tmp_path, died).run(trials.plan(ARMS[:1], TASKS[:1], 1), at_once=1, hours=1))
    again = Scripted(lambda name: finished())
    asyncio.run(a_bench(tmp_path, again).run(trials.plan(ARMS[:1], TASKS[:1], 1), at_once=1, hours=1))
    assert again.started == ["a--terminal-bench-2.1--t0--0--2"]


def test_failures_of_others_are_tried_three_times_and_all_stay_in_the_book(tmp_path):
    start = Scripted(lambda name: None if "--t0--" in name else finished(0.0, "NonZeroAgentExitCodeError"))
    bench = a_bench(tmp_path, start)
    work(bench, arms=ARMS[:1])
    found = Counter(line["outcome"] for lines in bench.ledger.ended.values() for line in lines)
    assert found == {"machine_failed": 3, "harness_failed": 3}
    scores = [line["score"] for lines in bench.ledger.ended.values() for line in lines]
    assert sorted(scores, key=str) == [0, 0, 0, None, None, None]


def test_a_harness_that_wrecks_its_container_every_time_gets_a_zero(tmp_path):
    bench = a_bench(tmp_path, Scripted(lambda name: finished(None, "NonZeroAgentExitCodeError")))
    asyncio.run(bench.run(trials.plan(ARMS[:1], TASKS[:1], 1), at_once=1, hours=1))
    [lines] = bench.ledger.ended.values()
    assert [line["outcome"] for line in lines] == ["machine_failed", "machine_failed", "harness_failed"]
    assert lines[-1]["score"] == 0


def test_a_container_that_broke_once_costs_nobody_anything(tmp_path):
    first = Scripted(lambda name: finished(None if name.endswith("--1") else 1.0))
    bench = a_bench(tmp_path, first)
    asyncio.run(bench.run(trials.plan(ARMS[:1], TASKS[:1], 1), at_once=1, hours=1))
    [lines] = bench.ledger.ended.values()
    assert [line["score"] for line in lines] == [None, 1]


def test_a_job_harbor_gives_up_on_stops_the_run_and_blames_nobody(tmp_path):
    bench = a_bench(tmp_path, Scripted(lambda name: harbor_job.Refused("no network rules in this kernel")))
    asyncio.run(bench.run(trials.plan(ARMS, TASKS, 1), at_once=1, hours=1))
    assert "no network rules" in bench.halted
    assert bench.ledger.ended == {} and len(bench.start.started) == 1
    again = Scripted(lambda name: finished())
    work(a_bench(tmp_path, again))
    assert len(again.started) == 12


def test_each_task_is_fetched_once_and_before_any_trial(tmp_path):
    """Four trials that fetched one task at once deleted it under each other."""
    seen = []

    async def fetch(package, home):
        seen.append(package)

    async def start(job, home, token):
        seen.append(job["job_name"])
        return finished()

    bench = a_bench(tmp_path, start)
    bench.fetch = fetch
    work(bench, repeats=2)
    assert seen[:4] == [f"terminal-bench/t{number}@sha256:0" for number in range(4)]
    assert len(seen) == 4 + 3 * 4 * 2


def test_an_outage_stops_the_run_before_it_uses_up_every_attempt(tmp_path):
    bench = a_bench(tmp_path, None)

    async def outage(job, home, token):
        bench.proxy._write(bench.proxy.trials[token], "chat", 503, provider_error="503")
        return finished(0.0)

    bench.start = outage
    asyncio.run(bench.run(trials.plan(ARMS, TASKS, 5), at_once=1, hours=1))
    assert "10 trials in a row" in bench.halted
    assert sum(len(lines) for lines in bench.ledger.ended.values()) == trials.OUTAGE


def test_nothing_new_begins_after_the_hours_are_over(tmp_path):
    start = Scripted(lambda name: finished())
    bench = a_bench(tmp_path, start)
    work(bench, hours=0)
    assert start.started == [] and "hours are over" in bench.halted


def test_the_spending_limit_stops_the_run_and_a_higher_one_takes_it_up_again(tmp_path):
    bench = a_bench(tmp_path, None)

    async def spend(job, home, token):
        trial = bench.proxy.trials[token]
        more = {"stopped": "run_limit"} if "--t1--" in job["job_name"] else {}
        bench.proxy._write(trial, "chat", 402 if more else 200, **more)
        return finished()

    bench.start = spend
    asyncio.run(bench.run(trials.plan(ARMS[:1], TASKS, 1), at_once=1, hours=1))
    assert "spending limit" in bench.halted
    assert [lines[-1]["outcome"] for lines in bench.ledger.ended.values()] == ["solved", "stopped"]
    again = Scripted(lambda name: finished())
    work(a_bench(tmp_path, again), arms=ARMS[:1])
    assert sorted(again.started) == [
        f"a--terminal-bench-2.1--{t}" for t in ("t1--0--2", "t2--0--1", "t3--0--1")
    ]


def test_harbor_sees_nothing_of_the_person_who_starts_it(tmp_path, monkeypatch):
    monkeypatch.setenv("ANTHROPIC_API_KEY", "s3cret")
    monkeypatch.setenv("CLAUDE_CODE_OAUTH_TOKEN", "s3cret")
    seen = harbor_job.clean_environment(tmp_path, "token")
    assert "s3cret" not in str(seen)
    assert seen["HOME"] == str(tmp_path) and seen["BENCH_TOKEN"] == "token"


def test_a_missing_or_other_harbor_is_an_error(monkeypatch):
    import importlib.metadata

    def missing(name):
        raise importlib.metadata.PackageNotFoundError(name)

    monkeypatch.setattr(importlib.metadata, "distribution", missing)
    with pytest.raises(RuntimeError, match="Harbor is not installed"):
        harbor_job.harbor()

    class Other:
        version = "0.31.0"

        @staticmethod
        def read_text(_):
            return None

    monkeypatch.setattr(importlib.metadata, "distribution", lambda name: Other)
    with pytest.raises(RuntimeError, match=r"needs Harbor 0.32.0"):
        harbor_job.harbor()


@pytest.mark.parametrize("bad_starts, ends_well", [(2, True), (99, False)])
def test_docker_gets_time_to_wake_up(tmp_path, monkeypatch, bad_starts, ends_well):
    program = tmp_path / "harbor"
    program.write_text(
        f"#!/bin/sh\necho x >> {tmp_path}/starts\n"
        f"[ $(wc -l < {tmp_path}/starts) -gt {bad_starts} ] && exit 0\n"
        f"echo '{harbor_job.NO_DOCKER}. Please start Docker and try again.'\nexit 1\n"
    )
    program.chmod(0o755)
    monkeypatch.setattr(harbor_job, "harbor", lambda: str(program))
    monkeypatch.setattr(harbor_job, "DOCKER_PAUSES", (0.0, 0.0, 0.0))
    running = harbor_job.run({"jobs_dir": str(tmp_path / "jobs"), "job_name": "one"}, tmp_path / "home", "t")
    if ends_well:
        assert asyncio.run(running) is None
    else:
        with pytest.raises(harbor_job.Refused, match=harbor_job.NO_DOCKER):
            asyncio.run(running)
    assert len((tmp_path / "starts").read_text().split()) == (3 if ends_well else 4)


def test_a_long_message_keeps_its_end_where_the_reason_is(tmp_path):
    message = "Docker compose command failed. Command: " + "-f file " * 300 + "Stderr: rate exceeded"
    (tmp_path / "trial").mkdir()
    trouble = {"exception_type": "RuntimeError", "exception_message": message}
    written = {"finished_at": "2026-01-01T00:00:00Z", "exception_info": trouble}
    (tmp_path / "trial" / "result.json").write_text(json.dumps(written))
    said = harbor_job.read(tmp_path).message
    assert said.startswith("Docker compose") and said.endswith("rate exceeded") and len(said) < 1100


def test_the_job_changes_nothing_of_the_task(tmp_path):
    arm = harbor_job.arms()["claude-code"]
    job = harbor_job.config(
        arm,
        name="n",
        folder=tmp_path,
        task={"name": "terminal-bench/x", "ref": "sha256:1"},
        model="m",
        effort="max",
        address="http://proxy",
        environment="docker",
    )
    assert job["tasks"] == [{"name": "terminal-bench/x", "ref": "sha256:1"}]
    assert not [name for name in job if "timeout" in name]
    assert job["environment"] == {"type": "docker"}
    assert job["agents"][0]["kwargs"] == {"version": arm.version, "reasoning_effort": "max"}
    assert job["retry"] == {"max_retries": 0}


def test_a_folder_of_our_own_is_a_task_and_a_change_in_it_is_noticed(tmp_path, monkeypatch):
    monkeypatch.setattr(sets, "BENCH", tmp_path)
    folder = tmp_path / "swarm" / "tasks" / "one"
    (folder / "tests").mkdir(parents=True)
    (folder / "instruction.md").write_text("Do it.")
    (folder / "tests" / "test.sh").write_text("exit 0")
    task = Task.local("ours", folder)
    assert task.path == "swarm/tasks/one" and task.for_harbor() == {"path": str(folder)}
    jobs = []

    async def start(job, home, token):
        jobs.append(job)
        return finished(1.0)

    bench = a_bench(tmp_path / "run", start)
    asyncio.run(bench.run(trials.plan(ARMS[:1], [task], 1), at_once=1, hours=1))
    assert jobs[0]["tasks"] == [{"path": str(folder)}]
    (folder / "tests" / "test.sh").write_text("exit 1")
    again = a_bench(tmp_path / "again", start)
    with pytest.raises(sets.Refused, match="was changed"):
        asyncio.run(again.run(trials.plan(ARMS[:1], [task], 1), at_once=1, hours=1))
    assert len(jobs) == 1
    (folder / "link").symlink_to("/etc/hosts")
    with pytest.raises(sets.Refused, match="is a link"):
        sets.hash_of(folder)


def test_an_arm_brings_its_own_models(tmp_path):
    """Arms that differ only in their models: each may call its own, and the book says which."""
    model = prices.model("deepseek-v4.1-flash-1214")
    other = dataclasses.replace(model, name="strong", upstream_model="strong-upstream")
    more = [Served(other, "max", "key")]
    seen = {}

    async def start(job, home, token):
        trial = bench.proxy.trials[token]
        seen[trial.arm] = (job["agents"][0]["model_name"], [one.model.name for one in trial.models])
        return finished(1.0)

    bench = a_bench(tmp_path, start)
    bench.proxy = Proxy(model, "high", "key", 1.0, tmp_path / "calls.jsonl", more=more)
    both = dataclasses.replace(ARMS[0], models=("strong", model.name))
    asyncio.run(bench.run(trials.plan([both, ARMS[1]], TASKS[:1], 1), at_once=1, hours=1))
    assert seen == {
        "a": ("deepseek/strong", ["strong", model.name]),
        "b": (f"deepseek/{model.name}", [model.name]),
    }
    ended = [line for lines in bench.ledger.ended.values() for line in lines]
    written = {line["arm"]: (line["model"], line["effort"]) for line in ended}
    assert written == {"a": (f"strong + {model.name}", "max + high"), "b": (model.name, "high")}


def test_a_rival_is_not_sent_into_a_folder_task_without_its_kit(tmp_path):
    task = Task("ours", "one", "sha256:0", "swarm/tasks/one")
    rival = dataclasses.replace(harbor_job.arms()["claude-code"])
    [planned] = trials.plan([rival], [task], 1)
    with pytest.raises(harbor_job.Refused, match="can't be installed"):
        asyncio.run(trials._fit(planned, tmp_path))
    [own] = trials.plan([harbor_job.arms()["blinkcode"]], [task], 1)
    assert asyncio.run(trials._fit(own, tmp_path)).key == "blinkcode"
