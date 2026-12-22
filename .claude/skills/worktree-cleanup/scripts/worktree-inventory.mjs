#!/usr/bin/env node
/**
 * Worktree inventory and removal helper for the worktree-cleanup skill.
 *
 * Deterministic parts only: this script collects facts about every linked git worktree of
 * the workspace repo and of its sibling code repos, and removes the worktrees a human
 * approved. Deciding what to do with a worktree that still holds work is the skill's job.
 *
 *   node worktree-inventory.mjs inventory [<repo-dir> …] [--root <workspace>] [--out <file.json>]
 *                                         [--recent-days 2] [--keep <path>]… [--no-size] [--no-fetch]
 *                                         [--no-gh] [--quick (= --no-fetch --no-size)] [--prs-json <file>]
 *   node worktree-inventory.mjs remove <inventory.json> <paths-or-branch-ids.txt> [--yes] [--delete-branch]
 *
 * Tests: node --test .claude/skills/worktree-cleanup/scripts/worktree-inventory.test.mjs
 *
 * inventory: with no <repo-dir>, scans --root (default: the workspace root this script lives
 *   in) and every direct child that is its own git clone. `git fetch --prune` per repo (skip
 *   with --no-fetch), then for every linked worktree (never the main checkout):
 *   branch / detached, HEAD sha, uncommitted changes (tracked + untracked, ignored files
 *   excluded), commits not on any remote ref and, of those, the ones with no patch-equivalent
 *   on the default branch, whether HEAD is in the default branch, the branch's PRs, the last
 *   activity (newest of the HEAD commit date and the worktree's index / HEAD files), whether a
 *   running process has its cwd inside it (lsof), locked / missing, size on disk.
 *   A worktree whose HEAD is the head of a MERGED PR is merged work, even when its commits are
 *   on no remote (squash merge, then the remote branch deleted).
 *   Also lists every local branch that no worktree has checked out (outside the default branch
 *   feature/* and a personal `<name>/main`): `merged` when its tip is in the default branch or is a MERGED PR's head,
 *   `kept` otherwise, with why (open PR, commits no remote has, pushed with no PR…).
 *   Prints a summary per verdict on stderr and writes the full JSON to --out (or stdout).
 *
 * remove: removes the worktrees listed in paths.txt (one path per line, `#` comments allowed),
 *   each only if it is still at the HEAD the inventory recorded, still clean, and no process
 *   runs inside it. Uses `git worktree remove` without --force, so git itself refuses a dirty
 *   one. A `missing` worktree is pruned instead. With --delete-branch, also deletes the local
 *   branch when its tip is on a remote ref, in the default branch, or a merged PR's head (never
 *   otherwise). A line `<repo>:<branch>` (a branch id of the inventory) deletes that local
 *   branch, only if it is `merged`, still at the tip the inventory recorded and checked out
 *   nowhere. Without --yes it only prints what it would do. Appends what it removed and a
 *   restore command to removed-<date>.tsv next to the inventory.
 */

import { execFile, execFileSync } from 'node:child_process';
import { appendFileSync, existsSync, readFileSync, readdirSync, realpathSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const args = process.argv.slice(2);
const cmd = args[0];
const flag = (name, def) => {
  const i = args.indexOf(name);
  return i === -1 ? def : args[i + 1];
};
const flags = (name) => args.flatMap((a, i) => (a === name && args[i + 1] ? [args[i + 1]] : []));
// --quick: no fetch, no size. Meant for the check before each new task. It still reads the PRs
// (one `gh` call per repo, in parallel): without them a squash-merged branch looks like unpushed
// work, and that is the most common thing left behind.
const has = (name) => args.includes(name) || (args.includes('--quick') && ['--no-fetch', '--no-size'].includes(name));
const positional = () => {
  const out = [];
  for (let i = 1; i < args.length; i++) {
    if (args[i].startsWith('--')) {
      if (['--root', '--out', '--recent-days', '--keep', '--prs-json'].includes(args[i])) i++;
      continue;
    }
    out.push(args[i]);
  }
  return out;
};

// --no-optional-locks semantics for every git call: `git status` must not rewrite a worktree's
// index, or the inventory itself would make every worktree look active.
process.env.GIT_OPTIONAL_LOCKS = '0';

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
    return { ok: false, out: e.stdout?.toString() ?? '', err: e.stderr?.toString() ?? '', code: e.status };
  }
}
const log = (...m) => console.error(...m);
const real = (p) => {
  try {
    return realpathSync(p);
  } catch {
    return resolve(p);
  }
};
const inside = (child, parent) => child === parent || child.startsWith(parent.endsWith(sep) ? parent : parent + sep);

