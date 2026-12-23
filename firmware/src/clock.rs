use esp_idf_svc::sys as esp_sys;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TZ_FRANCE: &str = "CET-1CEST,M3.5.0,M10.5.0/3";

/// Call once at startup. ESP-IDF defaults to UTC until TZ is set.
pub fn init_timezone() {
    // set_var is `unsafe` in edition 2024; wrap it there.
    std::env::set_var("TZ", TZ_FRANCE);
    unsafe { esp_sys::tzset() };
}

/// Waits for the system clock to reach the next whole second and returns it.
/// Used to accurately set the RTC (which only stores whole seconds).
pub fn wait_for_next_second() -> watchy_core::time::DateTimeUtc {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    std::thread::sleep(Duration::from_secs(1) - Duration::from_nanos(now.subsec_nanos().into()));
    from_unix(now.as_secs() as i64 + 1)
}

fn from_unix(t: i64) -> watchy_core::time::DateTimeUtc {
    let t = t as esp_sys::time_t;
    let mut tm: esp_sys::tm = unsafe { core::mem::zeroed() };
    unsafe { esp_sys::gmtime_r(&t, &mut tm) };
    watchy_core::time::DateTimeUtc {
        year: (tm.tm_year + 1900) as u16,
        month: (tm.tm_mon + 1) as u8,
        day: tm.tm_mday as u8,
        hour: tm.tm_hour as u8,
        minute: tm.tm_min as u8,
        second: tm.tm_sec as u8,
    }
}

/// Return local (hours, minutes) in the timezone set by `init_timezone`.
pub fn local_hm(dt: &watchy_core::time::DateTimeUtc) -> (u32, u32) {
    let t = dt.to_unix_timestamp() as esp_sys::time_t; // i64 on IDF 5.x, i32 on older
    let mut tm: esp_sys::tm = unsafe { core::mem::zeroed() };
    unsafe { esp_sys::localtime_r(&t, &mut tm) };
    (tm.tm_hour as u32, tm.tm_min as u32)
}
