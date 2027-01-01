"""Says what each fetched skill and plugin should give, read with another YAML reader than ours.

The rules are those of the public documentation (code.claude.com/docs/en/skills and
.../plugins-reference, agentskills.io/specification). Runs nothing of what it reads.
usage: python3 -I expect.py <folder of fetch.sh>
"""

import json
import pathlib
import re
import sys

import yaml

HERE = pathlib.Path(__file__).resolve().parent
TEXT = {".md", ".txt", ".py", ".sh", ".js", ".mjs", ".ts", ".json", ".yaml", ".yml", ".csv", ".html", ".xml"}
SCRIPTS = {".py": "python3", ".sh": "bash", ".js": "node", ".mjs": "node"}


def rows(name):
    lines = (HERE / name).read_text().splitlines()
    return [line.split("\t") for line in lines if line and not line.startswith("#")]


def front(text):
    """The head as YAML has it, the text below it, and why the head can't be read."""
    text = text.lstrip("\ufeff").replace("\r\n", "\n")
    match = re.match(r"---[ \t]*\n(.*?)\n---[ \t]*(?:\n|$)", text, re.S)
    if not match:
        return {}, text, None
    body = text[match.end() :]
    try:
        head = yaml.load(match[1], yaml.BaseLoader)
        return (head if isinstance(head, dict) else {}), body, None
    except yaml.YAMLError as why:
        # What a person sees there: `key: the rest of the line`.
        lines = [re.match(r"([\w-]+):[ \t]*(.*)", line) for line in match[1].splitlines()]
        head = {m[1]: m[2].strip().strip("\"'") for m in lines if m}
        return head, body, str(why).splitlines()[0]


def flat(value):
    return " ".join(str(value).split())


def words(value):
    return value if isinstance(value, list) else str(value or "").replace(",", " ").split()


def in_folder(folder, name):
    path = (folder / name).resolve()
    return path if path.is_file() and folder.resolve() in path.parents else None


def files_of(folder, body):
    """Files beside the skill that its text names, in the order it names them."""
    found = []
    for name in re.findall(r"[\w@.-]+(?:/[\w@.-]+)*\.\w+", body):
        name = re.sub(r"^\./", "", name)
        if name not in found and name != "SKILL.md" and in_folder(folder, name):
            found.append(name)
    return found


def pieces(body, names):
    """The parts of the text that nothing is filled into, in order. All of them have to arrive."""
    marks = [r"```!\s*\n.*?```", r"(?:(?<=\s)|^)!`[^`\n]+`", r"\\?\$ARGUMENTS(?:\[\d+\])?", r"\\?\$\d\b"]
    marks += [r"\$\{[^}]*\}", r"\n"] + [rf"\$" + re.escape(name) + r"\b" for name in names]
    parts = re.split("|".join(marks), body, flags=re.S | re.M)
    return [part.strip() for part in parts if part.strip()]


def skill(folder):
    text = (folder / "SKILL.md").read_bytes().decode("utf-8", "replace")
    head, body, broken = front(text)
    lines = [line.strip() for line in body.splitlines()]
    about = head.get("description") or next((line.lstrip("# ") for line in lines if line), "")
    when = head.get("when_to_use") or ""
    named = files_of(folder, body)
    beside = sorted(str(path.relative_to(folder)) for path in folder.glob("scripts/**/*") if path.is_file())
    scripts = [name for name in dict.fromkeys(named + beside) if pathlib.Path(name).suffix in SCRIPTS]
    outside = re.sub(r"```.*?```", "", body, flags=re.S)
    return {
        "called": head.get("name"),
        "about": flat(f"{about} {when}"),
        "head": sorted(head),
        "broken": broken,
        "by_person": str(head.get("user-invocable", "true")).lower() not in ("false", "no", "off", "0"),
        "by_model": str(head.get("disable-model-invocation", "false")).lower() in ("false", "no", "off", "0", ""),
        "fork": head.get("context") == "fork",
        "model": head.get("model"),
        "pieces": pieces(body, words(head.get("arguments"))),
        "bytes": len(text.encode()),
        "files": [name for name in named if pathlib.Path(name).suffix in TEXT][:6],
        "all_files": sum(path.is_file() for path in folder.rglob("*")),
        "scripts": [[SCRIPTS[pathlib.Path(name).suffix], name] for name in scripts][:4],
        "commands": re.findall(r"(?:^|(?<=\s))!`([^`\n]+)`", outside) + re.findall(r"```!\s*\n(.*?)```", body, re.S),
        "variables": sorted(set(re.findall(r"\$\{(CLAUDE_\w+|user_config\.\w+)\}", body))),
        "places": sorted(set(re.findall(r"\$ARGUMENTS(?:\[\d\])?|\$\d\b", body))),
    }


def read_json(path):
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError):
        return None


def listed(value):
    return value if isinstance(value, list) else [] if value is None else [value]


