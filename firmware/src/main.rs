use embedded_graphics::prelude::{DrawTarget, Point};
use epd_waveshare::prelude::{Color, WaveshareDisplay as _};

mod clock;
mod power;
mod rtc;

fn draw_watchface<D: DrawTarget<Color = Color>>(
    display: &mut D,
    time_reading: (rtc::RtcReading),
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

fn drive_rtc(
    i2c0: esp_idf_svc::hal::i2c::I2C0,
    sda: esp_idf_svc::hal::gpio::Gpio21,
    scl: esp_idf_svc::hal::gpio::Gpio22,
) -> rtc::RtcReading {
    use esp_idf_svc::hal::units::FromValueType as _;
    let i2c = esp_idf_svc::hal::i2c::I2cDriver::new(
        i2c0,
        sda,
        scl,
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

/// drive electronic paper display
fn drive_epd(
    spi: esp_idf_svc::hal::spi::SPI2<'static>,
    sck: esp_idf_svc::hal::gpio::Gpio18,
    mosi: esp_idf_svc::hal::gpio::Gpio23,
    cs: esp_idf_svc::hal::gpio::Gpio5,
    busy: esp_idf_svc::hal::gpio::Gpio19,
    dc: esp_idf_svc::hal::gpio::Gpio10,
    rst: esp_idf_svc::hal::gpio::Gpio9,
    time_reading_on_wakeup: rtc::RtcReading,
) {
    use esp_idf_svc::hal::gpio as esp_gpio;
    use esp_idf_svc::hal::spi as esp_spi;
    use esp_idf_svc::hal::units::FromValueType as _;

    let mut spi = esp_idf_svc::hal::spi::SpiDeviceDriver::new_single(
        spi,
        sck,
        mosi,
        None::<esp_gpio::AnyIOPin>, // no MISO, the panel is write-only
        Some(cs),
        &esp_spi::SpiDriverConfig::new(),
        &esp_spi::config::Config::new().baudrate(4_u32.MHz().into()),
    )
    .expect("failed initing spi device driver");

    let busy =
        esp_gpio::PinDriver::input(busy, esp_gpio::Pull::Floating).expect("failed grabbing gpio19");
    let dc = esp_gpio::PinDriver::output(dc).expect("failed grabbing gpio10");
    let rst = esp_gpio::PinDriver::output(rst).expect("failed grabbing gpio9");
    let mut delay = esp_idf_svc::hal::delay::Delay::new_default();
    let mut epd =
        epd_waveshare::epd1in54_v2::Epd1in54::new(&mut spi, busy, dc, rst, &mut delay, None)
            .expect("failed constructing epd1in54");
    let mut display = epd_waveshare::epd1in54_v2::Display1in54::default();
    display
        .clear(Color::White)
        .expect("failed clearing display");
    draw_watchface(&mut display, time_reading_on_wakeup).expect("failed drawing watchface");
    // display updated frame
    epd.update_frame(&mut spi, display.buffer(), &mut delay)
        .expect("failed updating frame");
    epd.display_frame(&mut spi, &mut delay)
        .expect("failed calling display_frame");
    esp_idf_svc::hal::delay::FreeRtos::delay_ms(500);
    // set the EPD to sleep
    epd.sleep(&mut spi, &mut delay)
        .expect("failed putting the EDP to sleep");
}

fn main() {
    // It is necessary to call this function once. Otherwise, some patches to the runtime
    // implemented by esp-idf-sys might not link properly. See https://github.com/esp-rs/esp-idf-template/issues/71
    esp_idf_svc::sys::link_patches();

    // Bind the log crate to the ESP Logging facilities
    esp_idf_svc::log::EspLogger::initialize_default();

    log::info!("Hello, world!");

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
        let rtc_reading = drive_rtc(peripherals.i2c0, pins.gpio21, pins.gpio22);
        drive_epd(
            peripherals.spi2,
            pins.gpio18,
            pins.gpio23,
            pins.gpio5,
            pins.gpio19,
            pins.gpio10,
            pins.gpio9,
            rtc_reading,
        );
    }
    {
        let free = unsafe { esp_idf_svc::sys::esp_get_free_heap_size() };
        let min = unsafe { esp_idf_svc::sys::esp_get_minimum_free_heap_size() };
        log::info!("free heap: {free}, minimum ever: {min}");
    }
    power::deep_sleep_until_rtc_alarm(90);
}
