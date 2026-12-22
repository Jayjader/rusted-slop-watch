---
name: worktree-cleanup
description: "List the git worktrees and local branches left on this machine by old Claude Code / Cursor sessions or by hand (`.claude/worktrees/`, `.worktrees/`, scratchpad checkouts, branches whose PR is merged) in this repo, show what each one still holds (uncommitted changes, unpushed commits, merged or not, running process, size), and remove only the worktrees and branches a human approves. Use when someone wants to clean up, prune or free disk from old / unused / leftover worktrees or local branches, after a PR is merged, asks which worktrees or branches can be deleted, or runs /worktree-cleanup."
allowed-tools: Read, Grep, Glob, Bash(git:*), Bash(gh:*), Bash(node:*), Bash(du:*), Bash(lsof:*)
---

# Worktree cleanup — evidence first, a human says remove

Every agent session leaves worktrees behind: the session's own (`.claude/worktrees/<name>`), the
checkouts it made of the repo (`.worktrees/12-export`, `<session>/.worktrees/<repo>`,
`/private/tmp/…/scratchpad/wt/<repo>`), Cursor's. Each one is a full copy of the sources, often
with a Rust `target` folder and ESP-IDF's `.embuild`: a few hundred MB to several GB each. It also holds
its branch: `git checkout <branch>` elsewhere then fails with "already checked out".

Their **local branches** stay too, worktree or not: after a squash merge GitHub deletes the remote
branch, but the local one keeps commits that no remote has.

This skill lists them with what each still holds, and removes only what the human approves by
path or branch id. It works on **this machine only**; remote branches are `/branch-cleanup`.

**Language.** Talk to the user in their language (English or French). Paths, branch names and
commit subjects stay as they are.

**Hard rules.**
- **Nothing is removed without an explicit "ok" from the human in this conversation**, for that
  list. A "go" for one batch does not cover the next one.
- Only `safe` and `missing` worktrees and `merged` branches are ever proposed. Never propose the main checkout of a
  repo, this session's own worktree (`current`), a worktree a process runs in (`in_use`: another
  Claude or Cursor session, a dev server, an emulator), a `locked` one, one with uncommitted
  changes (`dirty`), unpushed work (`unpushed`), recent activity (`recent`), or one that holds
  other worktrees (`contains_worktrees`).
- Remove only through the script's `remove` command. It re-checks HEAD, cleanliness, nested
  worktrees and running processes, uses `git worktree remove` **without `--force`**, and logs a
  restore command for each one. Never `rm -rf` a worktree, never `git worktree remove --force`.
- Removing a worktree also deletes its **ignored** files: `firmware/target`,
  `firmware/.embuild`, and any `*.bin`, **a backup of the stock firmware included**. These are normally copies made by the session; say so once in step 3, so a human who kept something there by hand can object.
- A worktree of the Claude desktop app's session: removing it under a live session breaks that
  session. `in_use` catches a running one; an archived session's worktree is fine to remove (the
  app's own cleanup does the same).

## Step 1. Inventory (facts, no judgment)

Run from this session's directory; it finds the main checkout by itself, even from a worktree:

```bash
node .claude/skills/worktree-cleanup/scripts/worktree-inventory.mjs \
  inventory --out <scratchpad>/worktrees.json [--recent-days 2] [--keep <path>]…
```

