//! Windows counterpart for Linux `udiskierule` (`udiskie` does not exist on Windows).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Config {
    #[default]
    Absent,
    Flea,
    User,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub installed: bool,
    pub config: Config,
    pub custom_config: bool,
}

pub const RESTART_YOURSELF: &str = "so restart it yourself: ";

pub fn inspect() -> Facts {
    Facts::default()
}
