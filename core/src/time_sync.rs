use std::time::Duration;
/// Normal resync interval once we have a good time.
pub const RESYNC_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// Minimum gap between attempts, so being away from Wi-Fi doesn't drain the battery
pub const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

/// All times are unix seconds as read from the RTC.
#[derive(Debug)]
pub struct SyncInput {
    pub rtc_valid: bool,
    pub since_last_attempt: Option<Duration>,
    pub since_last_success: Option<Duration>,
}

pub fn sync_due(input: &SyncInput) -> bool {
    match input.since_last_attempt {
        None => true,
        Some(attempt) => {
            if attempt < RETRY_AFTER {
                false
            } else {
                if !input.rtc_valid {
                    true
                } else {
                    input
                        .since_last_success
                        .is_none_or(|success| success >= RESYNC_AFTER)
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
            since_last_attempt: None,
            since_last_success: None,
        };
        assert!(sync_due(&input));
    }
    #[test]
    fn not_due_when_recently_synced() {
        assert!(!sync_due(&SyncInput {
            rtc_valid: true,
            since_last_attempt: Some(Duration::from_secs(7200)),
            since_last_success: Some(Duration::from_secs(7200)),
        }));
    }
    #[test]
    fn due_after_a_day() {
        assert!(sync_due(&SyncInput {
            rtc_valid: true,
            since_last_attempt: Some(RESYNC_AFTER),
            since_last_success: Some(RESYNC_AFTER),
        }))
    }
    #[test]
    fn failures_are_rate_limited() {
        let since_success = RESYNC_AFTER * 2;
        assert!(!sync_due(&SyncInput {
            rtc_valid: false,
            since_last_attempt: Some(Duration::from_secs(60)),
            since_last_success: Some(since_success),
        }));
        let since_success = RESYNC_AFTER * 2;
        assert!(sync_due(&SyncInput {
            rtc_valid: false,
            since_last_attempt: Some(RETRY_AFTER),
            since_last_success: Some(since_success),
        }));
    }
}
