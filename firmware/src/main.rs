use crate::fetch::FetchError;
use embedded_graphics::prelude::{DrawTarget, Point};
use epd_waveshare::prelude::Color;
use esp_idf_svc::sys::EspError;
use std::sync::atomic::Ordering;
use watchy_core::trust::TrustError;

mod clock;
mod epd;
mod fetch;
mod net;
mod pinned_certificates;
mod power;
mod rtc;
mod utils;

fn draw_watchface<D: DrawTarget<Color = Color>>(
    display: &mut D,
    time_reading: &watchy_core::time::RtcReading,
) -> Result<Point, D::Error> {
    use embedded_graphics::prelude::Drawable as _;
    use embedded_graphics::{mono_font, text};

    let style = mono_font::MonoTextStyle::new(&mono_font::iso_8859_1::FONT_10X20, Color::Black);
    let display_bbox = display.bounding_box();
    let time_position = Point::new(
        display_bbox.size.width as i32 / 2,
        display_bbox.size.height as i32 / 2,
    );

    use watchy_core::time::RtcReading::*;
    match time_reading {
        Valid(dt) => {
            let (hour, minute) = clock::local_hm(dt);
            log::info!("local time: {hour:02}:{minute:02}");
            text::Text::with_alignment(
                &format!("{:>2}:{:02}", hour, minute),
                time_position,
                style,
                text::Alignment::Center,
            )
            .draw(display)
        }
        Stale(_dt) => {
            text::Text::with_alignment("--:--", time_position, style, text::Alignment::Center)
                .draw(display)
        }
    }
}

struct RtcPins<'a> {
    sda: esp_idf_svc::hal::gpio::Gpio21<'a>,
    scl: esp_idf_svc::hal::gpio::Gpio22<'a>,
}
fn drive_rtc<'a>(
    i2c0: esp_idf_svc::hal::i2c::I2C0<'a>,
    pins: RtcPins<'a>,
) -> (watchy_core::time::RtcReading, rtc::Pcf8563<'a>) {
    use esp_idf_svc::hal::units::FromValueType as _;
    let i2c = esp_idf_svc::hal::i2c::I2cDriver::new(
        i2c0,
        pins.sda,
        pins.scl,
        &esp_idf_svc::hal::i2c::config::Config::new().baudrate(100u32.kHz().into()),
    )
    .expect("failed init of i2c driver");
    let mut rtc = rtc::Pcf8563::new(i2c);
    let mut rtc_reading = rtc.read().expect("failed reading RTC");
    // re-read after arming, if minute rolled over while arming then arm again for the following minute
    loop {
        rtc.arm_next_minute(rtc_reading.minute())
            .expect("failed arming rtc alarm");
        let after = rtc.read().expect("failed reading RTC");
        if after.minute() == rtc_reading.minute() {
            break;
        }
        rtc_reading = after;
    }
    log::info!("rtc after arm (utc): {rtc_reading:?}");
    log::info!(
        "ctrl2 after arm: {:#010b}",
        rtc.read_ctrl2().unwrap_or(0xFF)
    );
    (rtc_reading, rtc)
}

