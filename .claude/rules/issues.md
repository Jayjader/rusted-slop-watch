# Tickets: GitHub Issues

Work is tracked in the issues of `Jayjader/rusted-slop-watch`. The `ticket-rules` skill applies these
rules end to end.

## Before filing

Search first: `gh issue list -R Jayjader/rusted-slop-watch --state all --search "<words>"`. An open issue
on the same subject gets a comment, not a twin.

## A good ticket

- **English**, readable in one minute. The title says the outcome or the symptom, not the
  activity: `Watch reboots in a loop when the RTC does not answer`, `Wake up on a button press`.
- **One subject per issue.** Two problems found together are two issues that link each other.
- **Kind** as a label: `bug`, `enhancement`, `documentation`
  (`gh label list -R Jayjader/rusted-slop-watch`). Do not create labels unasked.
- **Done when**: checkboxes a person can verify, not implementation steps.
- Code references as `firmware/src/epd.rs:42` at a named commit (`branch@sha`), so they stay true.
- Facts and guesses are separate: what was seen or read in the code, then what is assumed.

## Templates

**Bug**

```markdown
## What happens
<symptom, error verbatim>

## Expected
<…>

## Steps to reproduce
1. …

## Where
<Watchy revision, USB or battery, how often; serial log if any>

## Investigation
Read at <branch>@<sha>. Verdict: Confirmed | Likely | Not found.
- <file:line> — <what it does>

## Done when
- [ ] …
```

**Feature / task**

```markdown
## Why
<the need, who has it>

## What
<the change, as behavior seen from outside>

## Done when
- [ ] …

## Notes
<constraints, links, files likely touched>
```

## Writing to GitHub

Creating, closing or commenting an issue is visible on GitHub: show the title and a short
preview and get the user's go first. In the PR that solves it: `Closes #n`. GitHub closes the issue only
when that commit reaches `main`, so one solved on `axel/main` stays open until then.
