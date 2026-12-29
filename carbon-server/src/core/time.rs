//! Single source of Unix timestamps across the backend.

use std::time::{SystemTime, UNIX_EPOCH};

/// Current Unix timestamp in whole seconds.
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Current Unix timestamp in milliseconds.
#[allow(dead_code)]
pub fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_reasonable_and_monotonic() {
        let s1 = now_secs();
        let ms = now_millis();
        assert!(
            s1 > 1_700_000_000,
            "expected modern epoch seconds, got {s1}"
        );
        assert!(ms >= (s1 as u128) * 1000);
    }
}
