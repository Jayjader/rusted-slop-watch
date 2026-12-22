#!/usr/bin/env node
/**
 * Branch inventory and deletion helper for the branch-cleanup skill.
 *
 * Deterministic parts only: this script collects facts about every remote branch of one
 * repo and deletes the branches a human approved. Deciding whether a branch's work is
 * "somewhere else" in a form the facts cannot prove (rewritten, re-implemented) is the
 * skill's job, not this script's.
 *
 *   node branch-inventory.mjs inventory <repo-dir> [--out <file.json>] [--recent-days 14]
 *   node branch-inventory.mjs delete <inventory.json> <names.txt> [--yes]
 *   node branch-inventory.mjs tickets <repo-dir> 12 [34 …]   GitHub issue state of each number (JSON)
 *
 * inventory: `git fetch --prune`, then for every remote branch except the default one:
 *   PRs (open / merged / closed) from `gh`, last author and date, the commits not on the
 *   default branch, and for each of them whether a patch-equivalent commit exists on the
 *   default branch or on another feature / release branch (patch-id, so cherry-picks and
 *   rebases count). It also checks whether merging the branch into the default branch
 *   would change nothing (`git merge-tree`; catches squash merges) and which of the files
 *   the branch touches are still different on the default branch, and greps the default
 *   branch's log for the issue refs (#12) of the branch's commits.
 *   Prints a summary per verdict on stderr and writes the full JSON to --out (or stdout).
 *
 * delete: deletes the branches listed in names.txt (one per line, `#` comments allowed),
 *   each only if its tip is still the sha recorded by the inventory
 *   (`git push --force-with-lease=<ref>:<sha> origin :<ref>`, atomic on GitHub's side),
 *   it has no open PR and is not protected. Without --yes it only prints what it would do.
 *   Appends name, sha and a restore command to deleted-<date>.tsv next to the inventory.
 */

