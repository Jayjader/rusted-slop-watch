# rusted-slop-watch

Rust firmware for the Watchy 2.0 e-paper watch (ESP32): a watchface today, a client for the Gemini
protocol (`gemini://`, not Google's AI) later.

Read [watchy-gemini-plan.md](watchy-gemini-plan.md) before designing anything: goals, hardware facts,
decisions made, status. What it marks **(verify)** is unchecked: check it against a datasheet or the
stock Watchy source, and update the plan in the same PR as a change that makes it wrong.

## Layout

- `core/`: logic with no hardware in it, tested on the computer. New pure logic goes here, with tests.
- `firmware/`: the watch itself, std Rust on ESP-IDF. `main.rs` runs once per wake: arm the RTC alarm,
  draw, deep sleep. Memory is lost between wakes, except statics in `.rtc.data` (`power.rs`).
- Two separate crates on purpose: never join them in one Cargo workspace, their build targets clash.

## Commands

```bash
cd core && cargo test
```

```bash
. ~/export-esp.sh && cd firmware && cargo build --release --locked
```

First time: `brew install cmake ninja`, `cargo install --locked espup espflash ldproxy`, then
`espup install --targets esp32`. The first build downloads ESP-IDF and takes several minutes.

Before calling a change done, run both. Say plainly what was not tried on a watch: a build proves
nothing about display timing, sleep or battery.

## Flashing

- `cargo run` in `firmware/` **flashes the connected watch**. Never flash, write or erase one unless
  the user asks for it in this conversation.
- Before the first flash of a watch, its stock firmware must be backed up:
  `espflash read-flash 0x0 0x400000 <file>.bin`. Keep the file outside the repo, never commit it: it
  may hold a Wi-Fi password.
- Never touch the eFuses, Secure Boot or flash encryption: that cannot be undone.
- Check a pin against the stock `config.h` (`ARDUINO_WATCHY_V20`) before driving it as an output.
- An error must still end in deep sleep: a panic reboots, and a reboot loop empties the battery.

## Branches

- `main` is Jayjader's: only Jayjader decides what goes in. Never push or open a PR to it unasked.
- `axel/main` is acatoire's. That work goes on a branch cut from `axel/main`, then a PR to it:
  `gh pr create --repo Jayjader/rusted-slop-watch --base axel/main`.
- One ticket per PR, **squash-merged**, so each ticket is one commit Jayjader can cherry-pick. It must
  build alone, and its message names the issue (`fix: sleep after an RTC error (#1)`).
- To take in new work from `main`, merge `origin/main` into `axel/main`. Never rebase or force-push it.

## Conventions

- English in code, commits, issues and docs; answer in the user's language.
- Issues follow [.claude/rules/issues.md](.claude/rules/issues.md).
- Skills: `ticket-rules` (file an issue), `branch-cleanup` (remote branches), `worktree-cleanup`
  (local worktrees and branches).
