//! Binary-coded decimal, as RTC chips store their digits: 0x59 means 59.

pub fn bcd_to_bin(b: u8) -> u8 {
    (b >> 4) * 10 + (b & 0x0F)
}

pub fn bin_to_bcd(v: u8) -> u8 {
    ((v / 10) << 4) | (v % 10)
}

#[test]
fn round_trips_every_two_digit_value() {
    for v in 0..=99 {
        assert_eq!(bcd_to_bin(bin_to_bcd(v)), v);
    }
}

#[test]
fn matches_known_values() {
    assert_eq!(bin_to_bcd(0), 0x00);
    assert_eq!(bin_to_bcd(9), 0x09);
    assert_eq!(bin_to_bcd(10), 0x10);
    assert_eq!(bin_to_bcd(59), 0x59);
    assert_eq!(bcd_to_bin(0x23), 23);
}
