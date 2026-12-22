use embedded_graphics::prelude::{DrawTarget, Point};
use epd_waveshare::prelude::Color;
use std::sync::atomic::Ordering;

mod bma423;
mod clock;
mod epd;
mod power;
mod rtc;

/// One bit per pixel.
const FRAMEBUFFER_BYTES: usize = (epd::W * epd::H / 8) as usize;

/// How long to sleep before trying again when the RTC does not answer.
const RETRY_SECS: u64 = 60;

/// An error must never panic: the chip would reboot, fail again, and never sleep.
/// This says what failed, so that `main` can log it and go to deep sleep.
trait Context<T> {
    fn context(self, what: &str) -> Result<T, String>;
}
impl<T, E: std::fmt::Debug> Context<T> for Result<T, E> {
    fn context(self, what: &str) -> Result<T, String> {
        self.map_err(|e| format!("{what}: {e:?}"))
    }
}

fn draw_watchface<D: DrawTarget<Color = Color>>(
    display: &mut D,
    time_reading: rtc::RtcReading,
) -> Result<Point, D::Error> {
    use embedded_graphics::prelude::Drawable as _;
    use embedded_graphics::{mono_font, text};

    let style = mono_font::MonoTextStyle::new(&mono_font::iso_8859_1::FONT_10X20, Color::Black);
    let display_bbox = display.bounding_box();
    let time_position = Point::new(
        display_bbox.size.width as i32 / 2,
        display_bbox.size.height as i32 / 2,
    );

    use rtc::RtcReading::*;
    match time_reading {
        Valid(dt) => {
            let (hour, minute) = clock::local_hm(&dt);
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
fn drive_rtc(
    i2c0: esp_idf_svc::hal::i2c::I2C0,
    pins: RtcPins,
    cold_boot: bool,
) -> Result<rtc::RtcReading, String> {
    use esp_idf_svc::hal::units::FromValueType as _;
    let i2c = esp_idf_svc::hal::i2c::I2cDriver::new(
        i2c0,
        pins.sda,
        pins.scl,
        &esp_idf_svc::hal::i2c::config::Config::new().baudrate(100u32.kHz().into()),
    )
    .context("failed init of i2c driver")?;
    let mut rtc = rtc::Pcf8563::new(i2c);
    let mut rtc_reading = rtc.read().context("failed reading RTC")?;
    // Only a time the RTC itself flags as lost is replaced, never a valid one.
    if let (rtc::RtcReading::Stale(_), Some(build_time)) = (&rtc_reading, clock::build_time()) {
        log::warn!("RTC lost the time, starting from the build time (utc): {build_time:?}");
        rtc.set(&build_time).context("failed setting RTC")?;
        rtc_reading = rtc.read().context("failed reading RTC")?;
    }
    // re-read after arming, if minute rolled over while arming then arm again for the following minute
    loop {
        rtc.arm_next_minute(rtc_reading.minute())
            .context("failed arming rtc alarm")?;
        let after = rtc.read().context("failed reading RTC")?;
        if after.minute() == rtc_reading.minute() {
            break;
        }
        rtc_reading = after;
    }
    // The setting lasts as long as the RTC is powered: once per boot is enough. Not worth
    // failing the tick for: the alarm is armed, the watch works without it.
    if cold_boot {
        if let Err(e) = rtc.disable_clkout() {
            log::warn!("failed turning off the RTC's CLKOUT: {e:?}");
        }
        // Same for the accelerometer: a reset lasts until something turns it on again.
        if let Err(e) = bma423::soft_reset(rtc.bus()) {
            log::warn!("failed resetting the accelerometer: {e:?}");
        }
    }
    log::info!("rtc after arm (utc): {rtc_reading:?}");
    log::info!(
        "ctrl2 after arm: {:#010b}",
        rtc.read_ctrl2().unwrap_or(0xFF)
    );
    Ok(rtc_reading)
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
    time_reading_on_wakeup: rtc::RtcReading,
) -> Result<(), String> {
    use esp_idf_svc::hal::gpio as esp_gpio;
    use esp_idf_svc::hal::spi as esp_spi;
    use esp_idf_svc::hal::units::FromValueType as _;

    let mut spi = esp_idf_svc::hal::spi::SpiDeviceDriver::new_single(
        spi,
        pins.sck,
        pins.mosi,
        None::<esp_gpio::AnyIOPin>, // no MISO, the panel is write-only
        Some(pins.cs),
        &esp_spi::SpiDriverConfig::new(),
        &esp_spi::config::Config::new().baudrate(4_u32.MHz().into()),
    )
    .context("failed init-ing spi device driver")?;

    let busy = esp_gpio::PinDriver::input(pins.busy, esp_gpio::Pull::Floating)
        .context("failed grabbing gpio19")?;
    let dc = esp_gpio::PinDriver::output(pins.dc).context("failed grabbing gpio10")?;
    let rst = esp_gpio::PinDriver::output(pins.rst).context("failed grabbing gpio9")?;
    let mut delay = esp_idf_svc::hal::delay::Delay::new_default();
    let mut epd = epd::Ssd1681::new(&mut spi, busy, dc, rst);
    let shown = show_watchface(&mut epd, &mut delay, wake_cause, time_reading_on_wakeup);
    // set the EPD to sleep, even when showing failed: it would stay powered on otherwise
    let slept = epd.sleep().context("failed sleeping epd");
    shown.and(slept)
}

fn show_watchface<SPI, BUSY, DC, RST>(
    epd: &mut epd::Ssd1681<SPI, BUSY, DC, RST>,
    delay: &mut impl embedded_hal::delay::DelayNs,
    wake_cause: power::WakeCause,
    time_reading_on_wakeup: rtc::RtcReading,
) -> Result<(), String>
where
    SPI: embedded_hal::spi::SpiDevice,
    BUSY: embedded_hal::digital::InputPin,
    DC: embedded_hal::digital::OutputPin,
    RST: embedded_hal::digital::OutputPin,
{
    use watchy_core::refresh::Refresh;

    epd.wake(delay).context("failed waking epd")?;
    // The image lives on the heap: on the stack it would take most of the main task's 8 KB.
    let mut framebuffer = vec![0u8; FRAMEBUFFER_BYTES];
    let mut display = epd_waveshare::graphics::VarDisplay::<Color>::new(
        epd::W,
        epd::H,
        &mut framebuffer,
        false, // not a tricolor panel
    )
    .context("failed creating the display buffer")?;
    let refresh_factors = watchy_core::refresh::RefreshInput {
        panel_known: power::PANEL_KNOWN.load(Ordering::Relaxed),
        ticks_since_full: power::TICKS_SINCE_FULL.load(Ordering::Relaxed),
        full_every: 30,
        screen_changed: !matches!(wake_cause, power::WakeCause::RtcAlarm),
        minute: time_reading_on_wakeup.minute() as u32,
    };
    let decision = watchy_core::refresh::next_refresh(&refresh_factors);
    log::info!("refresh: {decision:?} (factors: {refresh_factors:?})");
    display
        .clear(Color::White)
        .context("failed clearing display")?;
    draw_watchface(&mut display, time_reading_on_wakeup).context("failed drawing watchface")?;
    match decision {
        Refresh::Full => {
            epd.show_full(display.buffer())
                .context("failed full display show")?;
            power::TICKS_SINCE_FULL.store(0, Ordering::Relaxed);
            power::PANEL_KNOWN.store(true, Ordering::Relaxed);
        }
        Refresh::Partial => {
            epd.show_partial(display.buffer())
                .context("failed partial display show")?;
            power::TICKS_SINCE_FULL.fetch_add(1, Ordering::Relaxed);
        }
    }
    Ok(())
}

/// One wake's work. An `Err` means the RTC alarm may not be armed.
/// A display failure is only logged: the alarm is set by then, so the next tick tries again.
fn tick(wake_cause: power::WakeCause) -> Result<(), String> {
    let peripherals =
        esp_idf_svc::hal::peripherals::Peripherals::take().context("failed taking Peripherals")?;
    let pins = peripherals.pins;

    let cold_boot = matches!(wake_cause, power::WakeCause::PowerOnOrReset);
    clock::init_timezone();
    // Arm the next tick immediately, before the slow display work.
    let rtc_reading = drive_rtc(
        peripherals.i2c0,
        RtcPins {
            sda: pins.gpio21,
            scl: pins.gpio22,
        },
        cold_boot,
    )?;
    let displayed = drive_epd(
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
        rtc_reading,
    );
    if let Err(e) = displayed {
        log::error!("{e}; full refresh at the next tick");
        power::PANEL_KNOWN.store(false, Ordering::Relaxed);
    }
    Ok(())
}

fn main() {
    // It is necessary to call this function once. Otherwise, some patches to the runtime
    // implemented by esp-idf-sys might not link properly. See https://github.com/esp-rs/esp-idf-template/issues/71
    esp_idf_svc::sys::link_patches();

    // Bind the log crate to the ESP Logging facilities
    esp_idf_svc::log::EspLogger::initialize_default();
    if cfg!(feature = "info-log") {
        unsafe {
            esp_idf_svc::sys::esp_log_level_set(
                c"*".as_ptr(),
                esp_idf_svc::sys::esp_log_level_t_ESP_LOG_INFO,
            )
        };
    }

    log::info!("Hello, world!");
    let start = unsafe { esp_idf_svc::sys::esp_timer_get_time() };
    log::info!("esp timer: {}", start);

    let wake_cause = power::wake_cause();
    {
        let n = power::bump_wake_count();
        log::info!("wake #{n}, cause: {}", wake_cause);
    }

    let alarm_armed = match tick(wake_cause) {
        Ok(()) => true,
        Err(e) => {
            log::error!("{e}; retrying in {RETRY_SECS} s");
            false
        }
    };
    let end = unsafe { esp_idf_svc::sys::esp_timer_get_time() };
    log::info!("esp timer at end: {}", end);
    log::info!("total wake time according to esp timer : {}", end - start);
    {
        let free = unsafe { esp_idf_svc::sys::esp_get_free_heap_size() };
        let min = unsafe { esp_idf_svc::sys::esp_get_minimum_free_heap_size() };
        log::info!("free heap: {free}, minimum ever: {min}");
        // lowest free stack of this task since boot, in bytes
        let stack = unsafe { esp_idf_svc::sys::uxTaskGetStackHighWaterMark(core::ptr::null_mut()) };
        log::info!("main stack: at least {stack} bytes were always free");
    }
    if alarm_armed {
        power::deep_sleep_until_rtc_alarm(90)
    } else {
        power::deep_sleep_for_secs(RETRY_SECS)
    }
}
