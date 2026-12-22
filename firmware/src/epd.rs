// firmware/src/epd.rs: SSD1681 driver following the stock Watchy sequence
use embedded_hal::{
    delay::DelayNs,
    digital::{InputPin, OutputPin},
    spi::SpiDevice,
};

pub const W: u32 = 200;
pub const H: u32 = 200;

/// How long the controller gets to raise BUSY after a command. The datasheet gives no figure;
/// GxEPD2, used by the stock firmware, waits as long.
const BUSY_MARGIN_MS: u32 = 1;
const BUSY_TIMEOUT_US: u32 = 5_000_000;

#[derive(Debug)]
pub enum EpdError<E> {
    Spi(E),
    /// BUSY stayed high: what the panel shows and holds in RAM is unknown.
    BusyTimeout,
}
impl<E> From<E> for EpdError<E> {
    fn from(e: E) -> Self {
        Self::Spi(e)
    }
}

pub struct Ssd1681<SPI, BUSY, DC, RST> {
    spi: SPI,
    busy: BUSY,
    dc: DC,
    rst: RST,
}

impl<SPI: SpiDevice, BUSY: InputPin, DC: OutputPin, RST: OutputPin> Ssd1681<SPI, BUSY, DC, RST> {
    pub fn new(spi: SPI, busy: BUSY, dc: DC, rst: RST) -> Self {
        Self { spi, busy, dc, rst }
    }

    fn cmd(&mut self, c: u8, data: &[u8]) -> Result<(), SPI::Error> {
        self.dc.set_low().ok();
        self.spi.write(&[c])?;
        self.dc.set_high().ok();
        if !data.is_empty() {
            self.spi.write(data)?;
        }
        Ok(())
    }

    fn wait_idle(&mut self) -> Result<(), EpdError<SPI::Error>> {
        use crate::power::{light_sleep_until_low, LightSleepWakeReason};
        // Read too early, BUSY is still low and the controller looks idle.
        esp_idf_svc::hal::delay::Ets::delay_ms(BUSY_MARGIN_MS);
        // BUSY is high while the controller is working
        let busy_pin = esp_idf_svc::sys::gpio_num_t_GPIO_NUM_19;
        match light_sleep_until_low(busy_pin, BUSY_TIMEOUT_US) {
            LightSleepWakeReason::PinReadsLow => Ok(()),
            LightSleepWakeReason::TimeoutReached => Err(EpdError::BusyTimeout),
        }
    }

    /// Wakes from deep sleep (or cold start) and configures the controller.
    /// Mirrors WatchyDisplay::_InitDisplay + _PowerOn.
    pub fn wake(&mut self, delay: &mut impl DelayNs) -> Result<(), EpdError<SPI::Error>> {
        self.rst.set_low().ok();
        delay.delay_ms(2);
        self.rst.set_high().ok();
        delay.delay_ms(10);
        self.wait_idle()?;

        self.cmd(0x01, &[0xC7, 0x00, 0x00])?; // driver output control
        self.cmd(0x0C, &[0xF4, 0xF4, 0xF4, 0x00])?; // booster soft start (shorter)
        self.cmd(0x18, &[0x80])?; // internal temperature sensor
        self.cmd(0x3C, &[0x05])?; // border waveform (0x02 = dark)
        self.set_full_window()?;
        self.cmd(0x22, &[0xF8])?; // power on
        self.cmd(0x20, &[])?;
        self.wait_idle()
    }

    fn set_full_window(&mut self) -> Result<(), SPI::Error> {
        self.cmd(0x11, &[0x03])?; // x+, y+
        self.cmd(0x44, &[0x00, ((W - 1) / 8) as u8])?;
        self.cmd(0x45, &[0x00, 0x00, (H - 1) as u8, 0x00])?;
        self.cmd(0x4E, &[0x00])?;
        self.cmd(0x4F, &[0x00, 0x00])
    }

    fn write_plane(&mut self, plane: u8, buf: &[u8]) -> Result<(), SPI::Error> {
        self.set_full_window()?;
        self.cmd(plane, buf) // 0x24 = current, 0x26 = previous
    }

    /// Full refresh: both planes get the image, then the slow waveform (~2.6 s).
    pub fn show_full(&mut self, buf: &[u8]) -> Result<(), EpdError<SPI::Error>> {
        self.write_plane(0x26, buf)?;
        self.write_plane(0x24, buf)?;
        self.trigger_update(0xF4)
    }

    /// Partial refresh (~0.5 s): only 0x24 is written, as on the stock firmware.
    pub fn show_partial(&mut self, buf: &[u8]) -> Result<(), EpdError<SPI::Error>> {
        self.write_plane(0x24, buf)?;
        self.trigger_update(0xFC)?;
        self.write_plane(0x24, buf)?; // stock's writeImageAgain
        Ok(())
    }

    /// Every refresh has already waited for the panel. After a timeout, waiting again would only
    /// cost another 5 s: the next `wake` resets the panel anyway.
    pub fn sleep(&mut self) -> Result<(), EpdError<SPI::Error>> {
        self.cmd(0x10, &[0x01])?; // deep sleep mode 1, RAM retained
        Ok(())
    }

    fn trigger_update(&mut self, arg: u8) -> Result<(), EpdError<SPI::Error>> {
        self.cmd(0x22, &[arg])?;
        self.cmd(0x20, &[])?;
        let t0 = unsafe { esp_idf_svc::sys::esp_timer_get_time() };
        let busy_right_after = self.busy.is_high().unwrap_or(false);
        self.wait_idle()?;
        let waited = unsafe { esp_idf_svc::sys::esp_timer_get_time() } - t0;
        log::info!(
            "update {arg:#04x}: busy right after trigger = {busy_right_after}, waited {waited} us"
        );
        Ok(())
    }
}
