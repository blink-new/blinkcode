"""What two of Harbor's adapters can't be told by an option: the true size and abilities of the model.

Codex takes an unknown model for one with 272,000 tokens of context, and only a catalogue file says
otherwise. DeepSeek publishes one for its models. Pi doesn't know that the model sees images.
"""

from __future__ import annotations

import hashlib
import json
import re
import urllib.request
from pathlib import Path
from typing import Any, override

from harbor.agents.agent_auth_resolution import ResolvedModelConnection
from harbor.agents.installed.codex import Codex as HarborCodex
from harbor.agents.installed.pi import Pi as HarborPi
from harbor.environments.base import BaseEnvironment

from .harbor_job import BENCH

#: The script DeepSeek gives to people who use its models in Codex. The catalogue is a part of it.
CATALOGUE_SOURCE = "https://cdn.deepseek.com/api-docs/codex-deepseek-setup-en.sh"
CATALOGUE_SHA256 = "d7011732b9476dd609566398a280325ffcb210ce20e88b7cb2970f2523da0fc0"
#: Its name for each of our models.
CATALOGUE_NAMES = {"deepseek-v4.1-flash-1214": "deepseek-flash"}
FOLDER = BENCH / ".kits"
#: Where Codex finds it in the container; arms.toml names the same place.
REMOTE = "/tmp/codex-models.json"


def catalogue(model: str) -> Path:
    """DeepSeek's entry for this model, under the name we use. Fetched once, never kept in the repository."""
    file = FOLDER / f"codex-models-{model}-{CATALOGUE_SHA256[:12]}.json"
    if file.exists():
        return file
    with urllib.request.urlopen(CATALOGUE_SOURCE, timeout=60) as reply:
        script = reply.read()
    found = hashlib.sha256(script).hexdigest()
    if found != CATALOGUE_SHA256:
        raise RuntimeError(
            f"DeepSeek changed {CATALOGUE_SOURCE} to {found}: read it, then write down the new hash"
        )
    embedded = re.search(r"<<'CODEX_MODELS_JSON'\n(.*?)\nCODEX_MODELS_JSON\n", script.decode(), re.DOTALL)
    if embedded is None:
        raise RuntimeError("DeepSeek's script holds no catalogue")
    [entry] = [m for m in json.loads(embedded[1])["models"] if m["slug"] == CATALOGUE_NAMES[model]]
    FOLDER.mkdir(parents=True, exist_ok=True)
    partial = file.with_suffix(".partial")
    partial.write_text(json.dumps({"models": [{**entry, "slug": model}]}))
    partial.replace(file)
    return file


class Codex(HarborCodex):
    """Harbor's Codex, with the catalogue file that arms.toml points to."""

    @override
    async def configure(self, environment: BaseEnvironment) -> None:
        await super().configure(environment)
        text = catalogue(self._resolved_model_name()).read_text()
        await self._upload_config_text(environment, content=text, remote_path=REMOTE, filename="models.json")


class Pi(HarborPi):
    """Harbor's Pi, told that the model reads images."""

    @override
    def _build_custom_models_json(
        self, access: ResolvedModelConnection, model_id: str
    ) -> dict[str, Any] | None:
        made = super()._build_custom_models_json(access, model_id)
        for provider in (made or {}).get("providers", {}).values():
            for model in provider["models"]:
                model["input"] = ["text", "image"]
        return made
