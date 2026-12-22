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

/// Return local (hours, minutes) in the timezone set by `init_timezone`.
pub fn local_hm(dt: &DateTimeUtc) -> (u32, u32) {
    let t = dt.to_unix() as esp_sys::time_t; // i64 on IDF 5.x, i32 on older
    let mut tm: esp_sys::tm = unsafe { core::mem::zeroed() };
    unsafe { esp_sys::localtime_r(&t, &mut tm) };
    (tm.tm_hour as u32, tm.tm_min as u32)
}
