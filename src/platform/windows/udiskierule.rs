//! Windows counterpart for Linux `udiskierule` (`udiskie` does not exist on Windows).

pub const RESTART_YOURSELF: &str = "so restart it yourself: ";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub installed: bool,
    pub config: Config,
    pub custom_config: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Config {
    #[default]
    Absent,
    Flea,
    User,
}

pub fn inspect() -> Facts {
    Facts::default()
}
