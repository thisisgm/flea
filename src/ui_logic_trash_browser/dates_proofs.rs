use super::{days_from_civil, days_in};

#[kani::proof]
fn valid_days_have_consecutive_offsets_within_their_month() {
    let year = i64::from(kani::any_where(|year: &u16| *year <= 9999));
    let month = u32::from(kani::any_where(|month: &u8| (1..=12).contains(month)));
    let last = days_in(year, month);
    let day = u32::from(kani::any_where(|day: &u8| *day > 0 && u32::from(*day) <= last));
    assert_eq!(
        days_from_civil(year, month, day) - days_from_civil(year, month, 1),
        i64::from(day - 1),
    );
    assert_eq!(days_from_civil(1970, 1, 1), 0);
}
