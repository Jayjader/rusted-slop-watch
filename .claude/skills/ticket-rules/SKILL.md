---
name: ticket-rules
description: "Turn what the user describes (a bug they hit, a feature or task they want) into one clear GitHub issue on Jayjader/rusted-slop-watch, following the ticket rules in .claude/rules/issues.md: interview, look for an existing issue, check against the code, preview, then file. Stops at the issue: no fix, no branch, no PR. Use when someone wants to report a bug, open / write / file a ticket or an issue, note a feature for later, or runs /ticket-rules — including from a phone over Remote Control."
argument-hint: "<what, in a few words>"
allowed-tools: Read, Grep, Glob, Bash(rg:*), Bash(git:*), Bash(gh issue list:*), Bash(gh issue view:*), Bash(gh label list:*)
---

# Ticket — from a conversation to a GitHub issue

The user describes something, maybe from their phone. Ask only what you need, check it against the
code, and file one good issue that follows [the ticket rules](../../rules/issues.md). **The
issue is the deliverable: never write a fix, a branch or a PR here**, even a one-liner; offer it
as a next step once the issue exists.

**Language.** Talk in the user's language. The issue is written in English.

**Phone etiquette.** One question per message when possible, answerable in a word or a tap
(offer likely answers). No long code excerpts in chat: two sentences of findings, the detail
goes in the issue.

## Step 1. Interview — just enough to search

From `$ARGUMENTS` and what the user wrote, get:

1. **Kind** — bug, feature or task. Usually obvious; ask only if not.
2. **Bug**: what they did, expected, saw (error verbatim), where (which watch revision, USB or battery) and how often, with the serial log if there is one.
   **Feature / task**: the need behind it and what "done" looks like to them.

Do not ask what the code can answer. Stop as soon as you can name the screen or command and
the symptom or need.

## Step 2. Already filed?

```bash
gh issue list -R Jayjader/rusted-slop-watch --state all --search "<2-4 distinctive words>"
```

An open issue on the same subject is not filed again: name it and propose a comment with what
is new. A closed one: say so and ask (regression? reopen?).

## Step 3. Check against the code

Read the repo at the branch the work starts from (`git fetch`, then `origin/main` or `origin/axel/main`, or the
checkout if it is clean and on it); record `branch@sha`.

- **Bug**: find the path from the user action to the symptom. Verdict **Confirmed** (you can
  show `file:line` → `file:line`), **Likely** (plausible, say what would prove it) or **Not
  found** (say what was ruled out). Never invent a cause. What only the watch can show is
  an assumption: say so, and never flash one to find out.
- **Feature / task**: find where it would live (files, existing similar code) and anything
  that makes it bigger than it sounds. Put it in Notes.

Tell the user in two or three sentences what you found and how sure you are.

## Step 4. File the issue

Draft `<scratchpad>/issue.md` with the template of its kind from the rules, title per the
rules, label if the repo has one that fits. Show the user the title and a short preview, ask
whether to file it, and on their go:

```bash
gh issue create -R Jayjader/rusted-slop-watch --title "<title>" --body-file <scratchpad>/issue.md [--label <kind>]
```

## Step 5. Close

The issue link, and one question: start the work now (here, on a branch and a PR, per CLAUDE.md) or later.

## Never

- Create or comment an issue without the user's go.
- Write a fix, branch, commit or PR inside this skill.
