use esp_idf_svc::sys as esp_sys;
use watchy_core::datetime::DateTimeUtc;

const TZ_FRANCE: &str = "CET-1CEST,M3.5.0,M10.5.0/3";

/// Call once at startup. ESP-IDF defaults to UTC until TZ is set.
pub fn init_timezone() {
    // set_var is `unsafe` in edition 2024; wrap it there.
    std::env::set_var("TZ", TZ_FRANCE);
    unsafe { esp_sys::tzset() };
}

/// When the firmware was built: a rough time to start from when the RTC has lost its own.
pub fn build_time() -> Option<DateTimeUtc> {
    let secs = env!("BUILD_UNIX_TIME").parse().ok()?;
    Some(DateTimeUtc::from_unix(secs))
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

pub fn to_unix(dt: &DateTimeUtc) -> i64 {
    days_from_civil(dt.year as i64, dt.month as u32, dt.day as u32) * 86_400
        + dt.hour as i64 * 3_600
        + dt.minute as i64 * 60
        + dt.second as i64
}

/// Return local (hours, minutes) in the timezone set by `init_timezone`.
pub fn local_hm(dt: &DateTimeUtc) -> (u32, u32) {
    let t = to_unix(dt) as esp_sys::time_t; // i64 on IDF 5.x, i32 on older
    let mut tm: esp_sys::tm = unsafe { core::mem::zeroed() };
    unsafe { esp_sys::localtime_r(&t, &mut tm) };
    (tm.tm_hour as u32, tm.tm_min as u32)
}
