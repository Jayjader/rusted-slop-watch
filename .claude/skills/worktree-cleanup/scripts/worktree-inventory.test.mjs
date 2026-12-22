// Tests for worktree-inventory.mjs on throwaway git repos (no GitHub: PRs come from --prs-json).
// Run: node --test .claude/skills/worktree-cleanup/scripts/worktree-inventory.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const SCRIPT = fileURLToPath(new URL('./worktree-inventory.mjs', import.meta.url));
const git = (cwd, ...a) => execFileSync('git', a, { cwd, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'] }).trim();
const commit = (cwd, file, msg) => {
  writeFileSync(join(cwd, file), `${msg}\n`);
  git(cwd, 'add', file);
  git(cwd, 'commit', '-q', '-m', msg);
  return git(cwd, 'rev-parse', 'HEAD');
};
// Squash-merges `branch` into main on origin and deletes the remote branch, like GitHub does.
const squashMerge = (repo, branch) => {
  git(repo, 'switch', '-q', 'main');
  git(repo, 'merge', '--squash', '-q', branch);
  git(repo, 'commit', '-q', '-m', `${branch} (#1)`);
  git(repo, 'push', '-q', 'origin', 'main', `:${branch}`);
  git(repo, 'fetch', '-q', '--prune', 'origin');
};

function setup() {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'wt-inv-')));
  const origin = join(root, 'origin.git');
  git(root, 'init', '-q', '--bare', '-b', 'main', origin);
  const repo = join(root, 'repo');
  git(root, 'clone', '-q', origin, repo);
  git(repo, 'config', 'user.email', 't@t');
  git(repo, 'config', 'user.name', 't');
  git(repo, 'switch', '-q', '-c', 'main');
  commit(repo, 'a.txt', 'base');
  git(repo, 'push', '-q', '-u', 'origin', 'main');
  git(repo, 'remote', 'set-head', 'origin', 'main');

  const prs = [];
  const pr = (branch, sha, state = 'MERGED') => prs.push({ number: prs.length + 1, state, headRefName: branch, headRefOid: sha, url: '', title: branch });

  // squashed: squash-merged, local tip = the PR's head → merged.
  git(repo, 'switch', '-q', '-c', 'squashed', 'main');
  const s = commit(repo, 's.txt', 'squashed work');
  git(repo, 'push', '-q', 'origin', 'squashed');
  pr('squashed', s);
  squashMerge(repo, 'squashed');

  // moved: squash-merged, then one more local commit → kept.
  git(repo, 'switch', '-q', '-c', 'moved', 'main');
  const m = commit(repo, 'm.txt', 'moved work');
  git(repo, 'push', '-q', 'origin', 'moved');
  pr('moved', m);
  squashMerge(repo, 'moved');
  git(repo, 'switch', '-q', 'moved');
  commit(repo, 'm2.txt', 'after the merge');

  // nopr: a local commit, no remote, no PR → kept.
  git(repo, 'switch', '-q', '-c', 'nopr', 'main');
  commit(repo, 'n.txt', 'local only');

  // inmain: points into main → merged.
  git(repo, 'branch', 'inmain', 'main');

  // wt: a worktree on a squash-merged branch, touched just now (would be `recent`).
  git(repo, 'switch', '-q', '-c', 'wtbranch', 'main');
  const w = commit(repo, 'w.txt', 'worktree work');
  git(repo, 'push', '-q', 'origin', 'wtbranch');
  pr('wtbranch', w);
  squashMerge(repo, 'wtbranch');
  git(repo, 'switch', '-q', 'main');
  git(repo, 'worktree', 'add', '-q', join(root, 'wt'), 'wtbranch');

  const prsFile = join(root, 'prs.json');
  writeFileSync(prsFile, JSON.stringify(prs));
  return { root, repo, prsFile };
}

const inventory = ({ root, repo, prsFile }) => {
  const out = join(root, 'inv.json');
  execFileSync('node', [SCRIPT, 'inventory', repo, '--root', root, '--no-fetch', '--no-size', '--prs-json', prsFile, '--out', out],
    { cwd: root, stdio: ['pipe', 'pipe', 'pipe'] });
  return { out, inv: JSON.parse(readFileSync(out, 'utf8')) };
};

test('branches: a squash-merged branch is merged, one with commits after the merge is kept', () => {
  const ctx = setup();
  const { inv } = inventory(ctx);
  const by = Object.fromEntries(inv.branches.map((b) => [b.branch, b]));
  // red if a merged PR's head no longer counts as merged (mergedPrAt removed): squashed → kept.
  assert.equal(by.squashed.verdict, 'merged');
  assert.equal(by.squashed.evidence, 'pr_merged');
  // red if the PR is matched by branch name only, not by head sha: moved → merged, its extra commit lost.
  assert.equal(by.moved.verdict, 'kept');
  assert.match(by.moved.reason, /moved after it/);
  assert.equal(by.nopr.verdict, 'kept');
  assert.equal(by.inmain.verdict, 'merged');
  assert.equal(by.inmain.evidence, 'in_base');
  // main and the worktree's branch are never listed.
  assert.ok(!by.main && !by.wtbranch);
});

test('worktree: squash-merged and touched today is safe, not unpushed or recent', () => {
  const ctx = setup();
  const { inv } = inventory(ctx);
  const wt = inv.worktrees.find((w) => w.branch === 'wtbranch');
  // red if the verdict ignores the PRs again (unpushed), or keeps `recent` before pr_merged.
  assert.equal(wt.verdict, 'safe');
  assert.equal(wt.evidence, 'pr_merged');
});

test('remove: deletes a merged branch, skips a kept one and one that moved', () => {
  const ctx = setup();
  const { out } = inventory(ctx);
  git(ctx.repo, 'switch', '-q', 'main');
  git(ctx.repo, 'branch', '-f', 'inmain', 'nopr'); // moves after the inventory
  const list = join(ctx.root, 'remove.txt');
  writeFileSync(list, 'repo:squashed\nrepo:moved\nrepo:inmain\n');
  execFileSync('node', [SCRIPT, 'remove', out, list, '--yes'], { cwd: ctx.root, stdio: ['pipe', 'pipe', 'pipe'] });
  const left = git(ctx.repo, 'for-each-ref', '--format=%(refname:short)', 'refs/heads').split('\n');
  assert.ok(!left.includes('squashed'), 'merged branch deleted');
  // red if remove deletes a `kept` branch.
  assert.ok(left.includes('moved'), 'kept branch stays');
  // red if remove skips the tip re-check.
  assert.ok(left.includes('inmain'), 'moved branch stays');
  const tsv = readFileSync(join(ctx.root, `removed-${new Date().toISOString().slice(0, 10)}.tsv`), 'utf8');
  assert.match(tsv, /git -C .* branch squashed [0-9a-f]{40}/);
});