struct EpdPins<'a> {
    sck: esp_idf_svc::hal::gpio::Gpio18<'a>,
    mosi: esp_idf_svc::hal::gpio::Gpio23<'a>,
    cs: esp_idf_svc::hal::gpio::Gpio5<'a>,
    busy: esp_idf_svc::hal::gpio::Gpio19<'a>,
    dc: esp_idf_svc::hal::gpio::Gpio10<'a>,
    rst: esp_idf_svc::hal::gpio::Gpio9<'a>,
}
/// drive electronic paper display
fn drive_epd(
    spi: esp_idf_svc::hal::spi::SPI2<'static>,
    pins: EpdPins,
    wake_cause: power::WakeCause,
    time_reading_on_wakeup: &watchy_core::time::RtcReading,
) {
    use esp_idf_svc::hal::gpio as esp_gpio;
    use esp_idf_svc::hal::spi as esp_spi;
    use esp_idf_svc::hal::units::FromValueType as _;
    use watchy_core::refresh::Refresh;

    let mut spi = esp_idf_svc::hal::spi::SpiDeviceDriver::new_single(
        spi,
        pins.sck,
        pins.mosi,
        None::<esp_gpio::AnyIOPin>, // no MISO, the panel is write-only
        Some(pins.cs),
        &esp_spi::SpiDriverConfig::new(),
        &esp_spi::config::Config::new().baudrate(4_u32.MHz().into()),
    )
    .expect("failed init-ing spi device driver");

    let busy = esp_gpio::PinDriver::input(pins.busy, esp_gpio::Pull::Floating)
        .expect("failed grabbing gpio19");
    let dc = esp_gpio::PinDriver::output(pins.dc).expect("failed grabbing gpio10");
    let rst = esp_gpio::PinDriver::output(pins.rst).expect("failed grabbing gpio9");
    let mut delay = esp_idf_svc::hal::delay::Delay::new_default();
    let mut epd = epd::Ssd1681::new(&mut spi, busy, dc, rst);
    epd.wake(&mut delay).expect("failed waking epd");
    let mut display = epd_waveshare::epd1in54_v2::Display1in54::default();
    let refresh_factors = watchy_core::refresh::RefreshInput {
        panel_known: power::PANEL_KNOWN.load(Ordering::Relaxed),
        ticks_since_full: power::TICKS_SINCE_FULL.load(Ordering::Relaxed),
        full_every: 30,
        screen_changed: !matches!(
            wake_cause,
            power::WakeCause::RtcAlarm | power::WakeCause::Timer
        ),
        minute: time_reading_on_wakeup.minute() as u32,
    };
    let decision = watchy_core::refresh::next_refresh(&refresh_factors);
    log::info!("refresh: {decision:?} (factors: {refresh_factors:?})");
    display
        .clear(Color::White)
        .expect("failed clearing display");
    draw_watchface(&mut display, time_reading_on_wakeup).expect("failed drawing watchface");
    match decision {
        Refresh::Full => {
            epd.show_full(display.buffer())
                .expect("failed full display show");
            power::TICKS_SINCE_FULL.store(0, Ordering::Relaxed);
            power::PANEL_KNOWN.store(true, Ordering::Relaxed);
        }
        Refresh::Partial => {
            epd.show_partial(display.buffer())
                .expect("failed partial display show");
            power::TICKS_SINCE_FULL.fetch_add(1, Ordering::Relaxed);
        }
    }
    // set the EPD to sleep
    epd.sleep().expect("failed sleeping epd");
}

fn is_time_sync_needed(time_reading: &watchy_core::time::RtcReading) -> bool {
    let last_attempt_raw = power::LAST_TIME_SYNC_ATTEMPT.load(Ordering::Relaxed);
    let last_success_raw = power::LAST_TIME_SYNC_SUCCESS.load(Ordering::Relaxed);
    let now = time_reading.date_time().clamped_timestamp();
    let since_last_attempt = (last_attempt_raw != 0)
        .then(|| now.abs_diff(last_attempt_raw) as u64)
        .map(std::time::Duration::from_secs);
    let since_last_success = (last_success_raw != 0)
        .then(|| now.abs_diff(last_success_raw) as u64)
        .map(std::time::Duration::from_secs);
    let sync_input = watchy_core::time_sync::SyncInput {
        rtc_valid: matches!(time_reading, watchy_core::time::RtcReading::Valid(_)),
        since_last_attempt,
        since_last_success,
    };
    watchy_core::time_sync::sync_due(&sync_input)
}
#[derive(Debug)]
enum RtcSyncError {
    Sync(EspError),
    RtcSet(EspError),
}
fn set_rtc_from_sntp(rtc: &mut rtc::Pcf8563) -> Result<(), RtcSyncError> {
    net::sntp_sync().map_err(RtcSyncError::Sync)?;
    let dt = clock::wait_for_next_second();
    rtc.set(&dt).map_err(RtcSyncError::RtcSet)?;
    let synced = dt.clamped_timestamp();
    power::LAST_TIME_SYNC_ATTEMPT.store(synced, Ordering::Relaxed);
    power::LAST_TIME_SYNC_SUCCESS.store(synced, Ordering::Relaxed);
    Ok(())
}

