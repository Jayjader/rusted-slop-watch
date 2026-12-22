# Watchy Gemini Client: Project Plan

> **For AI assistants reading this in a fresh chat:** this file is the shared context for a hobby project. The user is
> building a client for the **Gemini protocol** (gemini:// and gemtext, not Google's Gemini) in Rust, to run on a
> **Watchy
> 2.0** e-paper smartwatch. Items marked **(verify)** were stated from memory and should be checked against the Watchy
> schematic, docs or current crate documentation before relying on them. Update the "Status" section as work progresses.

## 1. Goals

- Run a Rust Gemini client on a Watchy, replacing the stock firmware.
- The watch must **still tell the time**. The watchface is the default state; the Gemini client is a mode within it.
- Use Gemini to talk to a small **todo app on the user's VPS**, fetching and updating it from the watch.
- Later: use a **Bluetooth travel keyboard** (arrives in ~2 weeks, believed BLE) for typing URLs, input prompts and todo
  text.

## 2. User background and setup

- Has written several Gemini clients in Rust, but only for PC terminal/CLI use.
- Has **never** compiled Rust for an embedded target or flashed the Watchy.
- Hardware: Watchy 2.0, MacBook Pro M1 2020, and the cables needed.
- Keyboard: **iClever IC-BK06** (foldable, 3-device), not on hand yet. The official product page
  (https://tech.iclever.com/products/boosttype-bk06-universal-wireless-keyboard) says Bluetooth 5.1 but does not say
  whether it uses BLE or classic. **BLE support unconfirmed
  (verify)**: some retail listings say Bluetooth Low Energy, but an older user manual says Bluetooth 3.0, which predates
  BLE. There may be several hardware revisions, and "5.1" alone does not prove that it uses BLE for HID.

## 3. Hardware facts (verify pins against the schematic / Watchy `Defines.h`)

| Item          | Detail                                                                                           |
|---------------|--------------------------------------------------------------------------------------------------|
| MCU           | ESP32-PICO-D4, dual-core Xtensa, 520 KB SRAM, 4 MB flash, **no PSRAM**                           |
| Radios        | WiFi + BLE                                                                                       |
| Display       | 200x200, 1-bit e-paper, SSD1681-class. Framebuffer = 5,000 bytes                                 |
| Display pins  | SCK=18, MOSI=23, CS=5, DC=10, RST=9, BUSY=19                                                     |
| Buttons       | Menu 26, Back 25, Up **35**, Down 4 on the 2.0 (Up is 32 on v1.0/v1.5), per stock `config.h`. GPIO 35 is input-only, with no internal pulls |
| RTC           | Believed PCF8563 on 2.0 (original Watchy used DS3231). Battery-backed, so it survives reflashing |
| RTC interrupt | Around GPIO 27 on v2                                                                             |
| I2C (verify)  | SDA 21 / SCL 22, shared by RTC and accelerometer                                                 |
| Other         | Vibration motor, accelerometer, ~200 mAh battery                                                 |

Watchy v3 uses an ESP32-S3, which is a different platform. This plan is for the 2.x.

## 4. Toolchain and approach

- Xtensa is not in mainline Rust, so use the esp-rs toolchain via `espup`.
- **Route chosen: std on ESP-IDF (`esp-idf-svc`, `esp-idf-hal`).** It gives WiFi, sockets and mbedtls-backed TLS out of
  the box. A `no_std` route (`esp-hal` + `embassy` + `embedded-tls`) was rejected for now, mainly because `embedded-tls`
  is TLS 1.3 only and many Gemini servers still use 1.2.
- Because it is std, the **core crate does not need to be `no_std`**. Keep it free of terminal/OS assumptions so it can
  be unit tested on the Mac.

### macOS setup (Apple Silicon is supported)

```
brew install cmake ninja python3
cargo install espup espflash ldproxy
espup install --targets esp32 --toolchain-version 1.100.0.0
source ~/export-esp.sh
cargo generate esp-rs/esp-idf-template cargo   # target xtensa-esp32-espidf
```

`firmware/rust-toolchain.toml` only names the `esp` toolchain, so the version is whatever `espup` installed. Known
good: Xtensa Rust **1.100.0.0** with espup 0.19.0 (Apple Silicon Mac, 2026-12). When moving to a newer one, update the
command above in the same change.

The first build is slow because it downloads ESP-IDF. The Watchy shows up as `/dev/cu.usbserial-*` or similar. If
`espflash` can't connect, try holding a button while resetting or plugging in (not confirmed for the Watchy; check its
docs).

**libc** is pinned to 0.2.191 to prevent a compilation error. The pin lives in `firmware/Cargo.lock`, which is
committed: a fresh clone builds as is. It is lost only if the lockfile is regenerated (`cargo update`); to restore it:

```
cargo update -p libc --precise 0.2.191
```

### Back up the stock firmware BEFORE the first flash

```
espflash read-flash 0x0 0x400000 watchy-backup.bin
# restore:
espflash write-bin 0x0 watchy-backup.bin
```

Fallback: reflash the stock Arduino Watchy library.

### Repo layout

- `core/`: host-targeted crate. Gemini URL handling, status lines, gemtext parser, wrapping, pagination, history, page
  store. Run its tests from its own directory.
- `firmware/`: its own directory with its own `.cargo/config.toml` (target `xtensa-esp32-espidf`). Depends on `core` via
  a path dependency. **Do not** put both in one Cargo workspace, because the build target settings will clash.

## 5. Architecture

### Client logic (in `core`)

- URL parsing, status-line handling, streaming gemtext parser.
- Wrap and paginate **only the visible window** on demand.
- History stack with back navigation.

### Page store / cache

Goal: scrolling back should work, bounded by a memory quota rather than "one page and discard".

- **Store raw gemtext bytes** plus a small side index (line offsets, link table). Re-wrap on demand. This allows
  changing font or column width without a refetch.
- **Fixed-size chunks (1-2 KB) from a pool**, not one big `Vec`, to avoid realloc spikes and fragmentation. Eviction
  drops whole chunks.
- **Quota** computed at runtime from free heap (`heap_caps_get_free_size` / largest free block) at the *peak* (during
  the TLS handshake with WiFi up), not at idle. Rough guess: ~100-150 KB free heap with WiFi + mbedtls up, so a quota
  around 64 KB (~70 screens of raw text) is plausible.
- Eviction order:
    1. Whole old history entries first (LRU), never the current doc or its immediate back-target.
    2. If the current doc alone exceeds the budget, trim its head chunks and show a "start of page not cached" marker.
       Scrolling back past it triggers a refetch (Gemini has no range requests; refetch and skip ahead).
    3. If one response would exceed the budget even with everything else evicted, stop reading and mark it incomplete.
       Always enforce a **hard cap on bytes read**.
- Keep the link table even if the text of a chunk was evicted.
- Make the store generic over a backend trait (`HeapBackend`, `FlashBackend`). Start with heap, add flash later.

Sketch:

```rust
pub struct PageStore<const CHUNK: usize> {
    budget_bytes: usize,
    used_bytes: usize,
    docs: VecDeque<Doc>,      // history order, front = oldest
}

struct Doc {
    url: Url,
    chunks: Vec<Box<[u8; CHUNK]>>,
    first_chunk: usize,       // >0 if head evicted
    links: Vec<Link>,
    complete: bool,           // false = truncated at quota
}
```

### Sleep and persistence

- Deep sleep wipes SRAM; a button wake is a full reboot, so a RAM cache is lost.
- Options: **light sleep** during an active session (RAM retained, few mA), then deep sleep after an idle timeout.
  **Flash-backed page store** (raw partition log or LittleFS, with ring-style rotation for wear). **RTC slow memory** (8
  KB) for history stack and scroll position only.
- Fetch-on-demand with WiFi up only while fetching should give days of battery. Staying connected drains the cell
  quickly.

### Watch behaviour (the watchface is the default state)

- **Minute tick:** RTC alarm every minute wakes from deep sleep, read RTC, partial-refresh display, sleep again.
- **Button wake:** same mechanism. Menu button launches the Gemini client; Back from the history root returns to the
  watchface and deep sleep.
- **Idle timeout:** the client drops back to the watchface after N seconds of inactivity.
- A watchface wake is a cold boot with no WiFi/TLS, so it is cheap and fast.

### Time keeping

- SNTP sync whenever WiFi is up for a fetch (`esp-idf-svc` has an SNTP wrapper), then write the result to the RTC.
- Store **UTC** in the RTC and apply the timezone in software with a POSIX TZ string. For France:
  `CET-1CEST,M3.5.0,M10.5.0/3`.
- First run: bake in the compile time as a rough starting value until the first sync.
- Crate: a `pcf8563` driver on `embedded-hal`; I2C from `esp-idf-hal`.

## 6. TLS and trust

- Gemini uses **TOFU** with self-signed certs, so no CA bundle.
- Disable chain verification (ESP-IDF Kconfig options), grab the peer certificate, hash it, store the fingerprint per
  host in NVS or flash, and compare on later connections.
- Get a plain fetch working with verification disabled first, then add TOFU.
- Handshake RAM is a few tens of KB. Avoid holding a large page buffer at the same moment.

## 7. Display and fonts

- Use `embedded-graphics` plus an SSD1681 driver (`epd-waveshare` has a 1.54" v2 driver; standalone `ssd1681` crates
  also exist).
- Partial refresh is fast but ghosts. Do a full refresh every N pages.
- **Font data is const/static, so it lives in flash and costs no heap.** Only the 5 KB framebuffer is RAM.

### Font plan: IBM Plex Mono (SIL OFL 1.1, ship the license text with the source)

- **Rasterize at build time** (`build.rs` or a converter tool) into an `embedded-graphics` `MonoFont`. Don't rasterize
  TTFs on-device. `eg-font-converter` may do this from BDF/TTF/OTF (check its current docs).
- Flash cost: ASCII ~1 KB per font/size/weight; with Latin-1 + Latin Extended-A ~3-5 KB; Greek/Cyrillic ~6-10 KB. A few
  sizes/weights total a few tens of KB.
- Plex Mono advance width is ~0.6 em. Approximate screen capacity:

| Size  | Cell (w x h) | Cols x lines | Chars/screen |
|-------|--------------|--------------|--------------|
| 8 px  | 5 x 10       | 40 x 20      | ~800         |
| 10 px | 6 x 12       | 33 x 16      | ~530         |
| 12 px | 7 x 15       | 28 x 13      | ~360         |
| 14 px | 8 x 17       | 25 x 11      | ~275         |

- ~900 chars/screen would need ~8 px type, where a hand-pixelled bitmap font beats a downscaled outline font. **Plex
  Mono at 10-12 px is the realistic sweet spot.**
- Legibility at 1 bit: prefer Medium/SemiBold over Regular, tune the threshold/gamma on the real panel, render each size
  natively, and use a bigger or bold variant for `#` headings.
- Make font size a runtime option ("comfortable" vs "dense"); this works without a refetch because raw text is stored.
- First pass: Plex Mono Medium at 10 and 12 px with Latin-1 coverage (<10 KB).
- A std + WiFi + mbedtls binary can approach the default 1 MB app partition, so plan a **custom `partitions.csv`** (app
  2-3 MB, rest for NVS and page storage).

## 8. Todo app (server side, on the VPS)

Served over Gemini. The list page is a set of links, so the four buttons cover almost everything:

```
# Todo
=> /t/3/toggle [ ] buy milk
=> /t/4/toggle [x] call dentist
=> /add + add item
```

- Selecting an item toggles it; the server replies with a `30` redirect back to the list.
- `/add` replies `10 New item:`; the submitted text arrives as the query string.
- **Auth** (the server is public, so don't leave it open): either a **client certificate** (status 60/61/62; the watch
  presents a cert whose fingerprint the server checks; mbedtls supports client certs; store cert and key in flash) or a
  **capability URL** (secret in the path). Capability URL is fine for a first version.
- Never serve a stale cached copy after a state-changing request. Always refetch redirect targets.

## 9. Bluetooth keyboard (last priority)

- RAM is the constraint: WiFi + TLS + BT on 520 KB with no PSRAM.
- **Make it modal:** type with BT up and WiFi down, tear BT down, bring WiFi up, then submit. This avoids coexistence
  problems.
- **Test the keyboard first:** put it in pairing mode and scan with a BLE scanner app (e.g. nRF Connect on a phone). If
  it advertises as connectable with the HID service (`0x1812`), it is BLE. If it only shows up in the normal Bluetooth
  settings, it is probably classic (not conclusive).
- **If BLE (preferred):** release classic BT memory at boot and use NimBLE rather than Bluedroid.
- **If classic only:** the ESP32-PICO-D4 also has classic Bluetooth, so it is still usable. Use Bluedroid with classic
  HID host instead of NimBLE, and keep the classic BT memory. Expect higher RAM and flash use (verify).
- **Pairing:** it may ask for a passkey to be typed on the keyboard, so the watch must be able to display one.
- **Layout:** HID sends key codes, not characters, so the firmware needs a keymap matching the printed layout (e.g.
  US or French AZERTY). No function row on this model.
- ESP-IDF's HID host component (`esp_hid`) is C and not wrapped by `esp-idf-svc`; call it via `esp-idf-sys` bindings.
- A connected BT link drains the battery fast, so connect only for typing sessions.
- Partial-refresh only the input line while typing (every keystroke or every few).
- Without the keyboard: Up/Down cycles links, Menu follows, Back goes up history; bookmarks or a feed list baked into
  flash (or configured via a small WiFi setup page) replace URL typing; status 10/11 prompts can use a slow
  letter-picker.

## 10. Roadmap

1. **Setup:** install toolchain, **back up stock firmware**, flash hello world, print over serial.
2. **Display:** text with `embedded-graphics`, then button-driven scroll.
3. **Minimal watchface:** read RTC, show time, minute-alarm deep-sleep loop. *From here the watch is usable day to day
   and later breakage is only a nuisance.*
4. **Button wake** into a placeholder "client" screen.
5. **WiFi** (credentials from build-time config), **SNTP**, then a **TLS fetch** of a real `gemini://` page dumped to
   serial (verification off), then TOFU.
6. **Plug in the core:** gemtext rendering, links, buttons, history.
7. **Page cache:** heap backend, light sleep during active use.
8. **Todo server**, then deep sleep + flash persistence, then **keyboard**.

## 11. Open questions / things to verify

- Whether the iClever IC-BK06 (the actual unit) is BLE or classic only, and its printed layout.
- Real free heap at TLS peak (measure it; don't trust the estimates above).
- How well Plex Mono looks at 10-12 px on the actual panel, and whether `eg-font-converter` fits the workflow.
- Client cert vs capability URL for the todo server.

## 12. Status log

*(Update as you go.)*

- [x] Toolchain installed
- [x] Stock firmware backed up
- [x] Hello world flashed
- [x] Display working
- [x] Watchface + minute tick
- [x] Partial refresh vs Full refresh
- [ ] WiFi + SNTP
- [ ] TLS fetch
- [ ] Core crate integrated
- [ ] Page cache
- [ ] Todo server
- [ ] Keyboard
