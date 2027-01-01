#!/usr/bin/env python3
"""Writes docs/mcp-servers.md from the results of run.sh, and prints what is different from the page before."""

import json
import pathlib
import re
import sys
import tomllib

top = pathlib.Path(__file__).resolve().parents[2]
listed = tomllib.loads((top / "crates/cli/tests/real_servers/servers.toml").read_text())["server"]
results = {one["name"]: one["steps"] for one in json.loads(pathlib.Path(sys.argv[1]).read_text())}

WHAT = {
    "answers": ("works", "A tool was called and answered."),
    "refused": ("partly", "It runs and lists its tools. A call reached its service, which wants an account."),
    "lists": ("partly", "It runs and lists its tools. A call needs an account or a service, and wasn't tried."),
    "needs_sign_in": ("partly", "It asks for a sign-in, and that is what you see. Behind the sign-in nothing was tried."),
    "broken": ("not", "It crashes when it starts: it does not fit the present version of the MCP library it asks for."),
}
EXTRA = {"back": "killed and back", "off": "off and on", "resource": "resource attached"}


def row(server):
    steps = results.get(server["name"], {})
    bad = [f"{step}: {one['said'].splitlines()[0][:120]}" for step, one in steps.items() if not one["good"]]
    word, why = WHAT[server["ends"]]
    if not steps:
        word, why = "not tried", ""
    elif bad:
        word, why = "not", "; ".join(bad)
    more = [text for step, text in EXTRA.items() if steps.get(step, {}).get("good") and "not ours" not in steps[step]["said"]]
    more += ["picture"] if server.get("picture") and not bad else []
    entry = server["json"]
    way = "SSE" if '"sse"' in entry else "HTTP" if '"url"' in entry else "program"
    version = next((new for _, new in server.get("put", []) if any(c.isdigit() for c in new) and "@" in new and "://" not in new), "")
    version = version.split('"')[0].rsplit("@", 1)[-1]
    return word, f"| [{server['name']}]({server['source']}) | {way} | {version} | {word} | {why} | {', '.join(more)} |"


rows = sorted((row(server) for server in listed), key=lambda one: ["works", "partly", "not", "not tried"].index(one[0]))
count = {word: sum(1 for one, _ in rows if one == word) for word in ("works", "partly", "not")}
text = f"""# MCP servers that were tried

Of {len(rows)} servers people use, **{count['works']} work, {count['partly']} work as far as one gets without an account, and {count['not']} {'does' if count['not'] == 1 else 'do'} not.**

Each went through the whole program: its entry as its own documentation prints it in `.mcp.json`, its line for `mcp add`, its tools in the list, and one harmless call by a scripted model. We have no accounts with them, so what lies behind a sign-in is proved only with a scripted server.

The list is in [servers.toml](../crates/cli/tests/real_servers/servers.toml). It runs before each release, and `scripts/real-servers/run.sh` runs it by hand, as a user who owns nothing. This page is written by `scripts/real-servers/table.py`.

| Server | How | Version | | Why | Also proved |
|---|---|---|---|---|---|
"""


def states(lines):
    """What each server did, by its name."""
    found = (re.match(r"\| \[([^]]+)\]\([^)]*\) \| [^|]* \| [^|]* \| ([^|]*) \| (.*) \| [^|]* \|$", line) for line in lines)
    return {one[1]: (one[2], one[3]) for one in found if one}


page = top / "docs/mcp-servers.md"
before = states(page.read_text().splitlines()) if page.exists() else {}
now = states(line for _, line in rows)
page.write_text(text + "\n".join(line for _, line in rows) + "\n")
changed = [f"- **{name}**: {before.get(name, ('new', ''))[0]} → {word}. {why}" for name, (word, why) in now.items() if before.get(name) != (word, why)]
print("## What changed\n\n" + ("\n".join(changed) or "Nothing: each server did what the page says.") + "\n")
