#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    Full,
    Partial,
}

#[derive(Debug)]
pub struct RefreshInput {
    /// false after power-on/reset: we don't know what the panel RAM holds
    pub panel_known: bool,
    pub ticks_since_full: u32,
    pub full_every: u32,
    /// mode switch (watchface <-> gemini client), or anything that changes the whole screen
    pub screen_changed: bool,
    /// local minute, if we want to line full refreshes up with the clock
    pub minute: u32,
}

pub fn next_refresh(input: &RefreshInput) -> Refresh {
    if !input.panel_known || input.ticks_since_full >= input.full_every || input.screen_changed {
        Refresh::Full
    } else {
        Refresh::Partial
    }
}

#[test]
fn partial_refresh_conditions() {
    let input = RefreshInput {
        panel_known: true,
        ticks_since_full: 3,
        full_every: 30,
        screen_changed: false,
        minute: 7,
    };
    assert_eq!(next_refresh(&input), Refresh::Partial);
}
#[test]
fn full_refresh_on_unknown_panel_state() {
    let input = RefreshInput {
        panel_known: false,
        ticks_since_full: 3,
        full_every: 30,
        screen_changed: false,
        minute: 7,
    };
    assert_eq!(next_refresh(&input), Refresh::Full);
}
#[test]
fn full_refresh_when_enough_time_passed_since_last_full() {
    let input = RefreshInput {
        panel_known: true,
        ticks_since_full: 30,
        full_every: 30,
        screen_changed: false,
        minute: 7,
    };
    assert_eq!(next_refresh(&input), Refresh::Full);
}
#[test]
fn full_refresh_when_tick_count_is_past_the_limit() {
    let input = RefreshInput {
        panel_known: true,
        ticks_since_full: 31,
        full_every: 30,
        screen_changed: false,
        minute: 7,
    };
    assert_eq!(next_refresh(&input), Refresh::Full);
}
#[test]
fn full_refresh_when_screen_changed() {
    let input = RefreshInput {
        panel_known: true,
        ticks_since_full: 3,
        full_every: 30,
        screen_changed: true,
        minute: 7,
    };
    assert_eq!(next_refresh(&input), Refresh::Full);
}
