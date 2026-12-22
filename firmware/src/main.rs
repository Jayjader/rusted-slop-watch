use embedded_graphics::prelude::{DrawTarget, Point};
use epd_waveshare::prelude::Color;
use std::sync::atomic::Ordering;

mod clock;
mod epd;
mod power;
mod rtc;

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
fn drive_rtc(i2c0: esp_idf_svc::hal::i2c::I2C0, pins: RtcPins) -> rtc::RtcReading {
    use esp_idf_svc::hal::units::FromValueType as _;
    let i2c = esp_idf_svc::hal::i2c::I2cDriver::new(
        i2c0,
        pins.sda,
        pins.scl,
        &esp_idf_svc::hal::i2c::config::Config::new().baudrate(100u32.kHz().into()),
    )
    .expect("failed init of i2c driver");
    let mut rtc = rtc::Pcf8563::new(i2c);
    let rtc_reading = rtc.read().expect("failed reading RTC");
    log::info!("rtc (utc): {rtc_reading:?}");

    rtc.arm_next_minute(match rtc_reading {
        rtc::RtcReading::Valid(dt) => dt.minute,
        rtc::RtcReading::Stale(dt) => dt.minute,
    })
    .expect("failed arming rtc alarm");
    log::info!(
        "ctrl2 after arm: {:#010b}",
        rtc.read_ctrl2().unwrap_or(0xFF)
    );
    rtc_reading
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
    time_reading_on_wakeup: rtc::RtcReading,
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
        screen_changed: !matches!(power::wake_cause(), power::WakeCause::RtcAlarm),
        minute: match &time_reading_on_wakeup {
            rtc::RtcReading::Valid(dt) => dt.minute,
            rtc::RtcReading::Stale(dt) => dt.minute,
        } as u32,
    };
    let decision = watchy_core::refresh::next_refresh(&refresh_factors);
    log::info!("refresh: {decision:?} (factors: {refresh_factors:?})");
    match decision {
        Refresh::Full => {
            display
                .clear(Color::White)
                .expect("failed clearing display");
            draw_watchface(&mut display, time_reading_on_wakeup).expect("failed drawing watchface");
            // display updated frame
            epd.show_full(display.buffer(), &mut delay)
                .expect("failed full display show");
            power::TICKS_SINCE_FULL.store(0, Ordering::Relaxed);
            power::PANEL_KNOWN.store(true, Ordering::Relaxed);
        }
        Refresh::Partial => {
            display
                .clear(Color::White)
                .expect("failed clearing display");
            draw_watchface(&mut display, time_reading_on_wakeup).expect("failed drawing watchface");
            // display updated frame
            epd.show_partial(display.buffer(), &mut delay)
                .expect("failed partial display show");
            power::TICKS_SINCE_FULL.fetch_add(1, Ordering::Relaxed);
        }
    }
    // set the EPD to sleep
    epd.sleep(&mut delay).expect("failed sleeping epd");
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

    {
        let n = power::bump_wake_count();
        log::info!("wake #{n}, cause: {}", power::wake_cause());
    }

    {
        let peripherals =
            esp_idf_svc::hal::peripherals::Peripherals::take().expect("failed taking Peripherals");
        let pins = peripherals.pins;

        clock::init_timezone();
        // Arm the next tick immediately, before the slow display work.
        let rtc_reading = drive_rtc(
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
            rtc_reading,
        );
    }
    let end = unsafe { esp_idf_svc::sys::esp_timer_get_time() };
    log::info!("esp timer at end: {}", end);
    log::info!("total wake time according to esp timer : {}", end - start);
    {
        let free = unsafe { esp_idf_svc::sys::esp_get_free_heap_size() };
        let min = unsafe { esp_idf_svc::sys::esp_get_minimum_free_heap_size() };
        log::info!("free heap: {free}, minimum ever: {min}");
    }
    power::deep_sleep_until_rtc_alarm(90);
}
