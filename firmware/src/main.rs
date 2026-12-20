mod clock;
mod power;
mod rtc;

fn draw_watchface<
    D: embedded_graphics::prelude::DrawTarget<Color = epd_waveshare::prelude::Color>,
>(
    display: &mut D,
    time: (rtc::DateTimeUtc, bool),
) -> Result<embedded_graphics::prelude::Point, D::Error> {
    use embedded_graphics::prelude::Drawable as _;
    let style = embedded_graphics::mono_font::MonoTextStyle::new(
        &embedded_graphics::mono_font::iso_8859_1::FONT_10X20,
        epd_waveshare::color::Color::Black,
    );
    let display_bbox = display.bounding_box();
    let time_position = embedded_graphics::prelude::Point::new(
        display_bbox.size.width as i32 / 2,
        display_bbox.size.height as i32 / 2,
    );
    let (dt, valid) = time;
    clock::init_timezone();
    if valid {
        let (hour, minute) = clock::local_hm(&rtc::DateTimeUtc {
            year: dt.year,
            month: 6,
            day: 30,
            hour: dt.hour,
            minute: dt.minute,
            second: dt.second,
        });
        log::info!("local hardcoded summer time (check for utc+2): {hour:02}:{minute:02}");
        let (hour, minute) = clock::local_hm(&dt);
        log::info!("local: {hour:02}:{minute:02}");
        embedded_graphics::text::Text::with_alignment(
            &format!("{:>2}:{:02}", hour, minute),
            time_position,
            style,
            embedded_graphics::text::Alignment::Center,
        )
        .draw(display)
    } else {
        embedded_graphics::text::Text::with_alignment(
            "--:--",
            time_position,
            style,
            embedded_graphics::text::Alignment::Center,
        )
        .draw(display)
    }
}
fn draw_todos<D: embedded_graphics::prelude::DrawTarget<Color = epd_waveshare::prelude::Color>>() {
    // if we go for monospace font, this seems like a comfortable reading size
    // &embedded_graphics::mono_font::ascii::FONT_10X20,
}
fn main() {
    // It is necessary to call this function once. Otherwise, some patches to the runtime
    // implemented by esp-idf-sys might not link properly. See https://github.com/esp-rs/esp-idf-template/issues/71
    esp_idf_svc::sys::link_patches();

    // Bind the log crate to the ESP Logging facilities
    esp_idf_svc::log::EspLogger::initialize_default();

    log::info!("Hello, world!");

    let n = power::bump_wake_count();
    log::info!("wake #{n}, cause: {}", power::wake_cause());

    let p = esp_idf_svc::hal::peripherals::Peripherals::take().expect("failed taking Peripherals");
    let pins = p.pins;
    use esp_idf_svc::hal::units::FromValueType as _;

    let i2c = esp_idf_svc::hal::i2c::I2cDriver::new(
        p.i2c0,
        pins.gpio21, // SDA
        pins.gpio22, // SCL
        &esp_idf_svc::hal::i2c::config::Config::new().baudrate(100u32.kHz().into()),
    )
    .expect("failed init of i2c driver");
    let mut rtc = rtc::Pcf8563::new(i2c);
    let (now, valid) = rtc.read().expect("failed reading RTC");
    log::info!("rtc (utc): {now:?}, valid: {valid}");

    // Arm the next tick immediately, before the slow display work.
    rtc.arm_next_minute(now.minute)
        .expect("failed arming rtc alarm");
    log::info!(
        "ctrl2 after arm: {:#010b}",
        rtc.read_ctrl2().unwrap_or(0xFF)
    );

    let mut spi = esp_idf_svc::hal::spi::SpiDeviceDriver::new_single(
        p.spi2,
        pins.gpio18,                              // SCK
        pins.gpio23,                              // MOSI
        None::<esp_idf_svc::hal::gpio::AnyIOPin>, // no MISO, the panel is write-only
        Some(pins.gpio5),                         // CS
        &esp_idf_svc::hal::spi::SpiDriverConfig::new(),
        &esp_idf_svc::hal::spi::config::Config::new().baudrate(4_u32.MHz().into()),
    )
    .expect("failed initing spi device driver");

    let busy = esp_idf_svc::hal::gpio::PinDriver::input(
        pins.gpio19,
        esp_idf_svc::hal::gpio::Pull::Floating,
    )
    .expect("failed grabbing gpio19");
    let dc =
        esp_idf_svc::hal::gpio::PinDriver::output(pins.gpio10).expect("failed grabbing gpio10");
    let rst = esp_idf_svc::hal::gpio::PinDriver::output(pins.gpio9).expect("failed grabbing gpio9");
    let mut delay = esp_idf_svc::hal::delay::Delay::new_default();
    use epd_waveshare::prelude::WaveshareDisplay as _;
    let mut epd =
        epd_waveshare::epd1in54_v2::Epd1in54::new(&mut spi, busy, dc, rst, &mut delay, None)
            .expect("failed constructing epd1in54");
    use embedded_graphics::prelude::DrawTarget as _;
    let mut display = epd_waveshare::epd1in54_v2::Display1in54::default();
    display.clear(epd_waveshare::color::Color::White).ok();
    /*    for (x, y, side, color) in [
            (60, 60, 80, epd_waveshare::color::Color::Black),
            (96, 96, 8, epd_waveshare::color::Color::White),
        ] {
            embedded_graphics::primitives::Rectangle::new(
                embedded_graphics::prelude::Point::new(x, y),
                embedded_graphics::prelude::Size::new(side, side),
            )
            .into_styled(embedded_graphics::primitives::PrimitiveStyle::with_fill(
                color,
            ))
            .draw(&mut display)
            .ok();
        }
    */
    draw_watchface(&mut display, (now, valid)).expect("failed drawing watchface");
    // display updated frame
    epd.update_frame(&mut spi, display.buffer(), &mut delay)
        .expect("failed updating frame");
    epd.display_frame(&mut spi, &mut delay)
        .expect("failed calling display_frame");
    esp_idf_svc::hal::delay::FreeRtos::delay_ms(5000);
    // set the EPD to sleep
    epd.sleep(&mut spi, &mut delay)
        .expect("failed putting the EDP to sleep");
    let free = unsafe { esp_idf_svc::sys::esp_get_free_heap_size() };
    let min = unsafe { esp_idf_svc::sys::esp_get_minimum_free_heap_size() };
    log::info!("free heap: {free}, minimum ever: {min}");
    power::deep_sleep_until_rtc_alarm(90);
}
