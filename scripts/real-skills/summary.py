"""Turns the tables of run.sh into one page: what was tested, from where and when, the share that
works, and the name and reason of everything that doesn't.

usage: python3 -I summary.py <folder with the tables>
"""

import collections
import datetime
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent
SITE = "https://github.com"


def rows(path):
    lines = path.read_text().splitlines() if path.is_file() else []
    return [line.split("\t") for line in lines if line and not line.startswith("#")]


def cell(text):
    # What a stranger's program printed is text here and nothing else.
    text = re.sub(r"[<>\[\]]", " ", text.replace("|", "/").replace("`", "'"))
    return text[:200]


def share(works, of):
    return f"**{works} of {of}** ({100 * works / of:.1f}%)" if of else "**none was tested**"


def sources(kind, listed, bad):
    """One line for each repository, with the names of all that was tested from it."""
    found = collections.defaultdict(list)
    for repo, commit, name in listed:
        found[repo, commit].append(name.split("/")[-1])
    print(f"\n<details><summary>All {len(listed)} {kind}, and where they are from</summary>\n")
    print(f"| Repository | Commit | {kind.capitalize()} | Work |\n|---|---|---|---|")
    for (repo, commit), names in sorted(found.items(), key=lambda one: one[0][0].lower()):
        link = f"[{commit[:10]}]({SITE}/{repo}/tree/{commit})"
        works = len([name for name in names if name not in bad])
        print(f"| [{repo}]({SITE}/{repo}) | {link} | {', '.join(names)} | {works} of {len(names)} |")
    print("\n</details>")


def main():
    tables = pathlib.Path(sys.argv[1])
    known = {row[0]: row[1] for row in rows(HERE / "known.tsv")}
    skills, plugins = rows(tables / "real-skills.tsv")[1:], rows(tables / "real-plugins.tsv")[1:]
    plugins = [row for row in plugins if row[0] != "SESSION"]
    places = collections.Counter(row[0] for row in rows(tables / "real-places.tsv"))
    bad = {row[0]: "; ".join(mark[3:] for mark in row[2:8] if mark.startswith("NO")) for row in skills}
    bad = {name: why for name, why in bad.items() if why}
    broken = {row[0]: row[2] for row in plugins if row[2] != "-"}
    now = datetime.datetime.now(datetime.timezone.utc)

    print("# Public skills and plugins in Blink Code\n")
    print(f"Tested on {now:%B %d, %Y at %H:%M} UTC, as they were published, through the real program with a")
    print("scripted model, on Linux.\n")
    print(f"- **Skills that work:** {share(len(skills) - len(bad), len(skills))}. Each is found with its")
    print("  description in the eight places people put skills for themselves or a project, `/name` and the")
    print("  model's own call bring its whole text, the files it names can be read, and its scripts start in")
    print("  the sandbox.")
    print(f"- **Plugins that work:** {share(len(plugins) - len(broken), len(plugins))}. Each is installed from")
    print("  its marketplace with every part, or the person is told at the install what has no effect.")
    print("- **Not tested:** whether a model does good work with them, or finds the right one among hundreds")
    print("  (then its list has every name, and descriptions of those used last), what their hooks and servers")
    print("  do, and scripts beyond their `--help`.")
    rights = sum("allowed-tools" in row[8].split(",") for row in skills)
    print(f"- **Without effect in this version:** `allowed-tools`, which {rights} of the skills have. The person")
    print("  is told so when such a skill is used, and is asked as usual.")

    if bad or broken or places:
        print("\n## What doesn't work\n\n| Name | What happens | Why |\n|---|---|---|")
    for name, what in [*bad.items(), *broken.items()]:
        print(f"| {name} | {cell(what)} | {cell(known.get(name, '**New.** Nobody has looked into it yet.'))} |")
    for place, count in places.items():
        why = known.get(place, "**New.** Nobody has looked into it yet.")
        print(f"| Skills in `{place}` | {count} aren't offered as they should be | {cell(why)} |")

    sources("skills", rows(HERE / "skills.tsv"), bad)
    sources("plugins", rows(HERE / "plugins.tsv"), broken)


main()
