# A broken Git folder after an undo

Up to version 0.1.5, this could happen: the agent ran a command that wrote over every file of the project, those in `.git` included, such as `find . -type f -exec sh -c 'echo gone > "$1"' _ {} \;`. `/undo` brought the project's files back, but it left Git's branches, index and reflog as the command had written them. Git then says `index file smaller than expected` or `unexpected line in .git/packed-refs`. And `blinkcode dare` said "all as before" without having looked at Git's folder.

**Your commits were never touched.** Git keeps them in files that such a command can't write to.

Later versions bring all of it back. One thing they don't see: a command that deletes single files in `.git/objects` while Git has packed others, because Git's own clean-up does the same.

Here is how to repair a folder that an earlier version left broken. Both ways were tried on damage that 0.1.5 had made, in a repository with loose objects and in one that is packed, as every clone is. What stands here about stashes, other branches, remotes and settings was tried on damage made with the same command by hand.

## With Blink Code

Blink Code keeps a copy of Git's folder from before the command. Update first, and don't start another session with the old version: it can replace that copy. Then, in the folder of the project:

1. `blinkcode --continue` opens the session in which it happened. Leave the prompt that waits there, with Ctrl+U.
2. `/redo` does what the command did to your files once more.
3. `/undo` takes it back, and now Git's folder comes back too, with every branch, tag and stash, the index and the reflog.

Save what you have changed since somewhere else before you do that.

## By hand

When the copy is gone, Git finds the commits. Names of branches are lost this way, so you give them again.

```sh
cp -R .git ../git-before-repair              # in case something goes wrong
rm -f .git/index .git/packed-refs .git/ORIG_HEAD .git/FETCH_HEAD
find .git/refs .git/logs -type f -delete
git fsck --lost-found                        # names the last commit of each line of work
git log -1 --format='%h  %ci  %s' <commit>   # says what each of them is
cat .git/HEAD                                # names the branch you were on, such as main
git update-ref refs/heads/main <commit>
git reset                                    # makes the index again, and leaves your files as they are
git status
```

- **A line like `WIP on main: 145e4e9 four` is a stash.** The branch stood on the commit that it names, here `145e4e9`, so take that one for the branch. `git stash store <commit>` puts the stash back into its list.
- Commits that you had replaced are named as well, so look at the date and the words.
- For another branch: `git branch <name> <commit>`.
- `git fetch` brings back the branches and tags of a remote.

**When Git says `key does not contain a section: gone`,** its settings were written over, too. That happens where no sandbox holds commands back, as on Windows. Then begin with the first two of these lines, and add your remote at the very end, before `git fetch`:

```sh
rm .git/config
git init                                     # makes new settings, and touches nothing else
git remote add origin <address>
```