fn main() {
    // It is necessary to call this function once. Otherwise, some patches to the runtime
    // implemented by esp-idf-sys might not link properly. See https://github.com/esp-rs/esp-idf-template/issues/71
    esp_idf_svc::sys::link_patches();

    // Bind the log crate to the ESP Logging facilities
    esp_idf_svc::log::EspLogger::initialize_default();

    log::info!("Hello, world!");
    let start = unsafe { esp_idf_svc::sys::esp_timer_get_time() };
    log::info!("esp timer: {}", start);

    let wake_cause = power::wake_cause();
    {
        let n = power::bump_wake_count();
        log::info!("wake #{n}, cause: {}", wake_cause);
    }

    let mut time_was_synced = false;
    {
        let peripherals =
            esp_idf_svc::hal::peripherals::Peripherals::take().expect("failed taking Peripherals");
        let pins = peripherals.pins;

        clock::init_timezone();
        // Arm the next tick immediately, before the slow display work.
        let (rtc_reading, mut rtc) = drive_rtc(
            peripherals.i2c0,
            RtcPins {
                sda: pins.gpio21,
                scl: pins.gpio22,
            },
        );
        drive_epd(
            peripherals.spi2,
            EpdPins {
                sck: pins.gpio18,
                mosi: pins.gpio23,
                cs: pins.gpio5,
                busy: pins.gpio19,
                dc: pins.gpio10,
                rst: pins.gpio9,
            },
            wake_cause,
            &rtc_reading,
        );
        let want_fetch = matches!(wake_cause, power::WakeCause::PowerOnOrReset); // temporary while we work with a hard-coded url (no other reason to re-fetch before the next compile+flash)
        let want_sync = is_time_sync_needed(&rtc_reading);
        if want_sync || want_fetch {
            // do this before attempting to bring up the Wi-Fi, in case _that_ fails
            if want_sync {
                power::LAST_TIME_SYNC_ATTEMPT.store(
                    rtc_reading.date_time().clamped_timestamp(),
                    Ordering::Relaxed,
                );
            }
            let wifi_stuff_result = net::with_wifi(peripherals.modem, |nvs| {
                if want_sync {
                    let sync_result = set_rtc_from_sntp(&mut rtc);
                    match sync_result {
                        Ok(()) => time_was_synced = true,
                        Err(e) => log::error!("time sync using SNTP failed: {e:?}"),
                    }
                }
                if want_fetch {
                    match pinned_certificates::NvsCertPins::open(nvs) {
                        Err(e) => {
                            log::error!("failed opening pinned-cert store: {e:?}");
                        }
                        Ok(mut pin_store) => {
                            let fetch_result = fetch::fetch_and_log_response(
                                "gemini://geminiprotocol.net",
                                &mut pin_store,
                            );
                            match fetch_result {
                                Ok(..) => {}
                                Err(e) => {
                                    log::error!("gemini fetch failed: {e:?}");
                                }
                            }
                        }
                    }
                }
                Ok(())
            });
            if let Err(e) = wifi_stuff_result {
                log::error!("error during Wi-Fi interactions: {e:?}");
            }
        }
    };
    let end = unsafe { esp_idf_svc::sys::esp_timer_get_time() };
    log::info!("esp timer at end: {}", end);
    log::info!("total wake time according to esp timer : {}", end - start);
    {
        let free = unsafe { esp_idf_svc::sys::esp_get_free_heap_size() };
        let min = unsafe { esp_idf_svc::sys::esp_get_minimum_free_heap_size() };
        log::info!("free heap: {free}, minimum ever: {min}");
    }
    if time_was_synced {
        // use a short sleep to reboot; re-arming the alarm and redrawing with the new time
        power::deep_sleep_for_secs(1);
    } else {
        power::deep_sleep_until_rtc_alarm(90);
    }
}
