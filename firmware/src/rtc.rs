use esp_idf_svc::hal::delay::BLOCK;
use esp_idf_svc::hal::i2c::I2cDriver;

const ADDR: u8 = 0x51;
const REG_SECONDS: u8 = 0x02; // seconds, minutes, hours, days, weekdays, months, years

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTimeUtc {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

pub struct Pcf8563<'d> {
    i2c: I2cDriver<'d>,
}

fn bcd_to_bin(b: u8) -> u8 {
    (b >> 4) * 10 + (b & 0x0F)
}
fn bin_to_bcd(v: u8) -> u8 {
    ((v / 10) << 4) | (v % 10)
}

impl<'d> Pcf8563<'d> {
    pub fn new(i2c: I2cDriver<'d>) -> Self {
        Self { i2c }
    }
    /// Returns (time, valid). `valid` is false if the VL flag is set,
    /// meaning the oscillator stopped or voltage dropped and the time can't be trusted.
    pub fn read(&mut self) -> Result<(DateTimeUtc, bool), esp_idf_svc::sys::EspError> {
        let mut b = [0u8; 7];
        self.i2c.write_read(ADDR, &[REG_SECONDS], &mut b, BLOCK)?;
        let valid = b[0] & 0x80 == 0;
        let century = if b[5] & 0x80 != 0 { 1900 } else { 2000 }; // C bit
        let dt = DateTimeUtc {
            second: bcd_to_bin(b[0] & 0x7F),
            minute: bcd_to_bin(b[1] & 0x7F),
            hour: bcd_to_bin(b[2] & 0x3F),
            day: bcd_to_bin(b[3] & 0x3F),
            // b[4] is the weekday, we don't use it
            month: bcd_to_bin(b[5] & 0x1F),
            year: century + bcd_to_bin(b[6]) as u16,
        };
        Ok((dt, valid))
    }
    /// Writes the time and clears the VL flag (bit 7 of the seconds register is
    /// cleared by writing a plain BCD seconds value).
    pub fn set(&mut self, dt: &DateTimeUtc) -> Result<(), esp_idf_svc::sys::EspError> {
        let yy = (dt.year % 100) as u8;
        let buf = [
            REG_SECONDS,
            bin_to_bcd(dt.second), // bit 7 = 0 clears VL
            bin_to_bcd(dt.minute),
            bin_to_bcd(dt.hour),
            bin_to_bcd(dt.day),
            0, // weekday: unused
            bin_to_bcd(dt.month),
            bin_to_bcd(yy),
        ];
        self.i2c.write(ADDR, &buf, BLOCK)
    }
}
