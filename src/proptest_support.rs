use proptest::test_runner::{Config, RngSeed};

const PROPTEST_SEED: u64 = 0x4445_5409;
const PROPTEST_CASES: u32 = 256;

pub(crate) fn proptest_config() -> Config {
    Config {
        rng_seed: RngSeed::Fixed(PROPTEST_SEED),
        failure_persistence: None,
        ..Config::with_cases(PROPTEST_CASES)
    }
}
