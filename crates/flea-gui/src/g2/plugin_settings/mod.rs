//! Settings, Plugins: the installed list, each plugin's page, Add, Update, Remove and the failed state, over the backend's plugins request.
mod act;
mod airdrop;
mod card;
pub mod glyphs;
mod input;
pub(crate) mod load;
pub mod mark;
pub mod page;
pub mod recipe;
mod scroll;
pub mod seam;
mod search;
pub mod view;

#[cfg(test)]
mod airdrop_tests;
#[cfg(test)]
mod choice_reveal_tests;
#[cfg(test)]
mod choice_tests;
#[cfg(test)]
mod controls_tests;
#[cfg(test)]
mod fact_tests;
#[cfg(test)]
mod field_edit_tests;
#[cfg(test)]
mod gate_tests;
#[cfg(test)]
mod page_tests;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod recipe_tests;
#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod view_tests;

#[cfg(test)]
mod ime_tests;
