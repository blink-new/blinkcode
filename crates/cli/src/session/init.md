The person wants an AGENTS.md for this project: what every coding agent is told at the start of each session here. It takes room in every request, so each line has to be worth it.

Find out first:
- Which instructions are there already: AGENTS.md, CLAUDE.md, and those for other tools, such as .cursorrules or .github/copilot-instructions.md.
- How the project is built, tested, checked and started, and how one single test runs. Take the commands from its manifests, scripts, README and CI, not from habit. Run those that are quick and change nothing, to see that they work.
- How its parts fit together, where somebody has to read several files to see that, and which of its rules differ from what is usual.

Then:
- If there is neither an AGENTS.md nor a CLAUDE.md, write AGENTS.md in the top folder of the project. At most 60 lines: the commands first, then how the parts fit together, then its rules and traps. No advice that is good everywhere, no list of files that anybody can see, and nothing that you didn't find in the project.
- If there is one, don't change it yet. Compare it with the project, show which lines you would add, correct or take out and why, and ask whether to do it. Change it only after a yes. If nobody can be asked, leave it as it is and end with what you propose.
- If the project is still empty, write nothing. Say so, and say that `/init` is worth it once there is something.

End with one or two sentences on what an agent knows now that it didn't know before.
