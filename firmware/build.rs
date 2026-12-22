use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    embuild::espidf::sysenv::output();

    // Fallback for an RTC that lost the time. Cargo runs this script again when a file of this
    // crate changes, so it is the time of the last build that changed something.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the computer's clock is before 1970");
    println!("cargo:rustc-env=BUILD_UNIX_TIME={}", now.as_secs());
}
