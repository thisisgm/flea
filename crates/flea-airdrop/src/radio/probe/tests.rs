use super::*;

// spec: AWDL-11
#[test]
fn only_the_social_channels() {
    assert_eq!(social_channel(2437), Some(6));
    assert_eq!(social_channel(5220), Some(44));
    assert_eq!(social_channel(5745), Some(149));
    for f in [2412, 5180, 5300, 5240] {
        assert_eq!(social_channel(f), None, "{f}");
    }
    assert_eq!(social_freq(149), Some(5745));
    assert_eq!(social_freq(36), None);
}
