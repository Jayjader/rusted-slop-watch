# rusted-slop-watch

Rust firmware for the [Watchy](https://watchy.sqfmi.com/) 2.0 e-paper watch (ESP32). It replaces the stock firmware:
the watch tells the time, and will become a small client for the [Gemini protocol](https://geminiprotocol.net/)
(`gemini://`, not Google's AI), to read and tick off a todo list kept on a server.

> **Status:** the watchface works: the time, refreshed every minute, with the watch in deep sleep in between.
> Buttons, WiFi and the Gemini client are not there yet. See the
> [status log](watchy-gemini-plan.md#12-status-log) and the [roadmap](watchy-gemini-plan.md#10-roadmap).

## Try it

**Back up your watch's stock firmware first**: [docs/flashing.md](docs/flashing.md).

```bash
brew install cmake ninja
cargo install --locked espup espflash ldproxy
espup install --targets esp32 --toolchain-version 1.100.0.0
. ~/export-esp.sh
cd firmware && cargo run --release      # builds, flashes the connected watch, opens the log
```

To build without a watch, or run the tests: [docs/development.md](docs/development.md).

## Docs

- [Development](docs/development.md): tools, building, tests.
- [Flashing](docs/flashing.md): backup, first flash, what to watch for, going back to stock.
- [Hardware](docs/hardware.md): the chips, their pins and datasheets.
- [Architecture](docs/architecture.md): the two crates, and what happens each minute.
- [Plan](watchy-gemini-plan.md): goals, design decisions, roadmap and status. Start here before designing anything.

Not deployed anywhere: the firmware goes on a watch over USB.
