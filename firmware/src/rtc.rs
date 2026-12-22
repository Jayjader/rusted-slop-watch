use esp_idf_svc::hal::delay::TickType;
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

#[derive(Debug)]
pub enum RtcReading {
    Valid(DateTimeUtc),
    Stale(DateTimeUtc),
}

impl RtcReading {
    pub fn minute(&self) -> u8 {
        match self {
            Self::Valid(dt) | Self::Stale(dt) => dt.minute,
        }
    }
}
impl<'d> Pcf8563<'d> {
    pub fn new(i2c: I2cDriver<'d>) -> Self {
        Self { i2c }
    }
    /// The I2C bus, which the RTC shares with the accelerometer.
    pub fn bus(&mut self) -> &mut I2cDriver<'d> {
        &mut self.i2c
    }
    /// Returns (time, valid). `valid` is false if the VL flag is set,
    /// meaning the oscillator stopped or voltage dropped and the time can't be trusted.
    pub fn read(&mut self) -> Result<RtcReading, esp_idf_svc::sys::EspError> {
        let mut b = [0u8; 7];
        self.i2c
            .write_read(ADDR, &[REG_SECONDS], &mut b, I2C_TIMEOUT)?;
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
        use RtcReading::*;
        Ok(if valid { Valid(dt) } else { Stale(dt) })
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
        self.i2c.write(ADDR, &buf, I2C_TIMEOUT)
    }
}

/// Longest wait for one I2C exchange. They take about 1 ms at 100 kHz; a stuck bus must end in an
/// error, not hold the watch awake.
const I2C_TIMEOUT: esp_idf_svc::sys::TickType_t = TickType::new_millis(100).ticks();

const REG_CTRL2: u8 = 0x01;
const REG_CLKOUT: u8 = 0x0D;
const REG_MIN_ALARM: u8 = 0x09; // 0x09..=0x0C: minute, hour, day, weekday alarms

const AE: u8 = 0x80; // alarm enable bit: 1 = this field is IGNORED, 0 = must match

// Control_status_2 bits
const CTRL2_TF: u8 = 1 << 2; // time flag
const CTRL2_AIE: u8 = 1 << 1; // alarm interrupt enable

impl<'d> Pcf8563<'d> {
    /// Arms the alarm for the start of the next minute and clears any pending alarm flag
    /// (which releases INT). Intended to be called right after `read`, on every wake.
    pub fn arm_next_minute(&mut self, now_minute: u8) -> Result<(), esp_idf_svc::sys::EspError> {
        let next = (now_minute.min(59) + 1) % 60;
        // Minute alarm enabled (AE = 0); hour, day and weekday ignored (AE = 1).
        self.i2c.write(
            ADDR,
            &[REG_MIN_ALARM, bin_to_bcd(next), AE, AE, AE],
            I2C_TIMEOUT,
        )?;
        // Control_status_2: AIE = 1 and AF = 0 (writing 0 clears the alarm flag).
        // TF = 1 because writing 1 to a flag bit leaves it unchanged, and we don't use the timer.
        self.i2c
            .write(ADDR, &[REG_CTRL2, CTRL2_AIE | CTRL2_TF], I2C_TIMEOUT)
    }
    /// Stops the 32.768 kHz square wave on CLKOUT. It is on after the RTC powers up, and nothing
    /// on the watch uses it. FE (bit 7) = 0 inhibits the output (datasheet, table 22).
    pub fn disable_clkout(&mut self) -> Result<(), esp_idf_svc::sys::EspError> {
        self.i2c.write(ADDR, &[REG_CLKOUT, 0x00], I2C_TIMEOUT)
    }
    /// For debugging: Control_status_2 (bit 3 = AF alarm flage, bit 1 = AIE).
    pub fn read_ctrl2(&mut self) -> Result<u8, esp_idf_svc::sys::EspError> {
        let mut b = [0u8; 1];
        self.i2c
            .write_read(ADDR, &[REG_CTRL2], &mut b, I2C_TIMEOUT)?;
        Ok(b[0])
    }
}