import { execFileSync } from 'node:child_process';
import { appendFileSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';

const args = process.argv.slice(2);
const cmd = args[0];
const flag = (name, def) => {
  const i = args.indexOf(name);
  return i === -1 ? def : args[i + 1];
};
const has = (name) => args.includes(name);

function run(bin, argv, opts = {}) {
  return execFileSync(bin, argv, {
    encoding: 'utf8',
    maxBuffer: 1 << 30,
    stdio: ['pipe', 'pipe', opts.quiet ? 'ignore' : 'pipe'],
    ...opts,
  });
}
function tryRun(bin, argv, opts = {}) {
  try {
    return { ok: true, out: run(bin, argv, { ...opts, quiet: true }) };
  } catch (e) {
    return { ok: false, out: e.stdout?.toString() ?? '', code: e.status };
  }
}
const log = (...m) => console.error(...m);

// Branches whose commits count as "kept somewhere" besides the default branch.
const KEEPER_PATTERN = /^(feature|release|rc|hotfix)\/|\/main$/;
// Someone's own main (`axel/main`) on a shared repo: long-lived, never listed for deletion.
const PERSONAL_MAIN = /\/main$/;
// GitHub issue refs: `#12` in a commit subject, `12-foo` / `issue-12` in a branch name.
const TICKET = /(?<![\w&])#\d+\b/g;

function patchIds(git, range) {
  // "patchid commit" per non-merge commit of the range.
  const patches = tryRun('git', [...git, 'log', '--no-merges', '-p', '--format=commit %H', range]);
  if (!patches.ok || !patches.out.trim()) return [];
  const out = run('git', [...git, 'patch-id', '--stable'], { input: patches.out });
  return out
    .trim()
    .split('\n')
    .filter(Boolean)
    .map((l) => {
      const [pid, sha] = l.split(' ');
      return { pid, sha };
    });
}

function inventory() {
  const dir = resolve(args[1] ?? '.');
  const git = ['-C', dir];
  const recentDays = Number(flag('--recent-days', 14));

  log(`fetching ${dir}…`);
  run('git', [...git, 'fetch', '--prune', '--quiet', 'origin']);

  const nwo = JSON.parse(run('gh', ['repo', 'view', '--json', 'nameWithOwner,defaultBranchRef'], { cwd: dir }));
  const repo = nwo.nameWithOwner;
  const base = nwo.defaultBranchRef.name;
  const baseRef = `origin/${base}`;
  const baseTree = run('git', [...git, 'rev-parse', `${baseRef}^{tree}`]).trim();

  const remote = JSON.parse(
    `[${run('gh', ['api', '--paginate', `repos/${repo}/branches`, '-q', '.[] | {name, sha: .commit.sha, protected}'])
      .trim()
      .split('\n')
      .filter(Boolean)
      .join(',')}]`
  );

  const prs = JSON.parse(
    run('gh', [
      'pr', 'list', '-R', repo, '--state', 'all', '--limit', '5000',
      '--json', 'number,state,headRefName,headRefOid,mergedAt,closedAt,title,url,headRepositoryOwner,author',
    ])
  ).filter((p) => p.headRepositoryOwner?.login === repo.split('/')[0]);
  const prsByBranch = new Map();
  for (const p of prs) {
    if (!prsByBranch.has(p.headRefName)) prsByBranch.set(p.headRefName, []);
    prsByBranch.get(p.headRefName).push(p);
  }

  log('indexing patch ids of the default branch…');
  const onBase = new Map(patchIds(git, baseRef).map(({ pid, sha }) => [pid, sha]));
  const keepers = remote.filter((b) => b.name !== base && KEEPER_PATTERN.test(b.name)).map((b) => b.name);
  const onKeeper = new Map(); // pid -> [{branch, sha}]
  for (const k of keepers) {
    for (const { pid, sha } of patchIds(git, `${baseRef}..origin/${k}`)) {
      if (!onKeeper.has(pid)) onKeeper.set(pid, []);
      onKeeper.get(pid).push({ branch: k, sha });
    }
  }

  const now = Date.now();
  const branches = [];
  for (const b of remote) {
    if (b.name === base || PERSONAL_MAIN.test(b.name)) continue;
    const ref = `origin/${b.name}`;
    const [author, email, date] = run('git', [...git, 'log', '-1', '--format=%an%x09%ae%x09%cI', ref]).trim().split('\t');
    const ageDays = Math.floor((now - Date.parse(date)) / 86400000);
    const branchPrs = (prsByBranch.get(b.name) ?? []).map((p) => ({
      number: p.number, state: p.state, url: p.url, title: p.title,
      author: p.author?.login, headSha: p.headRefOid, mergedAt: p.mergedAt, closedAt: p.closedAt,
    }));
    const open = branchPrs.filter((p) => p.state === 'OPEN');
    const merged = branchPrs.filter((p) => p.state === 'MERGED');

    // No common history (an orphan branch: a bot's state store, gh-pages…): nothing to compare
    // with the default branch, so it is listed and never proposed.
    const mb = tryRun('git', [...git, 'merge-base', baseRef, ref]);
    if (!mb.ok) {
      const verdict = open.length ? 'open_pr' : b.protected ? 'protected' : 'unrelated';
      branches.push({
        name: b.name, sha: b.sha, protected: b.protected, verdict, evidence: 'unrelated',
        author, email, lastCommit: date, ageDays, prs: branchPrs,
        mergeBase: null, ahead: Number(run('git', [...git, 'rev-list', '--count', ref]).trim()), uncovered: 0,
        mergeIsNoop: false, mergeConflicts: false,
        filesTouched: 0, filesStillDifferent: [], filesStillDifferentCount: 0,
        tickets: [], ticketsOnBase: {}, commits: [],
      });
      continue;
    }
    const ancestor = tryRun('git', [...git, 'merge-base', '--is-ancestor', ref, baseRef]).ok;
    const mergeBase = mb.out.trim();

    // Commits not on the default branch, and where an equivalent lives.
    const unique = patchIds(git, `${baseRef}..${ref}`).map(({ pid, sha }) => {
      const subject = run('git', [...git, 'log', '-1', '--format=%s', sha]).trim();
      const keptOn = (onKeeper.get(pid) ?? []).filter((k) => k.branch !== b.name);
      return {
        sha, subject,
        onBase: onBase.get(pid) ?? null,
        onKeeper: keptOn.map((k) => `${k.branch}@${k.sha.slice(0, 8)}`),
      };
    });
    const uncovered = unique.filter((c) => !c.onBase && c.onKeeper.length === 0);
    const mergeCommitsOnly =
      unique.length === 0 && !ancestor && run('git', [...git, 'rev-list', '--count', `${baseRef}..${ref}`]).trim() !== '0';

    // Would merging change anything? Catches squash merges and re-applied work.
    // Exit 0 = clean merge, 1 = conflicts (the first line is still the tree), anything else = error.
    const mt = tryRun('git', [...git, 'merge-tree', '--write-tree', '--name-only', '--no-messages', baseRef, ref]);
    const mergeIsNoop = mt.ok && mt.out.split('\n')[0].trim() === baseTree;

    // Files the branch touched, and which of them still differ from the default branch.
    const touched = run('git', [...git, 'diff', '--name-only', mergeBase, ref]).trim().split('\n').filter(Boolean);
    const stillDifferent = touched.length
      ? run('git', [...git, 'diff', '--name-only', baseRef, ref, '--', ...touched]).trim().split('\n').filter(Boolean)
      : [];

    // GitHub issue refs from the branch name and its own commits, and whether the default branch mentions them.
    const tickets = [...new Set([...(b.name.match(TICKET) ?? []), ...unique.flatMap((c) => c.subject.match(TICKET) ?? [])]
      .map((t) => t))];
    const ticketsOnBase = Object.fromEntries(
      tickets.map((t) => [
        t,
        run('git', [...git, 'log', baseRef, '-i', '--grep', `${t}\\b`, '--format=%h %s', '-n', '5']).trim().split('\n').filter(Boolean),
      ])
    );

    // What the facts alone say; `recent` then overrides it, so live work is never proposed.
    let evidence;
    if (ancestor || merged.some((p) => p.headSha === b.sha)) evidence = 'merged';
    else if (mergeIsNoop || (unique.length > 0 && uncovered.length === 0) || mergeCommitsOnly) evidence = 'absorbed';
    else evidence = 'review';

    let verdict;
    if (open.length) verdict = 'open_pr';
    else if (b.protected) verdict = 'protected';
    else if (ageDays < recentDays) verdict = 'recent';
    else verdict = evidence;

    branches.push({
      name: b.name, sha: b.sha, protected: b.protected, verdict, evidence,
      author, email, lastCommit: date, ageDays,
      prs: branchPrs,
      mergeBase, ahead: unique.length, uncovered: uncovered.length,
      mergeIsNoop, mergeConflicts: !mt.ok && mt.code === 1,
      filesTouched: touched.length, filesStillDifferent: stillDifferent.slice(0, 50), filesStillDifferentCount: stillDifferent.length,
      tickets, ticketsOnBase,
      commits: unique,
    });
  }

  const order = ['merged', 'absorbed', 'review', 'recent', 'open_pr', 'protected', 'unrelated'];
  branches.sort((a, b) => order.indexOf(a.verdict) - order.indexOf(b.verdict) || a.author.localeCompare(b.author) || a.name.localeCompare(b.name));
  const result = { repo, dir, base, generatedAt: new Date().toISOString(), recentDays, keepers, branches };

  const out = flag('--out');
  if (out) writeFileSync(out, JSON.stringify(result, null, 2));
  else process.stdout.write(JSON.stringify(result, null, 2));

  log(`\n${repo}: ${branches.length} branches besides ${base}`);
  for (const v of order) {
    const list = branches.filter((x) => x.verdict === v);
    if (!list.length) continue;
    log(`\n${v} (${list.length})`);
    for (const x of list) {
      const pr = x.prs.map((p) => `#${p.number} ${p.state.toLowerCase()}`).join(', ') || 'no PR';
      const ev = x.verdict === x.evidence ? '' : `, facts: ${x.evidence}`;
      log(`  ${x.name}  [${x.author}, ${x.ageDays}d, ${pr}, ${x.uncovered}/${x.ahead} commits uncovered${x.mergeIsNoop ? ', merge is a no-op' : ''}${ev}]`);
    }
  }
  if (out) log(`\nJSON: ${out}`);
}

function del() {
  const invPath = resolve(args[1]);
  const inv = JSON.parse(readFileSync(invPath, 'utf8'));
  const names = readFileSync(resolve(args[2]), 'utf8')
    .split('\n').map((l) => l.replace(/#.*/, '').trim()).filter(Boolean);
  const yes = has('--yes');
  const git = ['-C', inv.dir];
  const byName = new Map(inv.branches.map((b) => [b.name, b]));

  // Re-read the live state: a push or a new PR since the inventory cancels that branch.
  const openNow = new Set(
    JSON.parse(run('gh', ['pr', 'list', '-R', inv.repo, '--state', 'open', '--limit', '1000', '--json', 'headRefName']))
      .map((p) => p.headRefName)
  );
  const logPath = join(dirname(invPath), `deleted-${new Date().toISOString().slice(0, 10)}.tsv`);
  let done = 0;
  const skipped = [];
  for (const name of names) {
    const b = byName.get(name);
    if (!b) { skipped.push([name, 'not in the inventory']); continue; }
    if (name === inv.base) { skipped.push([name, 'default branch']); continue; }
    if (b.protected) { skipped.push([name, 'protected']); continue; }
    if (b.verdict === 'unrelated') { skipped.push([name, 'no common history with the default branch']); continue; }
    if (openNow.has(name)) { skipped.push([name, 'has an open PR now']); continue; }
    const ref = `refs/heads/${name}`;
    if (!yes) { log(`would delete ${name} @ ${b.sha.slice(0, 8)}`); continue; }
    const r = tryRun('git', [...git, 'push', '--quiet', `--force-with-lease=${ref}:${b.sha}`, 'origin', `:${ref}`]);
    if (!r.ok) { skipped.push([name, 'push refused (tip moved since the inventory, or already gone)']); continue; }
    appendFileSync(logPath, `${inv.repo}\t${name}\t${b.sha}\tgit -C ${inv.dir} push origin ${b.sha}:refs/heads/${name}\n`);
    done++;
  }
  log(yes ? `deleted ${done}/${names.length} in ${inv.repo}` : `dry run: ${names.length - skipped.length} would be deleted (pass --yes)`);
  for (const [n, why] of skipped) log(`  skipped ${n}: ${why}`);
  if (yes && done) log(`restore commands: ${logPath}`);
}

async function tickets() {
  // GitHub issue numbers of one repo: state and title, through gh.
  const dir = args[1];
  const nums = args.slice(2).map((s) => s.replace(/^#/, ''));
  const out = {};
  for (const n of nums) {
    const r = tryRun('gh', ['issue', 'view', n, '--json', 'number,title,state,stateReason,closedAt,url'], { cwd: dir });
    out[`#${n}`] = r.ok ? JSON.parse(r.out) : { error: 'not found' };
  }
  process.stdout.write(JSON.stringify(out, null, 2) + '\n');
}

if (cmd === 'inventory') inventory();
else if (cmd === 'delete') del();
else if (cmd === 'tickets') await tickets();
else {
  log('usage: branch-inventory.mjs inventory <repo-dir> [--out f.json] [--recent-days N]\n       branch-inventory.mjs delete <inventory.json> <names.txt> [--yes]\n       branch-inventory.mjs tickets <repo-dir> 12 [34 …]');
  process.exit(2);
}
