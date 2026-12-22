# Development

Tried on an Apple Silicon Mac. Nothing here touches the watch: flashing is in [flashing.md](flashing.md).

## Tools, once

```bash
brew install cmake ninja
cargo install --locked espup espflash ldproxy
espup install --targets esp32 --toolchain-version 1.100.0.0
```

The ESP32's processor (Xtensa) is not supported by standard Rust: `espup` installs a Rust toolchain named `esp` that
is. `firmware/rust-toolchain.toml` only names that toolchain, so its version is whatever `espup` installed. Known good:
Xtensa Rust **1.100.0.0** with espup 0.19.0. When moving to a newer one, update the command above in the same change.

## Build the firmware

In each new terminal, load the toolchain's environment first:

```bash
. ~/export-esp.sh
cd firmware && cargo build --release --locked
```

The first build downloads and compiles ESP-IDF into `firmware/.embuild`: allow about five minutes. Later ones take
seconds. Do not use `cargo run` to build: it also flashes the connected watch.

## Test the logic

```bash
cd core && cargo test
```

`core/` holds the logic with no hardware in it, so its tests run on the computer. `firmware/` has no tests: what it
does can only be checked on a watch.

## Good to know

- **Two crates, no workspace.** `core/` builds for the computer and `firmware/` for the ESP32; in one Cargo workspace
  their build targets clash.
- **libc is pinned to 0.2.191** in `firmware/Cargo.lock`, to avoid a compilation error. A fresh clone builds as is. If
  the lockfile is ever regenerated, restore the pin: `cargo update -p libc --precise 0.2.191`.
- **Logs** go to the USB serial port: `espflash monitor` shows them without flashing.
