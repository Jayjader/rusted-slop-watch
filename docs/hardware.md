# Hardware

The watch is a [Watchy](https://watchy.sqfmi.com/docs/hardware) **2.0**. The 1.0 and 1.5 differ by a few pins, and the
3.0 is another chip (ESP32-S3) that this firmware does not target.

Pins come from the stock firmware's [`config.h`](https://github.com/sqfmi/Watchy/blob/master/src/config.h)
(`ARDUINO_WATCHY_V20`). **Used** means this firmware drives the part today; the others were read from the stock source
and never tried here.

| Part | Detail | Pins (GPIO) | Used |
|---|---|---|---|
| MCU | ESP32-PICO-D4, dual-core Xtensa, 520 KB SRAM, 4 MB flash, **no PSRAM** | | yes |
| Display | 200x200, 1-bit e-paper, SSD1681 controller. One image is 5,000 bytes | SCK 18, MOSI 23, CS 5, DC 10, RST 9, BUSY 19 | yes |
| RTC | PCF8563, I2C address `0x51`. It keeps the time while the battery is connected, reflash included | SDA 21, SCL 22, INT 27 | yes |
| Buttons | Up is 32 on the 1.0 and 1.5. GPIO 35 is input-only, with no internal pulls | Menu 26, Back 25, Up 35, Down 4 | no |
| Accelerometer | BMA423, I2C address `0x18`, on the same bus as the RTC | INT1 14, INT2 12 | no |
| Vibration motor | | 13 | no |
| Battery | About 200 mAh; voltage on an ADC pin | 34 | no |
| Radios | WiFi and Bluetooth (classic and BLE) | | no |

Still to verify on the board: whether the RTC's INT line has its own pull-up (the firmware turns on the ESP32's, to be
safe), and how the RTC's CLKOUT pin is wired.

## Datasheets and references

- PCF8563 datasheet (NXP, read at Rev. 11.1): registers, alarm, the VL flag that marks a lost time.
- [SSD1681](https://www.solomon-systech.com/product/SSD1681/) (Solomon Systech): commands, BUSY, deep sleep.
- [Stock firmware](https://github.com/sqfmi/Watchy) and [GxEPD2](https://github.com/ZinggJM/GxEPD2), the display
  library it uses: the reference for the display sequence in `firmware/src/epd.rs`.
