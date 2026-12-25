//! Which transfer roots lines also belong to a window owner.
use flea::json::{field_str, field_usize};

/// Request-bearing roots lines carry the job identity a send card needs for cancellation.
/// Ordinary roots lines remain internal to the worker's eject/transfer tracking.
pub(crate) fn forwards_roots(line: &str) -> bool {
    field_str(line, "t").as_deref() == Some("roots") && field_usize(line, "requestId").is_some()
}

#[cfg(test)]
mod tests {
    use super::forwards_roots;

    #[test]
    fn request_roots_are_forwarded_but_plain_roots_stay_internal() {
        assert!(forwards_roots(
            r#"{"t":"roots","id":41,"job":true,"kind":"send","requestId":7,"paths":[]}"#
        ));
        assert!(!forwards_roots(
            r#"{"t":"roots","id":42,"job":true,"kind":"move","paths":[]}"#
        ));
        assert!(!forwards_roots(
            r#"{"t":"job","id":41,"job":true,"requestId":7}"#
        ));
    }
}
