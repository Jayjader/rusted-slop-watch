# Flashing a watch

A bad firmware does not brick the watch for good: the program that receives a flash over USB is in the ESP32's ROM and
cannot be erased, so the watch can always be flashed again. What can be lost is the stock firmware, hence the backup.

## Before the first flash: back up the stock firmware

Charge the battery and use a USB cable that carries data. The watch shows up as `/dev/cu.usbserial-*` or similar.

```bash
espflash board-info
espflash read-flash 0x0 0x400000 ~/watchy-backup-1.bin
espflash read-flash 0x0 0x400000 ~/watchy-backup-2.bin
shasum ~/watchy-backup-*.bin
```

`board-info` should report an ESP32 with 4 MB of flash. Read the flash twice: if the two checksums differ, the read
went wrong (try another cable or port). Keep the files outside the repo and never commit one: a backup can hold a
Wi-Fi password.

If `espflash` cannot connect, try another cable or port first. Holding a button while plugging in may help; that is
not confirmed on the Watchy.

## Flash and watch the log

```bash
. ~/export-esp.sh
cd firmware && cargo run --release
```

This builds, flashes and opens the serial log. On the first run of a new firmware, keep the log open for five to ten
minutes, on USB power:

- one wake per minute, each ending in deep sleep;
- no reboot loop: the same lines repeating every second or so mean the firmware crashes at start.

A watch that crashes in a loop never sleeps and empties its battery in hours: do not leave it running on battery,
flash it again.

## Back to the stock firmware

```bash
espflash write-bin 0x0 ~/watchy-backup-1.bin
```

Without a backup, the stock firmware can be rebuilt from the [Watchy Arduino library](https://github.com/sqfmi/Watchy).

## Never

- **The eFuses** (`espefuse`, Secure Boot, flash encryption): one-way settings burnt into the chip. This is the one
  way to lock a watch for good, and nothing here needs it.
- **Display voltages and waveforms**: keep the sequence in `firmware/src/epd.rs`, which follows the stock firmware. Do
  not refresh in a tight loop; the firmware does a full refresh about every 30 minutes and partial ones in between.
- **A pin as an output without checking it** in [hardware.md](hardware.md) first.