def named_folders(root, paths):
    """`<name>/SKILL.md` in each folder, or the folder itself when it holds one."""
    names = {}
    for path in paths:
        folder = (root / path).resolve()
        if (folder / "SKILL.md").is_file():
            names.setdefault(folder, folder.name)
            continue
        for file in sorted(folder.glob("*/SKILL.md")):
            names.setdefault(file.parent.resolve(), file.parent.name)
    out = []
    for folder, name in names.items():
        head, _, _ = front((folder / "SKILL.md").read_bytes().decode("utf-8", "replace"))
        out.append({"folder": name, "called": head.get("name")})
    return out


def markdown(root, paths):
    out = []
    for path in paths:
        start = root / path
        files = [start] if start.is_file() else sorted(start.rglob("*.md"))
        base = start.parent if start.is_file() else start
        out += [":".join(file.relative_to(base).with_suffix("").parts) for file in files]
    return sorted(set(out))


def agents(root, paths):
    """An agent is called what its head says, or else like its file."""
    out = []
    for path in paths:
        start = root / path
        for file in [start] if start.is_file() else sorted(start.rglob("*.md")):
            head, _, _ = front(file.read_bytes().decode("utf-8", "replace"))
            if head:
                out.append(head.get("name") or file.stem)
    return sorted(set(out))


def plugin(root, entry):
    manifest = read_json(root / ".claude-plugin/plugin.json") or {}
    # `strict: false` says that the marketplace describes the plugin.
    both = [manifest, entry] if entry.get("strict", True) else [entry, manifest]

    def field(key):
        return next((one[key] for one in both if one.get(key) is not None), None)

    def paths(key, usual):
        own = [path for path in listed(field(key)) if isinstance(path, str)]
        return own or [usual]

    has_root_skill = (root / "SKILL.md").is_file()
    skills = [path for one in both for path in listed(one.get("skills")) if isinstance(path, str)]
    # A list in the marketplace names the only ones when the plugin is the whole repository.
    usual = [] if entry.get("strict") is False and entry.get("skills") else ["skills"]
    alone = ["."] if has_root_skill and not skills and not (root / "skills").is_dir() else []

    def merged(key, usual, inner):
        found = {}
        whole = read_json(root / usual) or {}
        found.update(whole.get(inner, whole) if isinstance(whole, dict) else {})
        for one in both:
            for part in listed(one.get(key)):
                value = read_json(root / part) if isinstance(part, str) else part
                if isinstance(value, dict):
                    found.update(value.get(inner, value))
        return sorted(found)

    commands = field("commands")
    commands = sorted(commands) if isinstance(commands, dict) else markdown(root, paths("commands", "commands"))
    found = named_folders(root, usual + skills + alone)
    taken = {name for skill in found for name in skill.values()}
    return {
        "skills": found,
        # Of a skill and a command with one name the skill counts.
        "commands": [name for name in commands if name not in taken],
        "agents": agents(root, paths("agents", "agents")),
        "styles": markdown(root, paths("outputStyles", "output-styles")),
        "hooks": [name for name in merged("hooks", "hooks/hooks.json", "hooks") if name != "modules"],
        # Code for the screen of Claude Code. It stands in the file of the hooks.
        "mod": "modules" in (read_json(root / "hooks/hooks.json") or {}),
        "servers": merged("mcpServers", ".mcp.json", "mcpServers"),
        "language_servers": merged("lspServers", ".lsp.json", "lspServers"),
        "themes": sorted(path.stem for path in (root / "themes").glob("*.json")),
        "monitors": bool((root / "monitors/monitors.json").is_file() or field("monitors")),
        "asks": sorted(field("userConfig") or {}),
        "needs": [need if isinstance(need, str) else need.get("name") for need in listed(field("dependencies"))],
        "keys": sorted(set(manifest) | set(entry)),
    }


def main():
    to = pathlib.Path(sys.argv[1]).resolve()
    skills, plugins = {}, []
    for repo, commit, folder in rows("skills.tsv"):
        name = folder.split("/")[-1]
        skills[name] = {"from": f"{repo}@{commit[:10]}/{folder}", **skill(to / "skills" / name)}
    for repo, commit, name in rows("plugins.tsv"):
        market = to / "repos" / repo.replace("/", "__")
        whole = read_json(market / ".claude-plugin/marketplace.json")
        entry = next(entry for entry in whole["plugins"] if entry["name"] == name)
        inside = pathlib.Path(whole.get("metadata", {}).get("pluginRoot", ".")) / entry["source"]
        plugins.append(
            {"from": f"{repo}@{commit[:10]}", "market": whole["name"], "market_folder": str(market), "name": name}
            | plugin((market / inside).resolve(), entry)
        )
    (to / "expect.json").write_text(json.dumps({"skills": skills, "plugins": plugins}, ensure_ascii=False))
    print(len(skills), "skills,", len(plugins), "plugins")


main()
