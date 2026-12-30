"""That every rival is told the true size of the model. The proof shows that they believe it."""

from __future__ import annotations

import json

import pytest

pytest.importorskip("harbor", reason="needs the group `harbor`")

from blinkcode_bench import harbor_job, kits, prices, rivals

MODEL = "deepseek-v4.1-flash-1214"


def job(arm):
    return harbor_job.config(
        arm,
        name="n",
        folder=rivals.BENCH,
        task={},
        model=MODEL,
        effort="max",
        address="http://p",
        environment="docker",
    )["agents"][0]


def test_every_arm_names_the_effort_and_none_keeps_a_gap():
    for arm in harbor_job.arms().values():
        written = json.dumps(job(arm))
        assert '"max"' in written, f"{arm.key} doesn't say the effort"
        assert "{effort}" not in written and "{model}" not in written, arm.key


def test_the_sizes_are_those_of_the_price_list():
    """Codex has its own catalogue, and Claude Code takes an unknown model for one with a million."""
    model = prices.model(MODEL)
    arms = harbor_job.arms()
    limit = job(arms["opencode"])["kwargs"]["opencode_config"]["providers"]["deepseek"]["models"][MODEL][
        "limit"
    ]
    assert limit == {"context": model.context, "output": model.max_output_tokens}
    for key in ("pi", "blinkcode"):
        assert arms[key].kwargs["context_window"] == model.context
        assert arms[key].kwargs["max_output_tokens"] == model.max_output_tokens
    assert arms["kimi-code"].env["KIMI_MODEL_MAX_CONTEXT_SIZE"] == str(model.context)


def test_the_catalogue_is_refused_when_deepseek_changes_it(tmp_path, monkeypatch):
    changed = tmp_path / "script.sh"
    changed.write_text("cat > x <<'CODEX_MODELS_JSON'\n{}\nCODEX_MODELS_JSON\n")
    monkeypatch.setattr(rivals, "CATALOGUE_SOURCE", changed.as_uri())
    monkeypatch.setattr(rivals, "FOLDER", tmp_path / "kits")
    with pytest.raises(RuntimeError, match="DeepSeek changed"):
        rivals.catalogue(MODEL)


def test_the_catalogue_gets_our_name_for_the_model(tmp_path, monkeypatch):
    entries = [{"slug": "deepseek-flash", "context_window": 7}, {"slug": "other"}]
    script = f"cat > x <<'CODEX_MODELS_JSON'\n{json.dumps({'models': entries})}\nCODEX_MODELS_JSON\n"
    given = tmp_path / "script.sh"
    given.write_text(script)
    monkeypatch.setattr(rivals, "CATALOGUE_SOURCE", given.as_uri())
    monkeypatch.setattr(rivals, "CATALOGUE_SHA256", rivals.hashlib.sha256(script.encode()).hexdigest())
    monkeypatch.setattr(rivals, "FOLDER", tmp_path / "kits")
    assert json.loads(rivals.catalogue(MODEL).read_text()) == {
        "models": [{"slug": MODEL, "context_window": 7}]
    }


def test_every_rival_has_a_kit():
    rivals_only = [arm for key, arm in harbor_job.arms().items() if key != "blinkcode"]
    assert all(kits.needs_kit(arm) for arm in rivals_only)
    assert not kits.needs_kit(harbor_job.arms()["blinkcode"])
