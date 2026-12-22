---
name: branch-cleanup
description: "List the stale remote branches of this repo, find out whether their work already lives on main (merged PR, cherry-pick, squash, re-implementation, issue closed), present the evidence per branch, and delete only the branches the user approves. Use when someone wants to clean up, prune or close old / leftover / merged branches on GitHub, asks which branches can be deleted, or runs /branch-cleanup. Local branches and worktrees are /worktree-cleanup."
allowed-tools: Read, Grep, Glob, Bash(git:*), Bash(gh:*), Bash(node:*), Bash(rg:*)
---

# Branch cleanup — evidence first, the user says delete

Remote branches pile up: PRs merged before auto-delete was on, branches pushed to after their
merge, experiments, work cherry-picked or redone elsewhere. This skill sorts them by **where
their work lives today**, shows the evidence, and deletes only what the user approves by name.

**Language.** Talk in the user's language. Branch names, commit subjects and anything posted to GitHub stay
as they are (English).

**Hard rules.**
- **Nothing is deleted without an explicit "ok" in this conversation**, for that list of
  branches. A "go" for one batch does not cover the next one.
- Never propose the default branch, someone's own `<name>/main` (e.g. `axel/main`), a protected branch, a branch with an open PR, or a branch
  with a commit in the last 14 days (`recent`). They are listed for information only.
- Delete only through the script's `delete` command: it refuses a branch whose tip moved since
  the inventory, and logs a restore command for each one.
- Two people share this repo: propose only branches whose commits are the user's own. List the
  others under **Kept**, with their author.

## Step 1. Inventory (facts, no judgment)

```bash
node .claude/skills/branch-cleanup/scripts/branch-inventory.mjs \
  inventory . --out <scratchpad>/branches.json [--recent-days 14]
```

It fetches with `--prune`, then for every remote branch records: PRs (all states), last author
and date, the commits not on the default branch with, for each, a patch-equivalent commit on the
default branch (`onBase`) or on a `feature/ release/ rc/ hotfix/` branch (`onKeeper`), whether
merging the branch into the default branch would change nothing (`mergeIsNoop`, catches squash
merges), and the GitHub issue refs (`#12`) of its commits with the default-branch commits that
mention them (`ticketsOnBase`).

| verdict | meaning | proposed for deletion? |
|---|---|---|
| `merged` | tip is in the default branch, or is exactly the head a merged PR shipped | yes |
| `absorbed` | every own commit has an equivalent on main / a keeper branch, or the merge is a no-op | yes, with the covering commit |
| `review` | some work is not found by the facts | only after step 2 |
| `recent` | a commit in the last N days | no |
| `open_pr`, `protected` | — | no |
| `unrelated` | no common history with the default branch (orphan branch, e.g. `gh-pages`) | no |

`filesStillDifferent` compares with today's default branch: a file listed there is **not**
proof that the branch's change is missing.

## Step 2. Investigate the `review` branches

Stop at the first proof and write it down (a sha on main, a `file:line`, an issue state):

1. **Issue.** `ticketsOnBase` non-empty: read those commits (`git show --stat <sha>`). Issue
   state: `node .claude/skills/branch-cleanup/scripts/branch-inventory.mjs tickets . 12 34`
   (`CLOSED` + `COMPLETED` → shipped somewhere, `NOT_PLANNED` → abandoned). A closed issue
   alone is not proof; still check 2.
2. **The change itself.** `git show --stat <sha>`, then pick what it adds (a
   function, a route, a test name) and `git grep <word> origin/<base>`. Found with
   the same intent → **superseded** (cite `file:line`).
3. **History.** A closed-unmerged PR: `gh pr view <n> -R Jayjader/rusted-slop-watch --comments`.
4. Nothing found → **unique work**: never proposed.

Classify each as `superseded`, `abandoned`, `unique` or `unsure`.

## Step 3. Present, then wait

One message, newest first in each group:

- **Safe** — `merged` + `absorbed`: count, then names (with PR or covering commit).
- **Superseded / abandoned** — name, age, proof.
- **Kept** — everything else and why, so nothing looks forgotten.

Ask which groups or branches to delete; offer the likely answers as buttons. Wait.

## Step 4. Delete what was approved

Approved names, one per line, in `<scratchpad>/delete.txt`. Dry run, then for real:

```bash
node .claude/skills/branch-cleanup/scripts/branch-inventory.mjs \
  delete <scratchpad>/branches.json <scratchpad>/delete.txt
node .claude/skills/branch-cleanup/scripts/branch-inventory.mjs \
  delete <scratchpad>/branches.json <scratchpad>/delete.txt --yes
```

Report deleted / skipped counts and the path of `deleted-<date>.tsv` (one restore command per
branch). Then `git fetch --prune`.
