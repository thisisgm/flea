//! The media surface's tests: the feed, the helper protocol, the sandbox words, the player and the paint.
pub(super) mod audio_ink_tests;
mod ended_tests;
mod fake;
pub(crate) use fake::Root as TestRoot;
mod feed_tests;
mod frame_click_tests;
mod hide_pause_tests;
mod lifecycle_tests;
mod mpris_tests;
mod paint_tests;
mod player_tests;
mod sandbox_tests;
mod sound_follow_tests;

mod preview_quality_tests;