**Check before a new task**: `--quick` skips the fetch and
the sizes, about 12 s instead of 40. It still reads the PRs (one `gh` call per repo, in
parallel): without them a squash-merged branch looks like unpushed work. Nothing `safe`,
`missing` or `merged` → say nothing. Otherwise one line ("12 worktrees and 38 merged branches
can go. Clean them now?") and wait. On a yes, re-run
the full inventory (sizes for step 3), then go on to step 3.

`--keep <path>`: a worktree the user said to keep, or the folder of another session you
know is active. `--no-fetch` skips `git fetch --prune` (offline), `--no-size` skips `du` (it can
take a minute on big checkouts). About 40 s for ~70 worktrees with sizes.

Per worktree it records: repo, path, branch or detached HEAD, uncommitted changes (tracked and
untracked, ignored files excluded), commits that no remote ref has (`localOnly`) and of those the
ones with no patch-equivalent on the default branch (`uniqueCommits`), whether HEAD is in the
default branch, the branch's PRs, the processes whose cwd is inside it, the worktrees nested in
it, last activity and size. `verdict`, first match wins:

| verdict | meaning | proposed? |
|---|---|---|
| `current` | this session runs inside it (or `--keep`) | no |
| `locked` | `git worktree lock`ed | no |
| `in_use` | a process has its cwd inside: a Claude / Cursor session, a shell, `qemu` (an emulator), a dev server | no |
| `dirty` | uncommitted or untracked files | no |
| `unpushed` | commits no remote has and main does not contain (on a detached HEAD: lost on removal) | no |
| `recent` | git activity in the last `--recent-days` (2) | no |
| `contains_worktrees` | other worktrees live inside its folder; removing it would delete them | no, the nested ones first |
| `missing` | the folder is already gone; only git's record is left (`git worktree prune`) | yes |
| `safe` | clean, nothing unpushed, idle; `evidence` says why: `in_base` (HEAD is in main), `pr_merged` (HEAD is a merged PR's head: a squash merge leaves its commits on no remote, and such a worktree skips `recent`), `pushed` (on a remote branch), `cherry_picked` | yes |

**Local branches** that no worktree has checked out (outside the default branch, `feature/*` and a personal `<name>/main`)
are in `branches`, each with an id `<repo>:<branch>`:

| verdict | meaning | proposed? |
|---|---|---|
| `merged` | its tip is in main (`in_base`) or is the head of a merged PR (`pr_merged`) | yes |
| `kept` | anything else; `reason` says why: an open PR, a PR merged before the branch moved, commits on no remote and no PR, pushed with no PR | no |

`recent` reads the worktree's git metadata (index, HEAD, reflog). Anything that runs git there
bumps it — an IDE, a shell prompt, another session's `git status`, an earlier inventory without
this script's guard. Treat it as "maybe active", not as proof of work.

## Step 2. Look at what is kept (only if asked, or if a kept one looks abandoned)

The script never proposes `dirty` or `unpushed`. If one of them is clearly old (idle a week or
more) and big, look before the summary, read-only:

- `dirty`: `git -C <path> status --short` and `git -C <path> diff --stat`. A lockfile, a
  generated file or `.DS_Store` alone is noise; real code is work to keep.
- `unpushed`: the `localOnly` subjects in the JSON, then `git -C <path> log --oneline @{u}..` if
  it has an upstream. A branch whose PR was squash-merged shows its commits as unpushed: check
  `prs` (a `MERGED` PR on that branch) before calling it work.

Write one line per such worktree for step 3 ("63 commits on `feat/export-csv`, no PR: to
push or keep"). Never commit, push, stash or reset in someone else's worktree to "make it safe".

## Step 3. Present, then wait

One message, grouped. Show paths shortened from the repo root (`.claude/worktrees/x`,
`/private/tmp/…/scratchpad/wt/api`):

- **To remove** — `safe`: per repo, path, branch, idle days, `evidence`, size; then the total
  disk freed.
- **Already gone** — `missing`: a count and the repos (`git worktree prune` only).
- **Merged branches** — `merged` branches: per repo, a count and the branch names with their PR
  number (or "in main"); no size, a branch costs nothing on disk but clutters `git branch`.
- **Kept** — every other verdict and the `kept` branches, one line each with why (the process name for `in_use`, the
  number of changed files or commits, the nested worktrees). Nothing forgotten.

Then ask which ones to remove (e.g. "all the safe and missing ones, except X"). On a phone, offer
the likely answers as buttons. Wait. Do not remove on silence or on a vague "ok go" that does
not say which group, unless only one group was proposed.

## Step 4. Remove what was approved

Write the approved worktree paths and branch ids (`<repo>:<branch>`), one per line and exactly
as the JSON has them, to `<scratchpad>/remove.txt`. Dry run first, then for real:

```bash
node .claude/skills/worktree-cleanup/scripts/worktree-inventory.mjs \
  remove <scratchpad>/worktrees.json <scratchpad>/remove.txt
node .claude/skills/worktree-cleanup/scripts/worktree-inventory.mjs \
  remove <scratchpad>/worktrees.json <scratchpad>/remove.txt --yes [--delete-branch]
```

`--delete-branch` (only if the human asked to drop the local branches too) deletes the local
branch after its worktree, and only when its tip is on a remote ref, in the default branch, or a
merged PR's head. A branch id deletes that branch only if it is `merged`, still at the tip the
inventory recorded, and checked out nowhere now.
The script skips a worktree whose HEAD moved, that has changes now, that a process entered, or
that still holds a nested worktree, and says why. Report removed / skipped counts, the disk
freed, and the path of `removed-<date>.tsv` (next to the inventory): one `git worktree add`
command per worktree to get it back.

A `contains_worktrees` parent whose nested worktrees were all removed: run step 1 again; it
becomes `safe` or whatever else it is, and goes through step 3 like any other.