// Ignored files that a removal may delete without asking: dependencies, build output, caches, and
// the copies `wt.sh` or a session makes (.env.local, config/, local.properties). Any other
// ignored file (a note, a dump, a script kept by hand) makes the worktree `ignored_files`.
const REGENERABLE = /^(node_modules|\.nuxt|\.output|\.nitro|dist|build|out|\.gradle|\.kotlin|\.cxx|Pods|DerivedData|xcuserdata|\.venv|venv|__pycache__|\.mypy_cache|\.ruff_cache|\.pytest_cache|\.cache|\.turbo|coverage|test-results|playwright-report|\.DS_Store|\.idea|\.vscode|\.env(\..*)?|config|local\.properties|captures|.*\.log|.*\.pyc|\.claude)\/?$/;

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
// <root>/.claude/skills/worktree-cleanup/scripts → <root>. In a worktree of the workspace repo,
// the main checkout (the real workspace root) is what holds the sibling clones.
function workspaceRoot() {
  const here = resolve(SCRIPT_DIR, '../../../..');
  const common = tryRun('git', ['-C', here, 'rev-parse', '--path-format=absolute', '--git-common-dir']);
  return common.ok ? dirname(common.out.trim()) : here;
}

function repoDirs(root) {
  const dirs = [root];
  for (const name of readdirSync(root).sort()) {
    const d = join(root, name);
    if (!statSync(d, { throwIfNoEntry: false })?.isDirectory()) continue;
    const top = tryRun('git', ['-C', d, 'rev-parse', '--show-toplevel']);
    if (top.ok && real(top.out.trim()) === real(d)) dirs.push(d);
  }
  return dirs;
}

