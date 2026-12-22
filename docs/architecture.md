# Architecture

## Two crates

- **`core/`** (`watchy-core`): logic with no hardware in it. It builds and is tested on the computer. Today it decides
  between a full and a partial display refresh; the Gemini client (URLs, gemtext, pages, history) will live here.
- **`firmware/`**: the program on the watch, std Rust on ESP-IDF. It drives the chips and calls `core` for decisions.

| File | Role |
|---|---|
| `firmware/src/main.rs` | One wake, from start to deep sleep |
| `firmware/src/power.rs` | Deep sleep, wake causes, and the few values kept between wakes |
| `firmware/src/rtc.rs` | PCF8563 clock: read the time, arm the minute alarm |
| `firmware/src/epd.rs` | SSD1681 e-paper controller, following the stock firmware's sequence |
| `firmware/src/clock.rs` | UTC to local time (the timezone is France, in a constant) |
| `core/src/refresh.rs` | Full or partial refresh? |

## One minute in the life of the watch

The watch is asleep almost all the time. Each wake is a fresh start of `main`:

```mermaid
flowchart TD
  S[Deep sleep] -->|RTC alarm, or the 90 s backup timer| W[Boot: main starts from scratch]
  W --> R[Read the time from the RTC]
  R --> A[Arm the alarm for the next minute]
  A --> D[Draw the time into an image]
  D --> Q{Full or partial refresh?}
  Q -->|every 30 ticks, after a reset, or a screen change| F[Full refresh, about 2.6 s]
  Q -->|otherwise| P[Partial refresh, about 0.5 s]
  F --> Z[Put the display to sleep]
  P --> Z
  Z --> S
```

- **The alarm is armed first**, before the slow display work, and the time is read again after arming: if the minute
  changed meanwhile, the alarm is set again, so a tick is never missed.
- **Two ways to wake**: the RTC pulls its INT line low (GPIO 27) at the next minute, and a 90-second timer is the
  safety net if that alarm is missed.
- **While the display refreshes**, the processor light-sleeps until the BUSY pin goes low.
- **The RTC holds UTC.** Local time is computed at display time.

## What survives a deep sleep

Deep sleep powers the main memory off: every wake starts with empty variables. Three things persist:

- the statics placed in RTC memory (`.rtc.data` in `power.rs`): the wake count, the ticks since the last full refresh,
  and whether the display's content is known. A reset or a crash clears them, which forces a full refresh;
- the RTC chip's time and alarm, as long as the battery is connected;
- the image shown on the e-paper, which needs no power, and the copy in the display controller's memory.

## Design decisions

The reasons behind these choices (std on ESP-IDF, the page cache, TLS, fonts, the keyboard) are in
[the plan](../watchy-gemini-plan.md).
