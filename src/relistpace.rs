//! How long a folder that another program keeps writing to rests between two re-lists.

// Twenty times what the last re-list took over a small folder's, which reads on every core; a change waits at most LONGEST_MS for it.
const SMALL_MS: u64 = 10;
const REST: u64 = 20;
const LONGEST_MS: u64 = 3000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pace {
    asked: Option<u64>,
    until: u64,
}

impl Pace {
    /// A re-list that only the watch asked for went out.
    pub fn asked(&mut self, now: u64) {
        self.asked = Some(now);
    }

    /// A listing landed or failed; one the watch did not ask for earns no rest.
    pub fn landed(&mut self, now: u64) -> bool {
        let Some(asked) = self.asked.take() else {
            return false;
        };
        let cost = now.saturating_sub(asked).saturating_sub(SMALL_MS);
        self.until = now.saturating_add(cost.saturating_mul(REST).min(LONGEST_MS));
        true
    }

    /// The earliest time a re-list wanted at `at` may go out.
    pub fn after(&self, at: u64) -> u64 {
        at.max(self.until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rest_grows_with_the_re_list_and_has_a_longest() {
        let mut pace = Pace::default();
        assert_eq!(pace.after(7), 7, "nothing listed yet, nothing to rest from");
        for (cost, rest) in [
            (0, 0),
            (10, 0),
            (11, 20),
            (30, 400),
            (110, 2000),
            (160, 3000),
            (60_000, 3000),
        ] {
            pace.asked(1000);
            pace.landed(1000 + cost);
            assert_eq!(pace.after(0), 1000 + cost + rest, "{cost}");
        }
    }

    #[test]
    fn a_listing_the_watch_did_not_ask_for_earns_no_rest() {
        let mut pace = Pace::default();
        pace.landed(9000);
        assert_eq!(pace.after(0), 0);
        pace.asked(9000);
        pace.landed(9110);
        pace.landed(20_000);
        assert_eq!(pace.after(0), 11_110);
    }
}
