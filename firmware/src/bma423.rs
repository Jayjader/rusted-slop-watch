//! BMA423 accelerometer. Nothing uses it yet, so all this does is put it to sleep.
use esp_idf_svc::hal::delay::TickType;
use esp_idf_svc::hal::i2c::I2cDriver;

const ADDR: u8 = 0x18; // BMA4_I2C_ADDR_PRIMARY, as the stock firmware uses
const REG_CMD: u8 = 0x7E;
const CMD_SOFT_RESET: u8 = 0xB6;
const I2C_TIMEOUT: esp_idf_svc::sys::TickType_t = TickType::new_millis(100).ticks();

/// Resets the chip to its power-on state, where the accelerometer is off.
/// The stock firmware leaves it measuring at 100 Hz, and it keeps that setting through a
/// reflash, as long as the battery stays connected.
pub fn soft_reset(i2c: &mut I2cDriver) -> Result<(), esp_idf_svc::sys::EspError> {
    i2c.write(ADDR, &[REG_CMD, CMD_SOFT_RESET], I2C_TIMEOUT)
}
