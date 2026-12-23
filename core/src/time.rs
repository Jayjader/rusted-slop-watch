#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTimeUtc {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400; // yoe in [0, 399]
    let mp = (m as i64 + 9) % 12; // March = 0
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

impl DateTimeUtc {
    pub fn clamped_timestamp(&self) -> u32 {
        // clamp(1, ...) to exclude 0
        self.to_unix_timestamp().clamp(1, u32::MAX as i64) as u32
    }
    pub fn to_unix_timestamp(&self) -> i64 {
        days_from_civil(self.year as i64, self.month as u32, self.day as u32) * 86_400
            + self.hour as i64 * 3_600
            + self.minute as i64 * 60
            + self.second as i64
    }
}
#[derive(Debug, Clone)]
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
    pub fn date_time(&self) -> &DateTimeUtc {
        match self {
            Self::Valid(dt) | Self::Stale(dt) => dt,
        }
    }
}
