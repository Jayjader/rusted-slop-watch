/// Normal resync interval once we have a good time.
pub const RESYNC_AFTER_SECS: u32 = 24 * 60 * 60;

/// Minimum gap between attempts, so being away from Wi-Fi doesn't drain the battery
pub const RETRY_AFTER_SECS: u32 = 60 * 60;

/// All times are unix seconds as read from the RTC.
#[derive(Debug)]
pub struct SyncInput {
    pub rtc_valid: bool,
    pub last_attempt: Option<u32>,
    pub last_success: Option<u32>,
}

pub fn sync_due(input: &SyncInput) -> bool {
    match input.last_attempt {
        None => true,
        Some(attempt) => {
            if attempt < RETRY_AFTER_SECS {
                false
            } else {
                if !input.rtc_valid {
                    true
                } else {
                    input
                        .last_success
                        .is_none_or(|success| success >= RESYNC_AFTER_SECS)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn due_after_reset() {
        let input = SyncInput {
            rtc_valid: true,
            last_attempt: None,
            last_success: None,
        };
        assert!(sync_due(&input));
    }
    #[test]
    fn not_due_when_recently_synced() {
        assert!(!sync_due(&SyncInput {
            rtc_valid: true,
            last_attempt: Some(7200),
            last_success: Some(7200),
        }));
    }
    #[test]
    fn due_after_a_day() {
        assert!(sync_due(&SyncInput {
            rtc_valid: true,
            last_attempt: Some(RESYNC_AFTER_SECS),
            last_success: Some(RESYNC_AFTER_SECS),
        }))
    }
    #[test]
    fn failures_are_rate_limited() {
        let since_success = RESYNC_AFTER_SECS * 2;
        assert!(!sync_due(&SyncInput {
            rtc_valid: false,
            last_attempt: Some(60),
            last_success: Some(since_success),
        }));
        let since_success = RESYNC_AFTER_SECS * 2;
        assert!(sync_due(&SyncInput {
            rtc_valid: false,
            last_attempt: Some(RETRY_AFTER_SECS),
            last_success: Some(since_success),
        }));
    }
}
