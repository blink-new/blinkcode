from __future__ import annotations

import gzip
import json
import re
import urllib.request
from pathlib import Path

import pytest

from blinkcode_bench import prices, recall, source

ALL = recall.sessions()


def test_there_are_twenty_sessions_with_ten_questions_each():
    assert len({session.name for session in ALL}) == 20
    assert {len(session.questions) for session in ALL} == {10}
    # Long enough that nobody could keep all of it, and short enough to stay cheap.
    assert all(18_000 < recall.tokens(session) < 60_000 for session in ALL), [
        (session.name, recall.tokens(session)) for session in ALL
    ]


@pytest.mark.parametrize("session", ALL, ids=lambda session: session.name)
def test_every_answer_was_said_in_the_session(session: recall.Session):
    missing = [question.text for question in session.questions if not question.is_in(session.words())]
    assert not missing


@pytest.mark.parametrize("session", ALL, ids=lambda session: session.name)
def test_no_answer_is_in_its_question(session: recall.Session):
    given = [question.text for question in session.questions if question.is_in(question.text)]
    assert not given


def test_the_messages_hold_every_call_with_its_result():
    for session in ALL:
        open_call = None
        for message in recall.messages(session):
            for part in message["parts"]:
                if part["type"] == "tool_call":
                    assert open_call is None
                    open_call = part["id"]
                if part["type"] == "tool_result":
                    assert part["call_id"] == open_call
                    open_call = None
        assert open_call is None


def test_the_bulk_is_the_same_each_time_and_differs_by_seed():
    first = recall.bulk("code", 2_000, "a")
    assert len(first) == 8_000 and first == recall.bulk("code", 2_000, "a") != recall.bulk("code", 2_000, "b")


def test_an_answer_counts_by_its_number():
    session = recall.read("= x\nP Hi\n? How many? | 7 | seven\n? Who? | ines\n? Where? | here")[0]
    assert recall.grade(session, "1. Seven of them\n2) nobody\n**3.** over here") == [True, False, True]
    assert recall.grade(session, "I don't know.") == [False, False, False]


def test_the_scripted_model_reads_a_packed_request():
    """The program packs what it sends to Blink. A stand-in that can't read it keeps it trying for minutes."""
    scripted = recall.Scripted()
    plain = json.dumps({"messages": [{"role": "user", "content": "Are you there?"}]}).encode()
    for body, headers in ((plain, {}), (gzip.compress(plain), {"content-encoding": "gzip"})):
        scripted.last = ""
        request = urllib.request.Request(scripted.address, body, headers)
        assert urllib.request.urlopen(request, timeout=10).status == 200
        assert scripted.last == "Are you there?"
    scripted.close()


def test_a_run_stays_far_below_two_dollars():
    price = prices.model("deepseek-v4.1-flash-1214")
    assert 0.1 < recall.estimate(ALL, price) < 1


@pytest.mark.real
def test_the_program_makes_room_and_is_asked(tmp_path: Path):
    session = next(session for session in ALL if session.name == "flaky-ci")
    result = recall.measure(source.build(), session, recall.Model(), 0.0)
    assert result.before > 20_000 > 8_000 > result.after > 0
    # The person's words are carried by the program, so what they ruled is there without a summary.
    rules = [n for n, question in enumerate(session.questions) if re.search("must not", question.text)]
    assert rules and all(result.known[n] for n in rules)
