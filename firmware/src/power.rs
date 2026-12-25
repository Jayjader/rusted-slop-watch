use core::sync::atomic::{AtomicU32, Ordering};
use esp_idf_svc::sys as esp_sys;
use std::sync::atomic::AtomicBool;

// Lives in RTC slow memory => survives a deep sleep
// Initialised to 0 on a real power-on/reset
#[link_section = ".rtc.data"]
static WAKE_COUNT: AtomicU32 = AtomicU32::new(0);
#[link_section = ".rtc.data"]
pub(crate) static TICKS_SINCE_FULL: AtomicU32 = AtomicU32::new(0);
#[link_section = ".rtc.data"]
pub(crate) static PANEL_KNOWN: AtomicBool = AtomicBool::new(false);

#[link_section = ".rtc.data"]
pub(crate) static LAST_TIME_SYNC_ATTEMPT: AtomicU32 = AtomicU32::new(0);
#[link_section = ".rtc.data"]
pub(crate) static LAST_TIME_SYNC_SUCCESS: AtomicU32 = AtomicU32::new(0);

pub fn bump_wake_count() -> u32 {
    WAKE_COUNT.fetch_add(1, Ordering::Relaxed) + 1
}

#[derive(Debug, Clone, Copy)]
pub enum WakeCause {
    PowerOnOrReset,
    Timer,
    RtcAlarm,
    Button,
    Other(esp_sys::esp_sleep_source_t),
}
pub fn wake_cause() -> WakeCause {
    match unsafe { esp_sys::esp_sleep_get_wakeup_cause() } {
        esp_sys::esp_sleep_source_t_ESP_SLEEP_WAKEUP_UNDEFINED => WakeCause::PowerOnOrReset,
        esp_sys::esp_sleep_source_t_ESP_SLEEP_WAKEUP_TIMER => WakeCause::Timer,
        esp_sys::esp_sleep_source_t_ESP_SLEEP_WAKEUP_EXT0 => WakeCause::RtcAlarm,
        esp_sys::esp_sleep_source_t_ESP_SLEEP_WAKEUP_EXT1 => WakeCause::Button,
        other => WakeCause::Other(other),
    }
}

impl std::fmt::Display for WakeCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WakeCause::PowerOnOrReset => write!(f, "power-on / reset"),
            WakeCause::Timer => write!(f, "timer"),
            WakeCause::RtcAlarm => write!(f, "ext0 (rtc alarm)"),
            WakeCause::Button => write!(f, "ext1 (button)"),
            WakeCause::Other(other) => write!(f, "other: {other}"),
        }
    }
}

const RTC_INT_GPIO: esp_sys::gpio_num_t = esp_sys::gpio_num_t_GPIO_NUM_27;

pub fn deep_sleep_until_rtc_alarm(backup_secs: u64) -> ! {
    unsafe {
        // INT is open-drain and active low. The board should have a pull-up,
        // but enabling the RTC-domain one is cheap insurance (verify?)
        esp_sys::gpio_pullup_en(RTC_INT_GPIO);

        let err = esp_sys::esp_sleep_enable_ext0_wakeup(RTC_INT_GPIO, 0);
        assert_eq!(err, 0, "ext0 wakeup setup failed");

        // Safety net: if the alarm is missed we still wake.
        deep_sleep_for_secs(backup_secs);
    }
}
pub fn deep_sleep_for_secs(secs: u64) -> ! {
    unsafe {
        esp_sys::esp_sleep_enable_timer_wakeup(secs * 1_000_000);
        esp_sys::esp_deep_sleep_start()
    }
}

#[derive(Debug)]
pub enum LightSleepWakeReason {
    PinReadsLow,
    TimeoutReached,
}

/// Light-sleeps until `pin` reads low or timeout reached.
pub fn light_sleep_until_low(pin: esp_sys::gpio_num_t, timeout_us: u32) -> LightSleepWakeReason {
    use LightSleepWakeReason::*;
    if unsafe { esp_sys::gpio_get_level(pin) } == 0 {
        return PinReadsLow;
    }
    let deadline = unsafe { esp_sys::esp_timer_get_time() } + timeout_us as i64;
    let mut reason = PinReadsLow;
    unsafe {
        esp_sys::gpio_wakeup_enable(pin, esp_sys::gpio_int_type_t_GPIO_INTR_LOW_LEVEL);
        esp_sys::esp_sleep_enable_gpio_wakeup();

        while esp_sys::gpio_get_level(pin) != 0 {
            let left = deadline - esp_sys::esp_timer_get_time();
            if left <= 0 {
                reason = TimeoutReached;
                break;
            }
            // backup, in case pin never goes low
            esp_sys::esp_sleep_enable_timer_wakeup(left as u64);
            esp_sys::esp_light_sleep_start(); // execution resumes here on wake
        }

        // don't let light sleep side-effects leak into later deep sleep(s)
        esp_sys::gpio_wakeup_disable(pin);
        esp_sys::esp_sleep_disable_wakeup_source(esp_sys::esp_sleep_source_t_ESP_SLEEP_WAKEUP_GPIO);
        esp_sys::esp_sleep_disable_wakeup_source(
            esp_sys::esp_sleep_source_t_ESP_SLEEP_WAKEUP_TIMER,
        );
    }
    reason
}