function parseWorktrees(dir) {
  const out = run('git', ['-C', dir, 'worktree', 'list', '--porcelain']);
  const list = [];
  let cur = null;
  for (const line of out.split('\n')) {
    if (line.startsWith('worktree ')) {
      cur = { path: line.slice(9), branch: null, detached: false, locked: false, prunable: false, bare: false };
      list.push(cur);
    } else if (!cur) continue;
    else if (line.startsWith('HEAD ')) cur.head = line.slice(5);
    else if (line.startsWith('branch ')) cur.branch = line.slice(7).replace(/^refs\/heads\//, '');
    else if (line === 'detached') cur.detached = true;
    else if (line === 'bare') cur.bare = true;
    else if (line.startsWith('locked')) cur.locked = line.slice(7) || true;
    else if (line.startsWith('prunable')) cur.prunable = line.slice(9) || true;
  }
  return list;
}

// cwd of every running process, once: [{pid, command, cwd}]. A process inside a worktree
// (a Claude or Cursor session, a dev server, a shell) means it is in use.
function processCwds() {
  const r = tryRun('lsof', ['-a', '-d', 'cwd', '-n', '-P', '-Fpcn']);
  const out = [];
  let cur = null;
  for (const line of r.out.split('\n')) {
    if (line.startsWith('p')) out.push((cur = { pid: Number(line.slice(1)) }));
    else if (cur && line.startsWith('c')) cur.command = line.slice(1);
    else if (cur && line.startsWith('n')) cur.cwd = line.slice(1);
  }
  return out.filter((p) => p.cwd && p.pid !== process.pid && p.pid !== process.ppid);
}

function defaultBranch(git) {
  const head = tryRun('git', [...git, 'symbolic-ref', '--short', 'refs/remotes/origin/HEAD']);
  if (head.ok) return head.out.trim();
  for (const b of ['origin/main', 'origin/master']) if (tryRun('git', [...git, 'rev-parse', '--verify', '-q', b]).ok) return b;
  return null;
}

function mtime(p) {
  return statSync(p, { throwIfNoEntry: false })?.mtimeMs ?? 0;
}

function sizeKb(p) {
  const r = tryRun('du', ['-sk', p], { timeout: 60000 });
  return r.ok ? Number(r.out.split('\t')[0]) : null;
}

const ghAsync = (argv, cwd) =>
  new Promise((res) => execFile('gh', argv, { cwd, encoding: 'utf8', maxBuffer: 1 << 28 }, (err, out) => res(err ? null : out)));

// Every repo's PRs, fetched in parallel (one `gh pr list` per repo): {dir: [pr]}.
async function prsByDir(dirs) {
  // --prs-json <file>: a `gh pr list --json …` array used for every repo, instead of GitHub (tests).
  const fixture = flag('--prs-json');
  if (fixture) {
    const list = JSON.parse(readFileSync(fixture, 'utf8'));
    return Object.fromEntries(dirs.map((d) => [d, list]));
  }
  if (has('--no-gh')) return {};
  const pairs = await Promise.all(dirs.map(async (d) => {
    const nwo = await ghAsync(['repo', 'view', '--json', 'nameWithOwner', '-q', '.nameWithOwner'], d);
    if (!nwo) return [d, []];
    const out = await ghAsync(['pr', 'list', '-R', nwo.trim(), '--state', 'all', '--limit', '2000',
      '--json', 'number,state,headRefName,headRefOid,url,title'], d);
    try {
      return [d, out ? JSON.parse(out) : []];
    } catch {
      return [d, []];
    }
  }));
  return Object.fromEntries(pairs);
}

// The MERGED PR whose head is exactly this commit: the branch holds nothing the PR did not bring.
const mergedPrAt = (prs, branch, sha) => prs.find((p) => p.state === 'MERGED' && p.headRefName === branch && p.headRefOid === sha);

// Local branches no worktree has checked out, outside the default branch and release branches.
function localBranches({ dir, git, repoName, base, prs, checkedOut, now }) {
  const baseName = base?.replace(/^origin\//, '');
  const refs = run('git', [...git, 'for-each-ref', 'refs/heads', '--format=%(refname:short)%09%(objectname)%09%(committerdate:iso-strict)%09%(upstream:short)'])
    .split('\n').filter(Boolean);
  const out = [];
  for (const line of refs) {
    const [name, sha, date, upstream] = line.split('\t');
    if (checkedOut.has(name) || name === baseName || ['main', 'master'].includes(name) || name.startsWith('feature/') || name.endsWith('/main')) continue;
    const b = { id: `${repoName}:${name}`, repo: repoName, repoDir: dir, branch: name, sha, upstream: upstream || null, base, lastCommit: date || null };
    b.idleDays = date ? Math.max(0, Math.floor((now - Date.parse(date)) / 86400000)) : null;
    b.inBase = Boolean(base && tryRun('git', [...git, 'merge-base', '--is-ancestor', sha, base]).ok);
    const merged = mergedPrAt(prs, name, sha);
    const branchPrs = prs.filter((p) => p.headRefName === name);
    b.prs = branchPrs.map((p) => ({ number: p.number, state: p.state, url: p.url, title: p.title, headSha: p.headRefOid }));
    b.localOnlyCount = Number(tryRun('git', [...git, 'rev-list', '--count', sha, '--not', '--remotes']).out.trim() || 0);
    b.remoteBranchExists = tryRun('git', [...git, 'rev-parse', '--verify', '-q', `origin/${name}`]).ok;
    if (b.inBase) Object.assign(b, { verdict: 'merged', evidence: 'in_base' });
    else if (merged) Object.assign(b, { verdict: 'merged', evidence: 'pr_merged', mergedPr: merged.number });
    else {
      b.verdict = 'kept';
      const open = branchPrs.find((p) => p.state === 'OPEN');
      const mergedOther = branchPrs.find((p) => p.state === 'MERGED');
      b.reason = open ? `open PR #${open.number}`
        : mergedOther ? `PR #${mergedOther.number} merged, but the branch moved after it`
        : b.localOnlyCount ? `${b.localOnlyCount} commit(s) on no remote, no PR`
        : branchPrs.length ? `PR #${branchPrs[0].number} ${branchPrs[0].state.toLowerCase()}, not merged`
        : 'pushed, no PR';
    }
    out.push(b);
  }
  return out;
}

async function inventory() {
  const root = resolve(flag('--root', workspaceRoot()));
  const dirs = positional().length ? positional().map((d) => resolve(d)) : repoDirs(root);
  const recentDays = Number(flag('--recent-days', 2));
  const keep = [process.cwd(), ...flags('--keep')].map(real);
  const procs = processCwds();
  const now = Date.now();
  const worktrees = [];
  const branches = [];
  const prsOf = await prsByDir(dirs);

  for (const dir of dirs) {
    const git = ['-C', dir];
    const all = parseWorktrees(dir);
    const main = all[0];
    const linked = all.slice(1);
    const repoName = dir === root ? 'workspace' : dir.slice(root.length + 1);
    if (!has('--no-fetch')) tryRun('git', [...git, 'fetch', '--prune', '--quiet', 'origin']);
    const base = defaultBranch(git);
    const prs = prsOf[dir] ?? [];
    const checkedOut = new Set(all.map((w) => w.branch).filter(Boolean));
    const repoBranches = localBranches({ dir, git, repoName, base, prs, checkedOut, now });
    branches.push(...repoBranches);
    if (linked.length || repoBranches.length) log(`${repoName}: ${linked.length} linked worktree(s), ${repoBranches.length} other local branch(es)`);
    if (!linked.length) continue;
    const commonDir = run('git', [...git, 'rev-parse', '--path-format=absolute', '--git-common-dir']).trim();

    for (const w of linked) {
      const path = w.path;
      const rp = real(path);
      const entry = {
        repo: repoName, repoDir: dir, path, mainCheckout: main.path,
        branch: w.branch, detached: w.detached, head: w.head ?? null,
        locked: w.locked, missing: Boolean(w.prunable) || !existsSync(path),
        base,
      };
      entry.users = procs.filter((p) => inside(real(p.cwd), rp)).map((p) => ({ pid: p.pid, command: p.command }));
      entry.isCurrent = keep.some((k) => inside(k, rp));

      if (entry.missing) {
        Object.assign(entry, { dirty: [], dirtyCount: 0, localOnly: [], uniqueCommits: 0, prs: [], verdict: 'missing' });
        worktrees.push(entry);
        continue;
      }
      const wg = ['-C', path];
      const gitDir = real(run('git', [...wg, 'rev-parse', '--path-format=absolute', '--git-dir']).trim());
      const touched = Math.max(mtime(join(gitDir, 'index')), mtime(join(gitDir, 'HEAD')), mtime(join(gitDir, 'logs', 'HEAD')));

      const status = tryRun('git', [...wg, 'status', '--porcelain=v1', '--untracked-files=all']);
      const dirty = status.ok ? status.out.split('\n').filter(Boolean) : ['?? (git status failed)'];
      entry.dirtyCount = dirty.length;
      entry.dirty = dirty.slice(0, 20);

      // Ignored files `git worktree remove` would delete. Nested worktrees are handled apart.
      const ign = tryRun('git', [...wg, 'status', '--porcelain=v1', '--ignored=traditional', '--untracked-files=normal']);
      const ignoredOther = ign.out.split('\n').filter((l) => l.startsWith('!! ')).map((l) => l.slice(3))
        .filter((f) => !REGENERABLE.test(f.replace(/\/$/, '').split('/').pop()))
        .filter((f) => !existsSync(join(path, f, '.git')));
      entry.ignoredOtherCount = ignoredOther.length;
      entry.ignoredOther = ignoredOther.slice(0, 20);

      // Commits reachable only from this worktree (no remote ref has them), and which of those
      // have no patch-equivalent on the default branch. For a branch these survive the removal
      // (the local branch keeps them); for a detached HEAD only the reflog would.
      const localOnly = run('git', [...wg, 'log', '--format=%H%x09%s', 'HEAD', '--not', '--remotes'])
        .split('\n').filter(Boolean).map((l) => {
          const [sha, subject] = l.split('\t');
          return { sha, subject };
        });
      let unique = localOnly;
      if (base && localOnly.length) {
        const cherry = tryRun('git', [...wg, 'cherry', base, 'HEAD']);
        const onBase = new Set(cherry.out.split('\n').filter((l) => l.startsWith('- ')).map((l) => l.slice(2)));
        unique = localOnly.filter((c) => !onBase.has(c.sha));
      }
      entry.localOnly = localOnly.slice(0, 20).map((c) => ({ ...c, onBase: !unique.includes(c) }));
      entry.localOnlyCount = localOnly.length;
      entry.uniqueCommits = unique.length;
      entry.headInBase = Boolean(base && entry.head && tryRun('git', [...wg, 'merge-base', '--is-ancestor', 'HEAD', base]).ok);
      entry.upstream = tryRun('git', [...wg, 'rev-parse', '--abbrev-ref', '@{u}']).out.trim() || null;
      entry.remoteBranchExists = Boolean(entry.branch && tryRun('git', [...wg, 'rev-parse', '--verify', '-q', `origin/${entry.branch}`]).ok);

      entry.prs = entry.branch
        ? prs.filter((p) => p.headRefName === entry.branch).map((p) => ({ number: p.number, state: p.state, url: p.url, title: p.title, headSha: p.headRefOid }))
        : [];

      const commitDate = tryRun('git', [...wg, 'log', '-1', '--format=%cI', 'HEAD']).out.trim();
      const activity = Math.max(Date.parse(commitDate) || 0, touched);
      entry.lastCommit = commitDate || null;
      entry.lastActivity = activity ? new Date(activity).toISOString() : null;
      entry.idleDays = activity ? Math.max(0, Math.floor((now - activity) / 86400000)) : null;
      entry.gitDir = gitDir;
      entry.commonDir = commonDir;
      entry.sizeKb = has('--no-size') ? null : sizeKb(path);
      entry.hasSubmodules = existsSync(join(path, '.gitmodules'));

      // A squash-merged PR leaves its commits on no remote and without a patch-equivalent on
      // main; its head being exactly this HEAD is what proves the work is in.
      entry.prMergedAtHead = Boolean(entry.branch && mergedPrAt(prs, entry.branch, entry.head));
      const unsaved = entry.uniqueCommits && !entry.prMergedAtHead;

      // Order matters: the first that applies wins, so live or unsaved work is never proposed.
      // A clean worktree whose PR is merged at its HEAD skips `recent`: its work is done, and
      // cleaning right after the merge is the rule (AGENTS.md); no process inside is checked above.
      let verdict;
      if (entry.isCurrent) verdict = 'current';
      else if (entry.locked) verdict = 'locked';
      else if (entry.users.length) verdict = 'in_use';
      else if (entry.dirtyCount) verdict = 'dirty';
      else if (entry.ignoredOtherCount) verdict = 'ignored_files';
      else if (entry.detached && entry.uniqueCommits) verdict = 'unpushed';
      else if (!entry.prMergedAtHead && entry.idleDays !== null && entry.idleDays < recentDays) verdict = 'recent';
      else if (unsaved) verdict = 'unpushed';
      else verdict = 'safe';
      entry.verdict = verdict;
      // What makes it safe, for the summary.
      entry.evidence =
        entry.headInBase ? 'in_base'
        : entry.prMergedAtHead ? 'pr_merged'
        : entry.localOnlyCount === 0 ? 'pushed'
        : entry.uniqueCommits === 0 ? 'cherry_picked'
        : 'local_commits';
      worktrees.push(entry);
    }
  }

  // A worktree that holds other worktrees (a session's `.worktrees/<repo>` checkouts of the code
  // repos) cannot be removed first: `git worktree remove` deletes ignored files, and the nested
  // checkouts are ignored files to it. Remove the nested ones, then re-run the inventory.
  for (const w of worktrees) {
    const nested = worktrees.filter((o) => o !== w && !o.missing && inside(real(o.path), real(w.path)));
    w.nested = nested.map((o) => o.path);
    if (nested.length && ['safe', 'recent', 'unpushed', 'ignored_files'].includes(w.verdict)) w.verdict = 'contains_worktrees';
  }

  const order = ['safe', 'missing', 'recent', 'unpushed', 'dirty', 'ignored_files', 'contains_worktrees', 'in_use', 'locked', 'current'];
  const by = Object.fromEntries(order.map((v) => [v, worktrees.filter((w) => w.verdict === v)]));
  for (const v of order) {
    if (!by[v].length) continue;
    const kb = by[v].reduce((s, w) => s + (w.sizeKb ?? 0), 0);
    log(`\n${v} (${by[v].length}${kb ? `, ${(kb / 1048576).toFixed(1)} GB` : ''})`);
    for (const w of by[v]) {
      const what = w.branch ?? `detached ${w.head?.slice(0, 8)}`;
      const extra = [
        w.idleDays !== null && w.idleDays !== undefined ? `${w.idleDays}d idle` : null,
        w.dirtyCount ? `${w.dirtyCount} changed` : null,
        w.uniqueCommits ? `${w.uniqueCommits} unpushed` : null,
        w.ignoredOtherCount ? `ignored: ${w.ignoredOther.slice(0, 3).join(' ')}${w.ignoredOtherCount > 3 ? ' …' : ''}` : null,
        w.users?.length ? `used by ${w.users.map((u) => `${u.command}#${u.pid}`).join(',')}` : null,
        v === 'safe' ? w.evidence : null,
        w.nested?.length ? `holds ${w.nested.length} worktree(s)` : null,
        w.sizeKb ? `${Math.round(w.sizeKb / 1024)} MB` : null,
      ].filter(Boolean).join(', ');
      log(`  ${w.repo}  ${w.path}  [${what}]  ${extra}`);
    }
  }

  for (const v of ['merged', 'kept']) {
    const list = branches.filter((b) => b.verdict === v);
    if (!list.length) continue;
    log(`\nbranches ${v} (${list.length})`);
    for (const b of list) {
      const extra = [
        b.idleDays !== null ? `${b.idleDays}d` : null,
        v === 'merged' ? (b.evidence === 'pr_merged' ? `PR #${b.mergedPr} merged` : 'in main') : b.reason,
      ].filter(Boolean).join(', ');
      log(`  ${b.id}  ${extra}`);
    }
  }

  const json = JSON.stringify({ generatedAt: new Date().toISOString(), root, recentDays, worktrees, branches }, null, 2);
  const outFile = flag('--out');
  if (outFile) writeFileSync(outFile, json);
  else process.stdout.write(json + '\n');
}

function remove() {
  const [invFile, pathsFile] = [args[1], args[2]];
  if (!invFile || !pathsFile) throw new Error('usage: remove <inventory.json> <paths.txt> [--yes] [--delete-branch]');
  const inv = JSON.parse(readFileSync(invFile, 'utf8'));
  const wanted = readFileSync(pathsFile, 'utf8').split('\n').map((l) => l.replace(/#.*/, '').trim()).filter(Boolean);
  const yes = has('--yes');
  const delBranch = has('--delete-branch');
  const procs = processCwds();
  const keep = [process.cwd()].map(real);
  const logFile = join(dirname(resolve(invFile)), `removed-${new Date().toISOString().slice(0, 10)}.tsv`);
  let done = 0;
  let skipped = 0;
  const skip = (p, why) => {
    skipped++;
    log(`skip  ${p}: ${why}`);
  };

  for (const p of wanted) {
    // A branch id (`<repo>:<branch>`): delete that local branch, not a worktree.
    const b = !p.startsWith('/') && (inv.branches ?? []).find((x) => x.id === p);
    if (b) {
      if (b.verdict !== 'merged') {
        skip(p, `branch verdict is ${b.verdict} (${b.reason}), only merged branches are deleted`);
        continue;
      }
      const git = ['-C', b.repoDir];
      const tip = tryRun('git', [...git, 'rev-parse', '--verify', '-q', `refs/heads/${b.branch}`]).out.trim();
      if (!tip) {
        skip(p, 'the branch is already gone');
        continue;
      }
      if (tip !== b.sha) {
        skip(p, `the branch moved since the inventory (${b.sha.slice(0, 8)} → ${tip.slice(0, 8)})`);
        continue;
      }
      const usedBy = parseWorktrees(b.repoDir).find((x) => x.branch === b.branch);
      if (usedBy) {
        skip(p, `checked out in ${usedBy.path} now`);
        continue;
      }
      log(`${yes ? 'delete' : 'would delete'}  branch ${b.id} @ ${b.sha.slice(0, 8)}  (${b.evidence === 'pr_merged' ? `PR #${b.mergedPr} merged` : 'in main'})`);
      if (!yes) {
        done++;
        continue;
      }
      const r = tryRun('git', [...git, 'branch', '-D', b.branch]);
      if (!r.ok) {
        skip(p, `git refused: ${r.err.trim().split('\n')[0]}`);
        continue;
      }
      appendFileSync(logFile, [new Date().toISOString(), b.repo, '(branch only)', b.branch, b.sha, `git -C ${b.repoDir} branch ${b.branch} ${b.sha}`].join('\t') + '\n');
      done++;
      continue;
    }

    const w = inv.worktrees.find((x) => x.path === p || real(x.path) === real(p));
    if (!w) {
      skip(p, 'not in the inventory');
      continue;
    }
    if (!['safe', 'missing'].includes(w.verdict)) {
      skip(p, `verdict is ${w.verdict}, only safe / missing are removed`);
      continue;
    }
    const git = ['-C', w.repoDir];

    if (w.verdict === 'missing' || !existsSync(w.path)) {
      log(`${yes ? 'prune' : 'would prune'}  ${w.repo}  ${w.path}  (directory already gone)`);
      if (yes) run('git', [...git, 'worktree', 'prune']);
      done++;
      continue;
    }

    // Re-check what the inventory saw: same HEAD, still clean, nobody inside, not this session.
    const rp = real(w.path);
    if (keep.some((k) => inside(k, rp))) {
      skip(p, 'this session runs inside it');
      continue;
    }
    const users = procs.filter((x) => inside(real(x.cwd), rp));
    if (users.length) {
      skip(p, `in use by ${users.map((u) => `${u.command}#${u.pid}`).join(', ')}`);
      continue;
    }
    const nested = inv.worktrees.filter((o) => o !== w && existsSync(o.path) && inside(real(o.path), rp));
    if (nested.length) {
      skip(p, `still holds ${nested.length} worktree(s), e.g. ${nested[0].path}`);
      continue;
    }
    const head = tryRun('git', ['-C', w.path, 'rev-parse', 'HEAD']).out.trim();
    if (head !== w.head) {
      skip(p, `HEAD moved since the inventory (${w.head?.slice(0, 8)} → ${head.slice(0, 8)})`);
      continue;
    }
    const st = tryRun('git', ['-C', w.path, 'status', '--porcelain=v1', '--untracked-files=all']);
    if (!st.ok || st.out.trim()) {
      skip(p, 'has uncommitted changes now');
      continue;
    }

    // Local branch: delete only when its tip is safe elsewhere (a remote ref, the default branch,
    // or the head of a merged PR, which GitHub keeps). HEAD was re-checked above.
    let branchNote = '';
    let dropBranch = false;
    if (delBranch && w.branch) {
      const onRemote = run('git', [...git, 'branch', '-r', '--contains', w.head]).trim() !== '';
      const inBase = w.base && tryRun('git', [...git, 'merge-base', '--is-ancestor', w.head, w.base]).ok;
      if (onRemote || inBase || w.prMergedAtHead) dropBranch = true;
      else branchNote = ' (branch kept: its tip is on no remote ref and no merged PR)';
    }

    log(`${yes ? 'remove' : 'would remove'}  ${w.repo}  ${w.path}  [${w.branch ?? 'detached'} @ ${w.head.slice(0, 8)}]${dropBranch ? ' + local branch' : branchNote}`);
    if (!yes) {
      done++;
      continue;
    }
    const r = tryRun('git', [...git, 'worktree', 'remove', w.path]);
    if (!r.ok) {
      skip(p, `git refused: ${r.err.trim().split('\n')[0]}`);
      continue;
    }
    if (dropBranch) tryRun('git', [...git, 'branch', '-D', w.branch]);
    const restore = w.branch
      ? `git -C ${w.repoDir} ${dropBranch ? `branch ${w.branch} ${w.head} && git -C ${w.repoDir} ` : ''}worktree add ${w.path} ${w.branch}`
      : `git -C ${w.repoDir} worktree add --detach ${w.path} ${w.head}`;
    appendFileSync(logFile, [new Date().toISOString(), w.repo, w.path, w.branch ?? '(detached)', w.head, restore].join('\t') + '\n');
    done++;
  }
  log(`\n${yes ? 'removed' : 'would remove'}: ${done}, skipped: ${skipped}${yes && done ? `\nrestore commands: ${logFile}` : ''}`);
  if (!yes) log('dry run: add --yes to remove');
}

try {
  if (cmd === 'inventory') await inventory();
  else if (cmd === 'remove') remove();
  else {
    log('usage: worktree-inventory.mjs inventory [<repo-dir> …] [--out f.json] [--quick] | remove <inv.json> <paths-or-branch-ids.txt> [--yes] [--delete-branch]');
    process.exit(2);
  }
} catch (e) {
  log(e.message);
  process.exit(1);
}
