#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTimeUtc {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl DateTimeUtc {
    /// From seconds since 1970-01-01 (Howard Hinnant's `civil_from_days`).
    pub fn from_unix(secs: u64) -> Self {
        let days = secs / 86_400;
        let in_day = secs % 86_400;
        let z = days + 719_468; // days since 0000-03-01
        let era = z / 146_097;
        let doe = z % 146_097;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153; // March = 0
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = era * 400 + yoe + u64::from(month <= 2);
        Self {
            year: year as u16,
            month: month as u8,
            day: (doy - (153 * mp + 2) / 5 + 1) as u8,
            hour: (in_day / 3_600) as u8,
            minute: (in_day / 60 % 60) as u8,
            second: (in_day % 60) as u8,
        }
    }
}

#[test]
fn from_unix_matches_known_dates() {
    for (secs, (year, month, day, hour, minute, second)) in [
        (0, (1970, 1, 1, 0, 0, 0)),
        (1_709_251_199, (2024, 2, 29, 23, 59, 59)), // leap day
        (1_709_251_200, (2024, 3, 1, 0, 0, 0)),
        (1_798_761_599, (2026, 12, 31, 23, 59, 59)), // year change
        (1_798_761_600, (2027, 1, 1, 0, 0, 0)),
        (4_107_542_400, (2100, 3, 1, 0, 0, 0)), // 2100 is not a leap year
    ] {
        let expected = DateTimeUtc {
            year,
            month,
            day,
            hour,
            minute,
            second,
        };
        assert_eq!(DateTimeUtc::from_unix(secs), expected);
    }
}
